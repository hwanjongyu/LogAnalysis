use std::collections::BTreeSet;

use loganalysis_core::{FilterRule, FilterTabData, LineSeverity};
use loganalysis_gui::components::log_view::scroll_math::{
    clamp_horizontal_scroll_x, compute_horizontal_scrollbar_metrics, compute_trimmed_scroll_y,
    scroll_x_from_mouse_x, H_SCROLLBAR_MIN_THUMB_WIDTH_PX, H_SCROLLBAR_OVERFLOW_EPSILON_PX,
};
use loganalysis_gui::controllers::{BookmarkController, FilterController};
use loganalysis_gui::modals::filter_edit_modal::{
    format_hex_input_for_color_spec, parse_custom_hex_input, HexInputParse,
};
use loganalysis_gui::selection::SelectionModel;
use loganalysis_gui::workspace::{determine_escape_action, EscapeAction, EscapeContext};

struct SplitMix64 {
    state: u64,
}

impl SplitMix64 {
    fn new(seed: u64) -> Self {
        Self { state: seed }
    }

    fn next_u64(&mut self) -> u64 {
        self.state = self.state.wrapping_add(0x9E37_79B9_7F4A_7C15);
        let mut z = self.state;
        z = (z ^ (z >> 30)).wrapping_mul(0xBF58_476D_1CE4_E5B9);
        z = (z ^ (z >> 27)).wrapping_mul(0x94D0_49BB_1331_11EB);
        z ^ (z >> 31)
    }

    fn next_usize(&mut self, bound: usize) -> usize {
        if bound == 0 {
            0
        } else {
            (self.next_u64() % (bound as u64)) as usize
        }
    }

    fn next_bool(&mut self) -> bool {
        (self.next_u64() & 1) == 1
    }

    fn gen_utf8_string(&mut self, max_chars: usize) -> String {
        const POOL: &[char] = &[
            '#', '0', '1', '9', 'a', 'f', 'A', 'F', 'g', 'Z', ' ', '\t', '\n', '-', '+', '한',
            '글', '日', '🚀', 'é',
        ];
        let len = self.next_usize(max_chars + 1);
        let mut s = String::with_capacity(len * 2);
        for _ in 0..len {
            if self.next_usize(10) == 0 {
                let cp = (self.next_u64() % 0x11_0000) as u32;
                if let Some(ch) = char::from_u32(cp) {
                    s.push(ch);
                    continue;
                }
            }
            s.push(POOL[self.next_usize(POOL.len())]);
        }
        s
    }
}

// ============================================================================
// Target 4: SelectionModel interval state machine vs BTreeSet oracle
// ============================================================================

fn assert_selection_invariants(sel: &SelectionModel, oracle: &BTreeSet<usize>, ctx: &str) {
    // 1 & 2: sorted, disjoint, non-adjacent inclusive intervals
    let mut prev_end: Option<usize> = None;
    for &(s, e) in &sel.selected_ranges {
        assert!(s <= e, "{ctx}: inverted interval ({s}, {e})");
        if let Some(pe) = prev_end {
            assert!(
                pe.saturating_add(1) < s,
                "{ctx}: adjacent or overlapping intervals: prev_end={pe}, next_start={s}"
            );
        }
        prev_end = Some(e);
    }

    // 5: selected_ranges.is_empty() == selected_row.is_none()
    assert_eq!(
        sel.selected_ranges.is_empty(),
        sel.selected_row.is_none(),
        "{ctx}: empty mismatch ranges={:?} selected_row={:?}",
        sel.selected_ranges,
        sel.selected_row
    );
    assert_eq!(
        sel.is_empty(),
        sel.selected_ranges.is_empty(),
        "{ctx}: is_empty mismatch"
    );

    // 3: selected_row ∈ selected_ranges when Some
    if let Some(r) = sel.selected_row {
        assert!(
            sel.is_row_selected(r),
            "{ctx}: selected_row={r} not in selected_ranges={:?}",
            sel.selected_ranges
        );
    }

    // Exact match against BTreeSet oracle
    assert_eq!(
        sel.selected_count(),
        oracle.len(),
        "{ctx}: selected_count={} != oracle.len()={}",
        sel.selected_count(),
        oracle.len()
    );
    let actual_rows: Vec<usize> = sel.iter_selected_rows().collect();
    let oracle_rows: Vec<usize> = oracle.iter().copied().collect();
    assert_eq!(actual_rows, oracle_rows, "{ctx}: row sequence mismatch");

    // Sampled & boundary membership checks
    for probe in [
        0usize,
        1,
        2,
        15,
        31,
        63,
        64,
        127,
        usize::MAX - 1,
        usize::MAX,
    ] {
        assert_eq!(
            sel.is_row_selected(probe),
            oracle.contains(&probe),
            "{ctx}: is_row_selected({probe}) mismatch"
        );
    }
    for &r in oracle {
        assert!(sel.is_row_selected(r), "{ctx}: oracle row {r} missing");
    }
}

#[test]
fn prop_target4_selection_model_state_machine_matches_btreeset_oracle() {
    const SEEDS: &[u64] = &[0x6400_0001, 0x6400_0002, 0x6400_0003, 0x6400_0004];
    const STEPS: usize = 1_500;
    const DOMAIN: usize = 64;

    for &seed in SEEDS {
        let mut rng = SplitMix64::new(seed);
        let mut sel = SelectionModel::new();
        let mut oracle: BTreeSet<usize> = BTreeSet::new();
        let mut visible: Vec<usize> = (0..DOMAIN).map(|i| i * 3 + 5).collect();

        for step in 0..STEPS {
            let op = rng.next_usize(10);
            let ctx = format!(
                "seed={seed:#x} step={step} op={op} vis_len={}",
                visible.len()
            );

            match op {
                0 => {
                    // select
                    let r = rng.next_usize(DOMAIN + 4);
                    let src = r * 3 + 5;
                    sel.select(r, src);
                    oracle.clear();
                    oracle.insert(r);
                }
                1 => {
                    // toggle_row (including out-of-bounds)
                    let r = if rng.next_usize(12) == 0 {
                        usize::MAX
                    } else {
                        rng.next_usize(visible.len() + 6)
                    };
                    sel.toggle_row(r, &visible);
                    if oracle.contains(&r) {
                        oracle.remove(&r);
                    } else if r < visible.len() {
                        oracle.insert(r);
                    }
                }
                2 => {
                    // select_range (forward, reversed, duplicate)
                    let a = rng.next_usize(DOMAIN);
                    let b = rng.next_usize(DOMAIN);
                    let (lo, hi) = if a <= b { (a, b) } else { (b, a) };
                    sel.select_range(a, b, b * 3 + 5);
                    oracle.clear();
                    for x in lo..=hi {
                        oracle.insert(x);
                    }
                }
                3 => {
                    // add_range (overlapping / adjacent / reversed)
                    let a = rng.next_usize(DOMAIN);
                    let b = rng.next_usize(DOMAIN);
                    let (lo, hi) = if a <= b { (a, b) } else { (b, a) };
                    sel.add_range(a, b, b * 3 + 5);
                    for x in lo..=hi {
                        oracle.insert(x);
                    }
                }
                4 => {
                    // select_all
                    sel.select_all(&visible);
                    oracle.clear();
                    for x in 0..visible.len() {
                        oracle.insert(x);
                    }
                }
                5 => {
                    // clear
                    sel.clear();
                    oracle.clear();
                }
                6 => {
                    // shift_on_trim (including full trim & raw-only eviction)
                    let drop_vis = if rng.next_usize(8) == 0 {
                        DOMAIN * 2
                    } else {
                        rng.next_usize(20)
                    };
                    let raw_trim = rng.next_usize(60);
                    let was_single = oracle.len() <= 1;
                    let anchor_evicted_single =
                        was_single && sel.anchor_source_idx.is_some_and(|a| a < raw_trim);

                    sel.shift_on_trim(drop_vis, raw_trim);
                    if anchor_evicted_single {
                        oracle.clear();
                    } else if drop_vis > 0 {
                        let next_oracle: BTreeSet<usize> = oracle
                            .iter()
                            .copied()
                            .filter_map(|r| r.checked_sub(drop_vis))
                            .collect();
                        oracle = next_oracle;
                    }
                }
                7 => {
                    // clamp_to_visible_len (including 0)
                    let new_len = match rng.next_usize(6) {
                        0 => 0,
                        1 => 1,
                        _ => rng.next_usize(DOMAIN + 10),
                    };
                    visible = (0..new_len).map(|i| i * 3 + 5).collect();
                    sel.clamp_to_visible_len(new_len);
                    oracle.retain(|&r| r < new_len);
                    for &r in &oracle {
                        assert!(r < new_len, "{ctx}: row {r} >= new_len {new_len}");
                    }
                }
                8 => {
                    // reconcile_lead_source_idx
                    let new_len = match rng.next_usize(6) {
                        0 => 0,
                        _ => rng.next_usize(DOMAIN + 5),
                    };
                    visible = (0..new_len).map(|i| i * 3 + 5).collect();
                    let lead_oob = sel.selected_row.is_some_and(|r| r >= new_len);
                    sel.reconcile_lead_source_idx(&visible);
                    if lead_oob {
                        oracle.retain(|&r| r < new_len);
                    }
                }
                _ => {
                    // Restore a non-empty visible vector so subsequent select_all/toggle have targets
                    let new_len = 1 + rng.next_usize(DOMAIN);
                    visible = (0..new_len).map(|i| i * 3 + 5).collect();
                }
            }

            assert_selection_invariants(&sel, &oracle, &ctx);
        }
    }
}

#[test]
fn prop_target4_selection_model_usize_max_edge_intervals() {
    let mut sel = SelectionModel::new();
    // Single row at usize::MAX
    sel.select(usize::MAX, 42);
    assert_eq!(sel.selected_ranges, vec![(usize::MAX, usize::MAX)]);
    assert_eq!(sel.selected_count(), 1);
    assert!(sel.is_row_selected(usize::MAX));
    assert!(!sel.is_row_selected(usize::MAX - 1));

    // Merge adjacent usize::MAX - 1
    sel.add_range(usize::MAX - 1, usize::MAX - 1, 41);
    assert_eq!(sel.selected_ranges, vec![(usize::MAX - 1, usize::MAX)]);
    assert_eq!(sel.selected_count(), 2);

    // Toggle off usize::MAX via empty visible list (removal must still work)
    sel.toggle_row(usize::MAX, &[]);
    assert_eq!(sel.selected_ranges, vec![(usize::MAX - 1, usize::MAX - 1)]);
    assert_eq!(sel.selected_row, Some(usize::MAX - 1));

    // Clamp to 0 clears everything
    sel.clamp_to_visible_len(0);
    assert!(sel.is_empty());
    assert_eq!(sel.selected_row, None);
    assert_eq!(sel.selected_count(), 0);
}

// ============================================================================
// Target 5: FilterController + BookmarkController state machines
// ============================================================================

fn assert_filter_controller_invariants(ctrl: &FilterController, prev_edit_gen: u64, ctx: &str) {
    assert!(
        ctrl.profile_edit_gen >= prev_edit_gen,
        "{ctx}: profile_edit_gen went backwards ({} < {})",
        ctrl.profile_edit_gen,
        prev_edit_gen
    );
    if !ctrl.tabs.is_empty() {
        assert!(
            ctrl.active_tab_index < ctrl.tabs.len(),
            "{ctx}: active_tab_index {} out of bounds for tabs.len()={}",
            ctrl.active_tab_index,
            ctrl.tabs.len()
        );
    }
    if ctrl.edit_modal.is_open {
        if let Some(ed) = ctrl.edit_modal.editing_index {
            let rule_len = ctrl.active_tab().map_or(0, |t| t.filters.len());
            assert!(
                ed < rule_len,
                "{ctx}: open edit_modal.editing_index={ed} out of bounds for rule_len={rule_len}"
            );
        }
    }
    if ctrl.is_tab_rename_modal_open {
        if let Some(idx) = ctrl.tab_rename_index {
            assert!(
                idx < ctrl.tabs.len(),
                "{ctx}: open tab_rename_index={idx} out of bounds for tabs.len()={}",
                ctrl.tabs.len()
            );
        }
    }
}

#[test]
fn prop_target5_filter_controller_state_machine_invariants() {
    const SEEDS: &[u64] = &[0x6500_0001, 0x6500_0002];

    for &seed in SEEDS {
        let mut rng = SplitMix64::new(seed);
        let mut ctrl = FilterController::new();
        let mut prev_edit_gen = ctrl.profile_edit_gen;

        for step in 0..600 {
            let op = rng.next_usize(18);
            let ctx = format!("seed={seed:#x} step={step} op={op}");
            let cur_rules_len = ctrl.active_tab().map_or(0, |t| t.filters.len());
            let cur_tabs_len = ctrl.tabs.len();

            // Prime stream cache before ops to confirm mutations invalidate it
            let _ = ctrl.ensure_cached_stream_filters();
            assert!(ctrl.cached_stream_filters.is_some());

            match op {
                0 => {
                    ctrl.add_tab();
                    assert!(
                        ctrl.cached_stream_filters.is_none(),
                        "{ctx}: add_tab must invalidate cache"
                    );
                }
                1 => {
                    if ctrl.delete_active_tab().is_some() {
                        assert!(
                            ctrl.cached_stream_filters.is_none(),
                            "{ctx}: delete_active_tab must invalidate cache"
                        );
                    }
                }
                2 => {
                    let idx = rng.next_usize(cur_tabs_len + 2);
                    let _ = ctrl.select_tab(idx);
                }
                3 => {
                    let idx = rng.next_usize(cur_tabs_len + 2);
                    if ctrl.toggle_tab_enabled(idx) {
                        assert!(
                            ctrl.cached_stream_filters.is_none(),
                            "{ctx}: toggle_tab_enabled must invalidate cache"
                        );
                    }
                }
                4 => {
                    let rule = FilterRule {
                        text: format!("R_{step}"),
                        active: rng.next_bool(),
                        ..Default::default()
                    };
                    if ctrl.add_rule_in_active_tab(rule) {
                        assert!(
                            ctrl.cached_stream_filters.is_none(),
                            "{ctx}: add_rule must invalidate cache"
                        );
                    }
                }
                5 => {
                    let idx = rng.next_usize(cur_rules_len + 2);
                    if ctrl.delete_rule_in_active_tab(idx).is_some() {
                        assert!(
                            ctrl.cached_stream_filters.is_none(),
                            "{ctx}: delete_rule must invalidate cache"
                        );
                    }
                }
                6 => {
                    let idx = if rng.next_usize(15) == 0 {
                        usize::MAX
                    } else {
                        rng.next_usize(cur_rules_len + 2)
                    };
                    if ctrl.move_rule_up_in_active_tab(idx) {
                        assert!(
                            ctrl.cached_stream_filters.is_none(),
                            "{ctx}: move_rule_up must invalidate cache"
                        );
                    }
                }
                7 => {
                    let idx = if rng.next_usize(15) == 0 {
                        usize::MAX
                    } else {
                        rng.next_usize(cur_rules_len + 2)
                    };
                    if ctrl.move_rule_down_in_active_tab(idx) {
                        assert!(
                            ctrl.cached_stream_filters.is_none(),
                            "{ctx}: move_rule_down must invalidate cache"
                        );
                    }
                }
                8 => {
                    let from = rng.next_usize(cur_rules_len + 2);
                    let to = rng.next_usize(cur_rules_len + 2);
                    if ctrl.reorder_rule_in_active_tab(from, to) {
                        assert!(
                            ctrl.cached_stream_filters.is_none(),
                            "{ctx}: reorder_rule must invalidate cache"
                        );
                    }
                }
                9 => {
                    let idx = rng.next_usize(cur_rules_len + 2);
                    if ctrl.duplicate_rule_in_active_tab(idx) {
                        assert!(
                            ctrl.cached_stream_filters.is_none(),
                            "{ctx}: duplicate_rule must invalidate cache"
                        );
                    }
                }
                10 => {
                    // Open edit modal on a valid rule (or new rule) so editing_index remapping is exercised
                    if cur_rules_len > 0 && rng.next_bool() {
                        ctrl.edit_modal.is_open = true;
                        ctrl.edit_modal.editing_index = Some(rng.next_usize(cur_rules_len));
                    } else {
                        ctrl.edit_modal.is_open = true;
                        ctrl.edit_modal.editing_index = None;
                    }
                }
                11 => {
                    if ctrl.save_modal_rule_in_active_tab(
                        format!("Saved_{step}"),
                        "None".to_string(),
                        "Default".to_string(),
                    ) {
                        assert!(
                            ctrl.cached_stream_filters.is_none(),
                            "{ctx}: save_modal_rule must invalidate cache"
                        );
                    }
                }
                12 => {
                    let count = 1 + rng.next_usize(3);
                    let imported: Vec<FilterTabData> = (0..count)
                        .map(|i| FilterTabData {
                            name: format!("Imp_{step}_{i}"),
                            enabled: true,
                            filters: vec![FilterRule {
                                text: format!("IR_{i}"),
                                active: true,
                                ..Default::default()
                            }],
                            ..Default::default()
                        })
                        .collect();
                    ctrl.import_tabs(imported);
                    assert!(
                        ctrl.cached_stream_filters.is_none(),
                        "{ctx}: import_tabs must invalidate cache"
                    );
                }
                13 => {
                    let idx = rng.next_usize(cur_tabs_len + 2);
                    let _ = ctrl.open_tab_rename_modal(idx);
                }
                14 => {
                    let idx = rng.next_usize(cur_tabs_len + 2);
                    let name = format!("Ren_{}", rng.next_usize(4));
                    let _ = ctrl.rename_tab(idx, name);
                }
                15 => {
                    let _ = ctrl.close_tab_rename_modal();
                }
                16 => {
                    ctrl.close_edit_modal();
                }
                _ => {
                    let _ = ctrl.dismiss_edit_modal_if_open();
                    let _ = ctrl.dismiss_tab_rename_modal_if_open();
                }
            }

            assert_filter_controller_invariants(&ctrl, prev_edit_gen, &ctx);
            prev_edit_gen = ctrl.profile_edit_gen;
        }
    }
}

fn assert_bookmark_controller_invariants(ctrl: &BookmarkController, ctx: &str) {
    // No duplicate source indices; strictly ascending order
    let mut prev: Option<usize> = None;
    for b in ctrl.manager.items() {
        if let Some(p) = prev {
            assert!(
                p < b.source_idx,
                "{ctx}: bookmark indices not strictly ascending: {p} >= {}",
                b.source_idx
            );
        }
        prev = Some(b.source_idx);
    }

    // drawer_selected_index bounds
    if ctrl.manager.is_empty() {
        assert_eq!(
            ctrl.drawer_selected_index, 0,
            "{ctx}: non-zero drawer_selected_index={} when bookmarks empty",
            ctrl.drawer_selected_index
        );
    } else {
        assert!(
            ctrl.drawer_selected_index < ctrl.manager.len(),
            "{ctx}: drawer_selected_index={} out of bounds for len={}",
            ctrl.drawer_selected_index,
            ctrl.manager.len()
        );
    }

    // Modal consistency
    assert_eq!(
        ctrl.is_note_modal_open,
        ctrl.note_editing_source_idx.is_some(),
        "{ctx}: note modal open flag ({}) disagrees with note_editing_source_idx ({:?})",
        ctrl.is_note_modal_open,
        ctrl.note_editing_source_idx
    );
}

#[test]
fn prop_target5_bookmark_controller_state_machine_invariants() {
    const SEEDS: &[u64] = &[0x65B0_0001, 0x65B0_0002];

    for &seed in SEEDS {
        let mut rng = SplitMix64::new(seed);
        let mut ctrl = BookmarkController::new();

        for step in 0..1_200 {
            let op = rng.next_usize(20);
            let ctx = format!("seed={seed:#x} step={step} op={op}");

            match op {
                0..=9 => {
                    let src_idx = rng.next_usize(8);
                    ctrl.toggle_bookmark(src_idx, format!("line {src_idx}"), LineSeverity::Error);
                }
                10..=14 => {
                    // Simulate selecting a valid drawer row before subsequent toggle/trim
                    if !ctrl.manager.is_empty() {
                        ctrl.drawer_selected_index = rng.next_usize(ctrl.manager.len());
                    }
                }
                15 => {
                    let src_idx = rng.next_usize(8);
                    ctrl.open_note_modal(src_idx);
                }
                16 => {
                    ctrl.close_note_modal();
                }
                17 | 18 => {
                    let trimmed = if rng.next_usize(8) == 0 {
                        100
                    } else {
                        rng.next_usize(6)
                    };
                    let prev_note_idx = ctrl.note_editing_source_idx;
                    let closed = ctrl.shift_on_trim(trimmed);
                    if let Some(idx) = prev_note_idx {
                        if idx < trimmed {
                            assert!(closed, "{ctx}: expected note modal closed when idx={idx} < trimmed={trimmed}");
                            assert!(
                                !ctrl.is_note_modal_open,
                                "{ctx}: modal still open after trim"
                            );
                            assert_eq!(ctrl.note_editing_source_idx, None);
                        } else {
                            assert!(!closed, "{ctx}: note modal closed unexpectedly when idx={idx} >= trimmed={trimmed}");
                            assert_eq!(ctrl.note_editing_source_idx, Some(idx - trimmed));
                        }
                    } else {
                        assert!(!closed, "{ctx}: closed returned true when no modal open");
                    }
                }
                _ => {
                    ctrl.clear();
                }
            }

            assert_bookmark_controller_invariants(&ctrl, &ctx);
        }
    }
}

#[test]
fn regression_target5_move_rule_down_usize_max_and_bookmark_toggle_clamp() {
    // Regression 1: FilterController::move_rule_down_in_active_tab(usize::MAX) must not overflow
    let mut filter_ctrl = FilterController::new();
    let edit_gen_before = filter_ctrl.profile_edit_gen;
    assert!(!filter_ctrl.move_rule_down_in_active_tab(usize::MAX));
    assert!(!filter_ctrl.move_rule_down_in_active_tab(usize::MAX - 1));
    assert_eq!(filter_ctrl.profile_edit_gen, edit_gen_before);
    assert_eq!(filter_ctrl.active_tab().unwrap().filters.len(), 2);

    // Regression 2: BookmarkController::toggle_bookmark removal must clamp drawer_selected_index
    // (discovered at seed=0x65b00001 step=43 op=8: drawer_selected_index=3 out of bounds for len=3)
    let mut bm_ctrl = BookmarkController::new();
    for i in 0..4 {
        assert!(bm_ctrl.toggle_bookmark(i, format!("line {i}"), LineSeverity::Error));
    }
    bm_ctrl.drawer_selected_index = 3;
    assert!(!bm_ctrl.toggle_bookmark(3, "line 3".into(), LineSeverity::Error));
    assert_eq!(bm_ctrl.manager.len(), 3);
    assert_eq!(bm_ctrl.drawer_selected_index, 2);

    // Remove remaining bookmarks; drawer_selected_index must stay in bounds and reach 0 when empty
    assert!(!bm_ctrl.toggle_bookmark(0, "line 0".into(), LineSeverity::Error));
    assert_eq!(bm_ctrl.drawer_selected_index, 1);
    assert!(!bm_ctrl.toggle_bookmark(1, "line 1".into(), LineSeverity::Error));
    assert_eq!(bm_ctrl.drawer_selected_index, 0);
    assert!(!bm_ctrl.toggle_bookmark(2, "line 2".into(), LineSeverity::Error));
    assert!(bm_ctrl.manager.is_empty());
    assert_eq!(bm_ctrl.drawer_selected_index, 0);
}

// ============================================================================
// Target 6: scroll_math + EscapeContext/determine_escape_action + color_picker
// ============================================================================

#[test]
fn prop_target6_scroll_math_edge_floats_finite_and_bounded() {
    const EDGE_FLOATS: &[f32] = &[
        0.0,
        -0.0,
        -1.0,
        1.0,
        0.5,
        -0.5,
        28.0,
        100.0,
        -100.0,
        1e9,
        -1e9,
        f32::MAX,
        f32::MIN,
        f32::NAN,
        f32::INFINITY,
        f32::NEG_INFINITY,
    ];

    for &sx in EDGE_FLOATS {
        for &mx in EDGE_FLOATS {
            let clamped = clamp_horizontal_scroll_x(sx, mx);
            assert!(
                clamped.is_finite(),
                "non-finite clamped for sx={sx}, mx={mx}"
            );
            assert!(!clamped.is_nan());
            assert!(
                clamped <= 0.0,
                "positive clamped={clamped} for sx={sx}, mx={mx}"
            );
            if clamped == 0.0 {
                assert!(
                    !clamped.is_sign_negative(),
                    "-0.0 returned for sx={sx}, mx={mx}"
                );
            }
            if mx.is_finite() && mx > 0.0 {
                assert!(clamped >= -mx, "clamped={clamped} < -mx={}", -mx);
            } else {
                assert_eq!(clamped, 0.0);
            }
        }
    }

    for &cur_y in EDGE_FLOATS {
        for &row_h in EDGE_FLOATS {
            for &dropped in &[0usize, 1, 10, 100_000, usize::MAX] {
                let y = compute_trimmed_scroll_y(cur_y, dropped, row_h);
                assert!(
                    y.is_finite() && y <= 0.0,
                    "invalid trimmed scroll_y={y} for cur_y={cur_y} dropped={dropped} row_h={row_h}"
                );
            }
        }
    }

    for &vp in EDGE_FLOATS {
        for &content in EDGE_FLOATS {
            for &sx in EDGE_FLOATS {
                if let Some(m) = compute_horizontal_scrollbar_metrics(vp, content, sx) {
                    assert!(vp.is_finite() && content.is_finite() && vp > 0.0);
                    assert!(content > vp + H_SCROLLBAR_OVERFLOW_EPSILON_PX);
                    assert!(
                        m.thumb_width.is_finite() && m.thumb_width >= 0.0 && m.thumb_width <= vp
                    );
                    assert!(m.thumb_width >= H_SCROLLBAR_MIN_THUMB_WIDTH_PX.min(vp));
                    assert!(m.thumb_left.is_finite() && m.thumb_left >= 0.0);
                    assert!(m.max_scroll_x.is_finite() && m.max_scroll_x >= 0.0);
                }
            }
        }
    }

    for &mouse_x in EDGE_FLOATS {
        for &track_left in &[0.0, -50.0, 20.0, f32::NAN, f32::INFINITY] {
            for &track_width in &[0.0, -10.0, 100.0, 500.0, f32::NAN, f32::MAX] {
                for &thumb_width in &[0.0, 28.0, 100.0, 600.0, f32::NAN] {
                    for &grab in &[
                        None,
                        Some(0.0),
                        Some(-10.0),
                        Some(14.0),
                        Some(f32::NAN),
                        Some(f32::INFINITY),
                    ] {
                        for &max_scroll_x in &[0.0, -5.0, 120.0, f32::NAN, f32::MAX] {
                            let x = scroll_x_from_mouse_x(
                                mouse_x,
                                track_left,
                                track_width,
                                thumb_width,
                                grab,
                                max_scroll_x,
                            );
                            assert!(x.is_finite() && x <= 0.0, "bad scroll_x={x}");
                            if max_scroll_x.is_finite() && max_scroll_x > 0.0 {
                                assert!(x >= -max_scroll_x);
                            }
                        }
                    }
                }
            }
        }
    }
}

#[test]
fn prop_target6_color_picker_hex_parsing_and_roundtrip_idempotency() {
    let mut rng = SplitMix64::new(0x6600_0001);

    let corpus = [
        "",
        "   ",
        "#000000",
        "#FFFFFF",
        "#1a2b3c",
        "1a2b3c",
        "  #AbCdEf \t",
        "#fff",
        "#12345",
        "#1234567",
        "#gggggg",
        "None",
        "Default",
        "Red",
        "DarkRed",
        "한글",
        "🚀#123456",
    ];

    for raw in corpus {
        let parsed = parse_custom_hex_input(raw);
        if let HexInputParse::Valid { rgb, normalized } = parsed {
            assert_eq!(normalized, format!("#{rgb:06X}"));
            assert!(rgb <= 0xFF_FFFF);
            assert_eq!(
                parse_custom_hex_input(&normalized),
                HexInputParse::Valid {
                    rgb,
                    normalized: normalized.clone(),
                }
            );
            assert_eq!(
                format_hex_input_for_color_spec(&normalized, true),
                normalized
            );
            assert_eq!(
                format_hex_input_for_color_spec(&normalized, false),
                normalized
            );
        }
        let formatted_bg = format_hex_input_for_color_spec(raw, true);
        if !formatted_bg.is_empty() {
            assert_eq!(
                format_hex_input_for_color_spec(&formatted_bg, true),
                formatted_bg
            );
        }
        let formatted_fg = format_hex_input_for_color_spec(raw, false);
        if !formatted_fg.is_empty() {
            assert_eq!(
                format_hex_input_for_color_spec(&formatted_fg, false),
                formatted_fg
            );
        }
    }

    for _ in 0..2_000 {
        let s = rng.gen_utf8_string(16);
        if let HexInputParse::Valid { rgb, normalized } = parse_custom_hex_input(&s) {
            assert_eq!(normalized, format!("#{rgb:06X}"));
            assert_eq!(
                parse_custom_hex_input(&normalized),
                HexInputParse::Valid {
                    rgb,
                    normalized: normalized.clone(),
                }
            );
            assert_eq!(
                format_hex_input_for_color_spec(&normalized, true),
                normalized
            );
            assert_eq!(
                format_hex_input_for_color_spec(&normalized, false),
                normalized
            );
        }
        let fmt_bg = format_hex_input_for_color_spec(&s, true);
        if !fmt_bg.is_empty() {
            assert_eq!(format_hex_input_for_color_spec(&fmt_bg, true), fmt_bg);
        }
        let fmt_fg = format_hex_input_for_color_spec(&s, false);
        if !fmt_fg.is_empty() {
            assert_eq!(format_hex_input_for_color_spec(&fmt_fg, false), fmt_fg);
        }
    }
}

#[test]
fn prop_target6_determine_escape_action_exhaustive_1024_states() {
    for mask in 0u16..(1 << 10) {
        let ctx = EscapeContext {
            is_overflow_menu_open: (mask & (1 << 0)) != 0,
            is_device_selector_open: (mask & (1 << 1)) != 0,
            is_filter_modal_open: (mask & (1 << 2)) != 0,
            is_note_modal_open: (mask & (1 << 3)) != 0,
            is_tab_rename_modal_open: (mask & (1 << 4)) != 0,
            is_update_modal_open: (mask & (1 << 5)) != 0,
            is_command_palette_open: (mask & (1 << 6)) != 0,
            is_bookmark_drawer_open: (mask & (1 << 7)) != 0,
            is_line_detail_open: (mask & (1 << 8)) != 0,
            has_selection: (mask & (1 << 9)) != 0,
        };

        let expected = match mask.trailing_zeros() {
            0 => EscapeAction::CloseOverflowMenu,
            1 => EscapeAction::CloseDeviceSelector,
            2 => EscapeAction::CloseFilterModal,
            3 => EscapeAction::CloseNoteModal,
            4 => EscapeAction::CloseTabRenameModal,
            5 => EscapeAction::CloseUpdateModal,
            6 => EscapeAction::CloseCommandPalette,
            7 => EscapeAction::CloseBookmarkDrawer,
            8 => EscapeAction::CloseLineDetail,
            9 => EscapeAction::ClearSelection,
            _ => EscapeAction::None,
        };

        assert_eq!(
            determine_escape_action(ctx),
            expected,
            "priority mismatch for mask={mask:#012b} ctx={ctx:?}"
        );
    }
}
