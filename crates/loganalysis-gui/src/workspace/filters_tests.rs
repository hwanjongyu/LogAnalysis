use super::{
    read_filter_profile_bounded, validate_filter_pattern, validate_modal_hex_field,
    MAX_FILTER_PROFILE_BYTES,
};

#[test]
fn test_read_filter_profile_bounded() {
    let dir = tempfile::TempDir::new().expect("create temp dir");
    let ok_path = dir.path().join("ok_filter_profile.json");
    std::fs::write(&ok_path, "{\"tabs\":[]}").unwrap();
    let content = read_filter_profile_bounded(&ok_path).unwrap();
    assert_eq!(content, "{\"tabs\":[]}");

    let oversized_path = dir.path().join("oversized_filter_profile.json");
    let file = std::fs::File::create(&oversized_path).unwrap();
    file.set_len(MAX_FILTER_PROFILE_BYTES + 1).unwrap();
    let err = read_filter_profile_bounded(&oversized_path).unwrap_err();
    assert_eq!(err.kind(), std::io::ErrorKind::InvalidData);
}

#[test]
fn test_validate_filter_pattern_rejects_empty_and_whitespace() {
    for empty in ["", "   ", "\t\n"] {
        assert!(
            validate_filter_pattern(empty, false, false).is_err(),
            "Literal empty/whitespace '{empty:?}' should be rejected"
        );
        assert!(
            validate_filter_pattern(empty, true, false).is_err(),
            "Regex empty/whitespace '{empty:?}' should be rejected"
        );
        assert!(
            validate_filter_pattern(empty, true, true).is_err(),
            "Case-sensitive regex empty/whitespace '{empty:?}' should be rejected"
        );
    }
}

#[test]
fn test_validate_filter_pattern_rejects_invalid_regex_syntax() {
    for invalid in ["[unclosed", "(abc"] {
        let err = validate_filter_pattern(invalid, true, false)
            .expect_err("Invalid regex syntax should be rejected");
        assert!(
            err.contains("Invalid filter regex:"),
            "Expected 'Invalid filter regex:' in error, got: {err}"
        );
    }
}

#[test]
fn test_validate_filter_pattern_rejects_redos_nested_repetition() {
    let err = validate_filter_pattern("(?=(a+)+)b", true, false)
        .expect_err("ReDoS lookaround nested repetition should be rejected");
    assert!(
        err.contains("Invalid filter regex:"),
        "Expected 'Invalid filter regex:' in error, got: {err}"
    );
    assert!(
        err.contains("ReDoS"),
        "Expected ReDoS protection message, got: {err}"
    );
}

#[test]
fn test_validate_filter_pattern_accepts_valid_regex_and_literal_brackets() {
    assert_eq!(
        validate_filter_pattern(r"^E/.*timeout\d+$", true, false),
        Ok(())
    );
    assert_eq!(validate_filter_pattern("[ERROR", false, false), Ok(()));
    assert_eq!(validate_filter_pattern("foo(", false, true), Ok(()));
}

#[test]
fn test_apply_imported_filter_tabs_rejects_empty() {
    assert!(super::apply_imported_filter_tabs(Vec::new()).is_err());
    let non_empty = vec![loganalysis_core::FilterTabData::default()];
    assert_eq!(
        super::apply_imported_filter_tabs(non_empty).unwrap().len(),
        1
    );
}

#[test]
fn test_filter_tab_dirty_and_save_target_transitions() {
    use super::{mark_tabs_modified, mark_tabs_saved, resolve_save_target_path};
    use loganalysis_core::FilterTabData;
    use std::path::{Path, PathBuf};

    let mut tabs = vec![
        FilterTabData {
            name: "Tab1".into(),
            ..Default::default()
        },
        FilterTabData {
            name: "Tab2".into(),
            ..Default::default()
        },
    ];
    let mut active_path: Option<PathBuf> = None;

    // 1. Fresh tabs have no saved path -> SaveFilters falls back to Save As prompt
    assert!(tabs.iter().all(|t| !t.modified && t.file_path.is_none()));
    assert_eq!(
        resolve_save_target_path(active_path.as_deref(), &tabs, 0),
        None
    );

    // 2. Editing marks all tabs dirty while still lacking a saved path
    mark_tabs_modified(&mut tabs);
    assert!(tabs.iter().all(|t| t.modified));
    assert_eq!(
        resolve_save_target_path(active_path.as_deref(), &tabs, 0),
        None
    );

    // 3. SaveFiltersAs / load_filters_from_path records path and clears dirty flags
    let path1 = Path::new("/tmp/automotive_profile.json");
    mark_tabs_saved(&mut tabs, &mut active_path, path1);
    assert_eq!(active_path.as_deref(), Some(path1));
    assert!(tabs
        .iter()
        .all(|t| !t.modified && t.file_path.as_deref() == Some("/tmp/automotive_profile.json")));
    assert_eq!(
        resolve_save_target_path(active_path.as_deref(), &tabs, 0),
        Some(path1.to_path_buf())
    );

    // 4. Subsequent edit sets modified = true while keeping target path for direct SaveFilters
    mark_tabs_modified(&mut tabs);
    assert!(tabs.iter().all(|t| t.modified));
    assert_eq!(
        resolve_save_target_path(active_path.as_deref(), &tabs, 1),
        Some(path1.to_path_buf())
    );

    // 5. Fallback to tab.file_path when active_filter_profile_path is None, and SaveFiltersAs rebinds path
    active_path = None;
    assert_eq!(
        resolve_save_target_path(active_path.as_deref(), &tabs, 0),
        Some(path1.to_path_buf())
    );
    let path2 = Path::new("/tmp/automotive_profile_v2.json");
    mark_tabs_saved(&mut tabs, &mut active_path, path2);
    assert_eq!(active_path.as_deref(), Some(path2));
    assert!(tabs
        .iter()
        .all(|t| !t.modified && t.file_path.as_deref() == Some("/tmp/automotive_profile_v2.json")));
}

#[test]
fn test_compute_drop_target_index_all_directions_and_noops() {
    use super::compute_drop_target_index;
    use crate::types::DropPosition;

    // Forward moves (earlier -> later)
    assert_eq!(
        compute_drop_target_index(0, 1, DropPosition::After, 4),
        Some(1)
    );
    assert_eq!(
        compute_drop_target_index(0, 2, DropPosition::Before, 4),
        Some(1)
    );
    assert_eq!(
        compute_drop_target_index(0, 3, DropPosition::After, 4),
        Some(3)
    );
    assert_eq!(
        compute_drop_target_index(1, 3, DropPosition::Before, 4),
        Some(2)
    );

    // Backward moves (later -> earlier)
    assert_eq!(
        compute_drop_target_index(3, 0, DropPosition::Before, 4),
        Some(0)
    );
    assert_eq!(
        compute_drop_target_index(3, 1, DropPosition::Before, 4),
        Some(1)
    );
    assert_eq!(
        compute_drop_target_index(2, 0, DropPosition::After, 4),
        Some(1)
    );

    // 2-element swaps and boundary no-ops
    assert_eq!(
        compute_drop_target_index(0, 1, DropPosition::After, 2),
        Some(1)
    );
    assert_eq!(
        compute_drop_target_index(1, 0, DropPosition::Before, 2),
        Some(0)
    );
    assert_eq!(
        compute_drop_target_index(0, 1, DropPosition::Before, 2),
        None
    );
    assert_eq!(
        compute_drop_target_index(1, 0, DropPosition::After, 2),
        None
    );

    // Self and adjacent no-ops (including list endpoints)
    assert_eq!(
        compute_drop_target_index(0, 0, DropPosition::Before, 4),
        None
    );
    assert_eq!(
        compute_drop_target_index(3, 3, DropPosition::After, 4),
        None
    );
    assert_eq!(
        compute_drop_target_index(0, 1, DropPosition::Before, 4),
        None
    );
    assert_eq!(
        compute_drop_target_index(3, 2, DropPosition::After, 4),
        None
    );
    assert_eq!(
        compute_drop_target_index(1, 1, DropPosition::Before, 4),
        None
    );
    assert_eq!(
        compute_drop_target_index(1, 1, DropPosition::After, 4),
        None
    );
    assert_eq!(
        compute_drop_target_index(1, 0, DropPosition::After, 4),
        None
    );
    assert_eq!(
        compute_drop_target_index(1, 2, DropPosition::Before, 4),
        None
    );

    // Empty, single-item, and out-of-bounds
    assert_eq!(
        compute_drop_target_index(0, 0, DropPosition::Before, 0),
        None
    );
    assert_eq!(
        compute_drop_target_index(0, 0, DropPosition::After, 1),
        None
    );
    assert_eq!(
        compute_drop_target_index(4, 1, DropPosition::Before, 4),
        None
    );
    assert_eq!(
        compute_drop_target_index(1, 4, DropPosition::Before, 4),
        None
    );
}

#[test]
fn test_remap_index_after_move_and_duplicate() {
    use super::{remap_editing_index_on_duplicate, remap_index_after_move};
    use crate::types::FilterEditState;

    // Move forward: 1 -> 3 (including unchanged indices outside range)
    assert_eq!(remap_index_after_move(0, 1, 3), 0);
    assert_eq!(remap_index_after_move(1, 1, 3), 3);
    assert_eq!(remap_index_after_move(2, 1, 3), 1);
    assert_eq!(remap_index_after_move(3, 1, 3), 2);
    assert_eq!(remap_index_after_move(4, 1, 3), 4);
    assert_eq!(remap_index_after_move(99, 1, 3), 99);

    // Move backward: 3 -> 1 (including unchanged indices outside range)
    assert_eq!(remap_index_after_move(0, 3, 1), 0);
    assert_eq!(remap_index_after_move(1, 3, 1), 2);
    assert_eq!(remap_index_after_move(2, 3, 1), 3);
    assert_eq!(remap_index_after_move(3, 3, 1), 1);
    assert_eq!(remap_index_after_move(4, 3, 1), 4);
    assert_eq!(remap_index_after_move(99, 3, 1), 99);

    // No-op move (from == to) leaves any tracked index unchanged
    assert_eq!(remap_index_after_move(0, 2, 2), 0);
    assert_eq!(remap_index_after_move(2, 2, 2), 2);
    assert_eq!(remap_index_after_move(5, 2, 2), 5);

    // Duplicate remapping
    let mut modal_after = FilterEditState {
        is_open: true,
        editing_index: Some(3),
        ..Default::default()
    };
    remap_editing_index_on_duplicate(&mut modal_after, 1);
    assert_eq!(modal_after.editing_index, Some(4));

    let mut modal_same = FilterEditState {
        is_open: true,
        editing_index: Some(1),
        ..Default::default()
    };
    remap_editing_index_on_duplicate(&mut modal_same, 1);
    assert_eq!(modal_same.editing_index, Some(1));

    let mut modal_closed = FilterEditState {
        is_open: false,
        editing_index: Some(3),
        ..Default::default()
    };
    remap_editing_index_on_duplicate(&mut modal_closed, 1);
    assert_eq!(modal_closed.editing_index, Some(3));
}

#[test]
fn test_remap_editing_index_on_delete_all_four_branches() {
    use super::remap_editing_index_on_delete;
    use crate::types::FilterEditState;

    // 1. Deleted the rule currently being edited -> closes modal, clears editing_index and hex state, returns true
    let mut modal_same = FilterEditState {
        is_open: true,
        editing_index: Some(2),
        bg_hex_invalid: true,
        fg_hex_invalid: true,
        programmatic_bg_hex: Some("#112233".into()),
        programmatic_fg_hex: Some("#445566".into()),
        ..Default::default()
    };
    assert!(remap_editing_index_on_delete(&mut modal_same, 2));
    assert!(!modal_same.is_open);
    assert_eq!(modal_same.editing_index, None);
    assert!(!modal_same.bg_hex_invalid);
    assert!(!modal_same.fg_hex_invalid);
    assert_eq!(modal_same.programmatic_bg_hex, None);
    assert_eq!(modal_same.programmatic_fg_hex, None);

    // 2. Deleted an earlier rule -> shifts editing_index down by 1, keeps open
    let mut modal_after = FilterEditState {
        is_open: true,
        editing_index: Some(3),
        ..Default::default()
    };
    assert!(!remap_editing_index_on_delete(&mut modal_after, 1));
    assert!(modal_after.is_open);
    assert_eq!(modal_after.editing_index, Some(2));

    // 3. Deleted a later rule -> leaves editing_index unchanged
    let mut modal_before = FilterEditState {
        is_open: true,
        editing_index: Some(1),
        ..Default::default()
    };
    assert!(!remap_editing_index_on_delete(&mut modal_before, 3));
    assert!(modal_before.is_open);
    assert_eq!(modal_before.editing_index, Some(1));

    // 4. Add mode (editing_index == None) or closed modal -> no change
    let mut modal_none = FilterEditState {
        is_open: true,
        editing_index: None,
        ..Default::default()
    };
    assert!(!remap_editing_index_on_delete(&mut modal_none, 0));
    assert!(modal_none.is_open);
    assert_eq!(modal_none.editing_index, None);

    let mut modal_closed = FilterEditState {
        is_open: false,
        editing_index: Some(2),
        ..Default::default()
    };
    assert!(!remap_editing_index_on_delete(&mut modal_closed, 2));
    assert_eq!(modal_closed.editing_index, Some(2));
}

#[test]
fn test_reorder_filter_rule_vec_mutation_and_tab_modified() {
    use super::reorder_filter_rule_in_tab;
    use loganalysis_core::{FilterRule, FilterTabData};

    let mut tab = FilterTabData {
        name: "Main".into(),
        enabled: true,
        modified: false,
        filters: vec![
            FilterRule {
                text: "A".into(),
                ..Default::default()
            },
            FilterRule {
                text: "B".into(),
                ..Default::default()
            },
            FilterRule {
                text: "C".into(),
                ..Default::default()
            },
        ],
        ..Default::default()
    };

    let id_a = tab.filters[0].id;
    let id_b = tab.filters[1].id;
    let id_c = tab.filters[2].id;

    // Invalid moves leave vector untouched and modified == false
    assert!(!reorder_filter_rule_in_tab(&mut tab, 1, 1));
    assert!(!reorder_filter_rule_in_tab(&mut tab, 0, 3));
    assert!(!reorder_filter_rule_in_tab(&mut tab, 3, 0));
    assert!(!reorder_filter_rule_in_tab(&mut tab, 3, 5));
    assert!(!tab.modified);
    assert_eq!(
        tab.filters
            .iter()
            .map(|r| r.text.as_str())
            .collect::<Vec<_>>(),
        vec!["A", "B", "C"]
    );

    // Forward move: 0 -> 2 => [B, C, A] (preserving rule UUIDs)
    assert!(reorder_filter_rule_in_tab(&mut tab, 0, 2));
    assert!(tab.modified);
    assert_eq!(
        tab.filters
            .iter()
            .map(|r| r.text.as_str())
            .collect::<Vec<_>>(),
        vec!["B", "C", "A"]
    );
    assert_eq!(
        tab.filters.iter().map(|r| r.id).collect::<Vec<_>>(),
        vec![id_b, id_c, id_a]
    );

    // Backward move: 2 -> 0 => [A, B, C]
    tab.modified = false;
    assert!(reorder_filter_rule_in_tab(&mut tab, 2, 0));
    assert!(tab.modified);
    assert_eq!(
        tab.filters
            .iter()
            .map(|r| r.text.as_str())
            .collect::<Vec<_>>(),
        vec!["A", "B", "C"]
    );
    assert_eq!(
        tab.filters.iter().map(|r| r.id).collect::<Vec<_>>(),
        vec![id_a, id_b, id_c]
    );

    // Empty and single-rule tabs reject all moves cleanly
    let mut empty_tab = FilterTabData::default();
    assert!(!reorder_filter_rule_in_tab(&mut empty_tab, 0, 0));
    assert!(!reorder_filter_rule_in_tab(&mut empty_tab, 0, 1));
    assert!(!empty_tab.modified);

    let mut single_tab = FilterTabData {
        filters: vec![FilterRule {
            text: "Only".into(),
            ..Default::default()
        }],
        ..Default::default()
    };
    assert!(!reorder_filter_rule_in_tab(&mut single_tab, 0, 0));
    assert!(!reorder_filter_rule_in_tab(&mut single_tab, 0, 1));
    assert!(!single_tab.modified);
}

#[test]
fn test_validate_modal_hex_field() {
    assert_eq!(validate_modal_hex_field("", true), Ok(()));
    assert_eq!(validate_modal_hex_field("   ", false), Ok(()));
    assert_eq!(validate_modal_hex_field("#1A2B3C", true), Ok(()));
    assert_eq!(validate_modal_hex_field("1a2b3c", false), Ok(()));
    assert_eq!(validate_modal_hex_field("  #00ffaa  ", true), Ok(()));
    assert_eq!(validate_modal_hex_field("#000000", false), Ok(()));
    assert_eq!(validate_modal_hex_field("FFFFFF", true), Ok(()));

    for invalid in [
        "#", "#123", "#12345", "#1234567", "#12345G", "#12Z", "+12345", "#+12345", "-12345", "Red",
    ] {
        let bg_err =
            validate_modal_hex_field(invalid, true).expect_err("Invalid BG hex should be rejected");
        assert!(
            bg_err.contains("background hex color"),
            "Unexpected BG hex error for '{invalid}': {bg_err}"
        );
        let fg_err = validate_modal_hex_field(invalid, false)
            .expect_err("Invalid FG hex should be rejected");
        assert!(
            fg_err.contains("text hex color"),
            "Unexpected FG hex error for '{invalid}': {fg_err}"
        );
    }
}

#[test]
fn test_apply_modal_hex_change_loop_guard_and_state_transitions() {
    use super::{apply_modal_hex_change, normalize_modal_hex_color_spec};
    use crate::types::FilterEditState;

    // Closed modal ignores hex input events
    let mut closed = FilterEditState {
        is_open: false,
        bg_color_name: "Yellow".into(),
        ..Default::default()
    };
    assert!(!apply_modal_hex_change(&mut closed, "#112233", true));
    assert_eq!(closed.bg_color_name, "Yellow");

    // Programmatic sync loop guard preserves named colors and legacy names
    let mut modal = FilterEditState {
        is_open: true,
        bg_color_name: "Yellow".into(),
        fg_color_name: "Magenta".into(),
        programmatic_bg_hex: Some("#FFFF00".into()),
        programmatic_fg_hex: Some(String::new()),
        suggestions_open: true,
        suggestion_index: Some(0),
        ..Default::default()
    };
    assert!(!apply_modal_hex_change(&mut modal, "#FFFF00", true));
    assert_eq!(modal.bg_color_name, "Yellow");
    assert_eq!(modal.programmatic_bg_hex, None);
    assert!(modal.suggestions_open);

    assert!(!apply_modal_hex_change(&mut modal, "", false));
    assert_eq!(modal.fg_color_name, "Magenta");
    assert_eq!(modal.programmatic_fg_hex, None);

    // User typing valid hex normalizes uppercase, clears invalid flag, dismisses suggestions
    assert!(apply_modal_hex_change(&mut modal, "1a2b3c", true));
    assert_eq!(modal.bg_color_name, "#1A2B3C");
    assert!(!modal.bg_hex_invalid);
    assert!(!modal.suggestions_open);
    assert_eq!(modal.suggestion_index, None);

    assert!(apply_modal_hex_change(&mut modal, "  #fde68a ", false));
    assert_eq!(modal.fg_color_name, "#FDE68A");
    assert!(!modal.fg_hex_invalid);

    // Partial/invalid hex sets invalid flag while preserving prior valid color (no preview flicker)
    assert!(apply_modal_hex_change(&mut modal, "#12Z", true));
    assert!(modal.bg_hex_invalid);
    assert_eq!(modal.bg_color_name, "#1A2B3C");

    assert!(apply_modal_hex_change(&mut modal, "#", false));
    assert!(modal.fg_hex_invalid);
    assert_eq!(modal.fg_color_name, "#FDE68A");

    // Clearing hex text reverts to None / Default and clears invalid flag
    assert!(apply_modal_hex_change(&mut modal, "", true));
    assert_eq!(modal.bg_color_name, "None");
    assert!(!modal.bg_hex_invalid);

    assert!(apply_modal_hex_change(&mut modal, "   ", false));
    assert_eq!(modal.fg_color_name, "Default");
    assert!(!modal.fg_hex_invalid);

    // Normalization preserves named/legacy specs and canonicalizes hex literals
    assert_eq!(normalize_modal_hex_color_spec("#1a2b3c"), "#1A2B3C");
    assert_eq!(normalize_modal_hex_color_spec("abcdef"), "#ABCDEF");
    assert_eq!(normalize_modal_hex_color_spec("Yellow"), "Yellow");
    assert_eq!(normalize_modal_hex_color_spec("None"), "None");
    assert_eq!(normalize_modal_hex_color_spec("Magenta"), "Magenta");
}

#[test]
fn test_apply_imported_filter_tabs_deduplicates_duplicate_uuids() {
    use loganalysis_core::{FilterRule, FilterTabData};
    use std::collections::HashSet;

    let shared_id = FilterRule::default().id;
    let unique_id = FilterRule::default().id;
    let tabs = vec![
        FilterTabData {
            name: "Tab1".into(),
            filters: vec![
                FilterRule {
                    id: shared_id,
                    text: "first".into(),
                    ..Default::default()
                },
                FilterRule {
                    id: shared_id,
                    text: "second".into(),
                    ..Default::default()
                },
            ],
            ..Default::default()
        },
        FilterTabData {
            name: "Tab2".into(),
            filters: vec![
                FilterRule {
                    id: shared_id,
                    text: "third".into(),
                    ..Default::default()
                },
                FilterRule {
                    id: unique_id,
                    text: "unique".into(),
                    ..Default::default()
                },
            ],
            ..Default::default()
        },
    ];

    let deduped = super::apply_imported_filter_tabs(tabs).unwrap();
    assert_eq!(deduped[0].filters[0].id, shared_id);
    assert_eq!(deduped[1].filters[1].id, unique_id);
    let all_ids: HashSet<_> = deduped
        .iter()
        .flat_map(|t| t.filters.iter().map(|r| r.id))
        .collect();
    assert_eq!(all_ids.len(), 4);
}

#[test]
fn test_should_mark_profile_clean_rejects_concurrent_edits_or_loads() {
    use super::should_mark_profile_clean;

    assert!(should_mark_profile_clean(3, 3, 2, 2));
    assert!(!should_mark_profile_clean(4, 3, 2, 2));
    assert!(!should_mark_profile_clean(3, 3, 3, 2));
    assert!(!should_mark_profile_clean(4, 3, 3, 2));
}

#[test]
fn test_filter_edit_state_pattern_error_default_remap_and_validation() {
    use super::{remap_editing_index_on_delete, validate_filter_pattern};
    use crate::types::FilterEditState;

    let default_state = FilterEditState::default();
    assert_eq!(default_state.pattern_error, None);

    // Deleting a non-edited rule preserves pattern_error
    let mut modal_other = FilterEditState {
        is_open: true,
        editing_index: Some(2),
        pattern_error: Some("Invalid regex".to_string()),
        ..Default::default()
    };
    assert!(!remap_editing_index_on_delete(&mut modal_other, 0));
    assert_eq!(modal_other.editing_index, Some(1));
    assert_eq!(modal_other.pattern_error.as_deref(), Some("Invalid regex"));

    // Deleting the currently edited rule closes modal and clears pattern_error
    assert!(remap_editing_index_on_delete(&mut modal_other, 1));
    assert!(!modal_other.is_open);
    assert_eq!(modal_other.pattern_error, None);

    // Validation error messages & acceptance
    assert!(validate_filter_pattern("", false, false).is_err());
    let unclosed = validate_filter_pattern("[unclosed", true, true).unwrap_err();
    assert!(!unclosed.is_empty());
    assert!(validate_filter_pattern("(?=(a+)+)b", true, true).is_err());
    assert!(validate_filter_pattern("(?=a{300})b", true, true).is_err());
    assert!(validate_filter_pattern(r"ERROR\[\d+\]", true, true).is_ok());
    assert!(validate_filter_pattern("ERROR", false, false).is_ok());
}

#[test]
fn test_validate_filter_tab_name() {
    use super::{validate_filter_tab_name, MAX_FILTER_TAB_NAME_CHARS};

    assert!(validate_filter_tab_name("").is_err());
    assert!(validate_filter_tab_name("   \t\n  ").is_err());
    assert_eq!(
        validate_filter_tab_name("  Network Errors  "),
        Ok("Network Errors".to_string())
    );

    let exact_ascii = "a".repeat(MAX_FILTER_TAB_NAME_CHARS);
    assert_eq!(validate_filter_tab_name(&exact_ascii), Ok(exact_ascii));

    let exact_cjk = "가".repeat(MAX_FILTER_TAB_NAME_CHARS);
    assert_eq!(validate_filter_tab_name(&exact_cjk), Ok(exact_cjk));

    let too_long_ascii = "a".repeat(MAX_FILTER_TAB_NAME_CHARS + 1);
    assert!(validate_filter_tab_name(&too_long_ascii).is_err());

    let too_long_cjk = "한".repeat(MAX_FILTER_TAB_NAME_CHARS + 1);
    assert!(validate_filter_tab_name(&too_long_cjk).is_err());
}

#[test]
fn test_save_filters_serialized_with_registry() {
    use super::save_filters_serialized_with;
    use crate::workspace::persistence::{normalize_save_key, PathSaveRegistry};

    let dir = tempfile::TempDir::new().expect("create temp dir");
    let path_a = dir.path().join("a.json");
    let path_a_dot = dir.path().join(".").join("a.json");
    assert_eq!(normalize_save_key(&path_a), normalize_save_key(&path_a_dot));

    let registry = PathSaveRegistry::new();
    let (slot_stale, gen_stale) = registry.next_generation_for(&path_a);
    let (slot_fresh, gen_fresh) = registry.next_generation_for(&path_a_dot);

    assert!(
        !save_filters_serialized_with(&path_a, br#"{"tab":"STALE"}"#, gen_stale, &slot_stale)
            .unwrap()
    );
    assert!(!path_a.exists());

    assert!(save_filters_serialized_with(
        &path_a_dot,
        br#"{"tab":"FRESH"}"#,
        gen_fresh,
        &slot_fresh
    )
    .unwrap());
    assert_eq!(std::fs::read(&path_a).unwrap(), br#"{"tab":"FRESH"}"#);
}
