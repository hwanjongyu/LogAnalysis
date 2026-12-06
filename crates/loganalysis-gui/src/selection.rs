#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct SelectionModel {
    /// Active / lead visible row index used by single-line inspectors (Line Detail, Δt,
    /// Quick Filter, Bookmarks, Status Bar, Search start row, keyboard cursor).
    pub selected_row: Option<usize>,
    /// Backing log source index corresponding to `selected_row`.
    pub anchor_source_idx: Option<usize>,
    /// Pivot visible row index for `Shift+Click` and `Shift+Up/Down` range selection.
    pub range_anchor_row: Option<usize>,
    /// Normalized inclusive visible-row intervals `(start, end)`.
    /// Invariants:
    ///   1. `start <= end` for every `(start, end)` in `selected_ranges`.
    ///   2. Strictly sorted and non-adjacent: `prev.1 + 1 < next.0` for all consecutive pairs.
    ///   3. Whenever `selected_row` is `Some(r)`, `is_row_selected(r)` is `true` (`selected_row ∈ selected_ranges`).
    ///   4. `range_anchor_row` may point outside `selected_ranges` immediately after `Ctrl/Cmd+Click` toggles off a non-lead row;
    ///      when the lead row itself is toggled off while other rows remain, `range_anchor_row` moves to `next_lead`.
    ///   5. `selected_ranges.is_empty()` implies `selected_row.is_none()`.
    pub selected_ranges: Vec<(usize, usize)>,
}

impl SelectionModel {
    pub fn new() -> Self {
        Self::default()
    }

    /// Single-selects `row_idx` (plain click or non-Shift navigation).
    pub fn select(&mut self, row_idx: usize, source_idx: usize) {
        self.selected_row = Some(row_idx);
        self.anchor_source_idx = Some(source_idx);
        self.range_anchor_row = Some(row_idx);
        self.selected_ranges.clear();
        self.selected_ranges.push((row_idx, row_idx));
    }

    /// Toggles `row_idx` in/out of `selected_ranges` (`Ctrl/Cmd+Click`).
    /// Updates `range_anchor_row` and resolves lead `selected_row`/`anchor_source_idx`
    /// using `visible_indices`. No-op if toggling ON an out-of-bounds `row_idx`.
    pub fn toggle_row(&mut self, row_idx: usize, visible_indices: &[usize]) {
        let idx = self.selected_ranges.partition_point(|&(_s, e)| e < row_idx);
        if self
            .selected_ranges
            .get(idx)
            .is_some_and(|&(s, e)| s <= row_idx && row_idx <= e)
        {
            let (s, e) = self.selected_ranges[idx];
            if s == e {
                self.selected_ranges.remove(idx);
            } else if row_idx == s {
                self.selected_ranges[idx] = (s + 1, e);
            } else if row_idx == e {
                self.selected_ranges[idx] = (s, e - 1);
            } else {
                self.selected_ranges[idx] = (s, row_idx - 1);
                self.selected_ranges.insert(idx + 1, (row_idx + 1, e));
            }

            if self.selected_ranges.is_empty() {
                self.clear();
                return;
            }

            if self.selected_row == Some(row_idx) {
                let after = self.selected_ranges.partition_point(|&(s, _)| s < row_idx);
                let left = after.checked_sub(1).map(|i| self.selected_ranges[i].1);
                let right = self.selected_ranges.get(after).map(|&(s, _)| s);
                let next_lead = match (left, right) {
                    (Some(l), Some(r)) => {
                        if row_idx.saturating_sub(l) <= r.saturating_sub(row_idx) {
                            l
                        } else {
                            r
                        }
                    }
                    (Some(l), None) => l,
                    (None, Some(r)) => r,
                    (None, None) => unreachable!("selected_ranges checked non-empty"),
                };
                self.selected_row = Some(next_lead);
                self.range_anchor_row = Some(next_lead);
                self.anchor_source_idx =
                    resolve_selected_source_idx(visible_indices, Some(next_lead));
            } else {
                self.range_anchor_row = Some(row_idx);
            }
        } else {
            let Some(source_idx) = resolve_selected_source_idx(visible_indices, Some(row_idx))
            else {
                return;
            };
            self.merge_interval(row_idx, row_idx);
            self.range_anchor_row = Some(row_idx);
            self.selected_row = Some(row_idx);
            self.anchor_source_idx = Some(source_idx);
        }
    }

    /// Replaces `selected_ranges` with the contiguous range `[min..=max]` between
    /// `anchor_row` and `target_row`, keeping `range_anchor_row = Some(anchor_row)` fixed
    /// and moving lead to `(target_row, target_source_idx)`.
    pub fn select_range(&mut self, anchor_row: usize, target_row: usize, target_source_idx: usize) {
        let (start, end) = if anchor_row <= target_row {
            (anchor_row, target_row)
        } else {
            (target_row, anchor_row)
        };
        self.selected_ranges.clear();
        self.selected_ranges.push((start, end));
        self.range_anchor_row = Some(anchor_row);
        self.selected_row = Some(target_row);
        self.anchor_source_idx = Some(target_source_idx);
    }

    /// Unions the contiguous range `[min..=max]` between `anchor_row` and `target_row`
    /// into `selected_ranges` (`Ctrl/Cmd+Shift+Click`), normalizing overlaps/adjacencies,
    /// keeping `range_anchor_row = Some(anchor_row)` fixed, and moving lead to `target_row`.
    pub fn add_range(&mut self, anchor_row: usize, target_row: usize, target_source_idx: usize) {
        let (start, end) = if anchor_row <= target_row {
            (anchor_row, target_row)
        } else {
            (target_row, anchor_row)
        };
        self.merge_interval(start, end);
        self.range_anchor_row = Some(anchor_row);
        self.selected_row = Some(target_row);
        self.anchor_source_idx = Some(target_source_idx);
    }

    /// Selects all rows in `0..visible_indices.len()` as a single O(1) interval.
    pub fn select_all(&mut self, visible_indices: &[usize]) {
        if visible_indices.is_empty() {
            self.clear();
            return;
        }
        let last = visible_indices.len() - 1;
        let lead = self.selected_row.filter(|&r| r <= last).unwrap_or(0);
        self.selected_ranges.clear();
        self.selected_ranges.push((0, last));
        self.range_anchor_row = Some(0);
        self.selected_row = Some(lead);
        self.anchor_source_idx = visible_indices.get(lead).copied();
    }

    pub fn clear(&mut self) {
        self.selected_row = None;
        self.anchor_source_idx = None;
        self.range_anchor_row = None;
        self.selected_ranges.clear();
    }

    #[inline]
    pub fn is_empty(&self) -> bool {
        self.selected_ranges.is_empty() && self.selected_row.is_none()
    }

    #[inline]
    pub fn is_row_selected(&self, row_idx: usize) -> bool {
        let idx = self.selected_ranges.partition_point(|&(_s, e)| e < row_idx);
        self.selected_ranges
            .get(idx)
            .is_some_and(|&(s, e)| s <= row_idx && row_idx <= e)
    }

    pub fn selected_count(&self) -> usize {
        self.selected_ranges.iter().fold(0usize, |acc, &(s, e)| {
            acc.saturating_add((e - s).saturating_add(1))
        })
    }

    pub fn iter_selected_rows(&self) -> impl Iterator<Item = usize> + '_ {
        self.selected_ranges.iter().flat_map(|&(s, e)| s..=e)
    }

    /// Shifts selection indices after `raw_trimmed_count` leading lines are dropped from a rolling stream buffer,
    /// where `dropped_visible_rows` visible rows fell off the front of `visible_indices`.
    pub fn shift_on_trim(&mut self, dropped_visible_rows: usize, raw_trimmed_count: usize) {
        if raw_trimmed_count == 0 && dropped_visible_rows == 0 {
            return;
        }

        let was_single_selection = self.selected_count() <= 1;

        let mut anchor_evicted = false;
        if let Some(anchor) = self.anchor_source_idx {
            if anchor < raw_trimmed_count {
                if was_single_selection {
                    self.clear();
                    return;
                }
                self.anchor_source_idx = None;
                anchor_evicted = true;
            } else {
                self.anchor_source_idx = Some(anchor - raw_trimmed_count);
            }
        }

        if dropped_visible_rows > 0 {
            let mut shifted = Vec::with_capacity(self.selected_ranges.len());
            for &(s, e) in &self.selected_ranges {
                if e < dropped_visible_rows {
                    continue;
                }
                let ns = s.saturating_sub(dropped_visible_rows);
                let ne = e - dropped_visible_rows;
                shifted.push((ns, ne));
            }
            self.selected_ranges = shifted;

            self.range_anchor_row = self
                .range_anchor_row
                .and_then(|r| r.checked_sub(dropped_visible_rows));

            self.selected_row = self
                .selected_row
                .and_then(|r| r.checked_sub(dropped_visible_rows));
        }

        if !self.selected_ranges.is_empty() {
            if self.selected_row.is_none() {
                self.selected_row = Some(self.selected_ranges[0].0);
                self.anchor_source_idx = None;
            }
        } else {
            self.selected_row = None;
            self.range_anchor_row = None;
            if anchor_evicted {
                self.clear();
            }
        }
    }

    /// Reconciles `anchor_source_idx` from `visible_indices` when `selected_row` is `Some`
    /// but `anchor_source_idx` was invalidated (e.g., multi-select head trim promoted a new lead).
    pub fn reconcile_lead_source_idx(&mut self, visible_indices: &[usize]) {
        if let Some(row) = self.selected_row {
            self.anchor_source_idx = resolve_selected_source_idx(visible_indices, Some(row));
            if self.anchor_source_idx.is_none() {
                self.clamp_to_visible_len(visible_indices.len());
                self.anchor_source_idx =
                    resolve_selected_source_idx(visible_indices, self.selected_row);
            }
        }
    }

    /// Clamps intervals, `selected_row`, and `range_anchor_row` to `0..visible_len`.
    pub fn clamp_to_visible_len(&mut self, visible_len: usize) {
        if visible_len == 0 {
            self.clear();
            return;
        }
        let max_row = visible_len - 1;
        self.selected_ranges.retain_mut(|(s, e)| {
            if *s > max_row {
                return false;
            }
            if *e > max_row {
                *e = max_row;
            }
            true
        });
        if self.selected_ranges.is_empty() {
            self.clear();
            return;
        }
        self.range_anchor_row = self.range_anchor_row.map(|r| r.min(max_row));
        if self.selected_row.is_none_or(|r| !self.is_row_selected(r)) {
            self.selected_row = self.selected_ranges.last().map(|&(_, e)| e);
        }
    }

    fn merge_interval(&mut self, start: usize, end: usize) {
        let idx = self
            .selected_ranges
            .partition_point(|&(_s, e)| e.saturating_add(1) < start);
        let mut merged_start = start;
        let mut merged_end = end;
        let mut k = idx;
        while k < self.selected_ranges.len() && self.selected_ranges[k].0 <= end.saturating_add(1) {
            merged_start = merged_start.min(self.selected_ranges[k].0);
            merged_end = merged_end.max(self.selected_ranges[k].1);
            k += 1;
        }
        self.selected_ranges
            .splice(idx..k, std::iter::once((merged_start, merged_end)));
    }
}

/// Resolves the backing log source line index for a selected visible row without silently
/// falling back to line `0` when the selection or index mapping is absent or stale.
pub fn resolve_selected_source_idx(
    visible_indices: &[usize],
    selected_row: Option<usize>,
) -> Option<usize> {
    selected_row.and_then(|row| visible_indices.get(row).copied())
}

#[cfg(test)]
mod tests {
    use super::SelectionModel;

    #[test]
    fn test_selection_shift_on_trim() {
        let mut sel = SelectionModel::new();
        sel.select(15, 20);

        sel.shift_on_trim(0, 0);
        assert_eq!(sel.selected_row, Some(15));
        assert_eq!(sel.anchor_source_idx, Some(20));

        sel.shift_on_trim(5, 10);
        assert_eq!(sel.selected_row, Some(10));
        assert_eq!(sel.anchor_source_idx, Some(10));

        sel.shift_on_trim(5, 11);
        assert_eq!(sel.selected_row, None);
        assert_eq!(sel.anchor_source_idx, None);

        // Verify visible index space is independent from large raw buffer evictions
        sel.select(50, 25_000);
        sel.shift_on_trim(5, 20_000);
        assert_eq!(sel.selected_row, Some(45));
        assert_eq!(sel.anchor_source_idx, Some(5_000));

        // Verify visible row falling below dropped_visible_rows clears selected_row even if anchor survives
        sel.select(3, 25_000);
        sel.shift_on_trim(5, 20_000);
        assert_eq!(sel.selected_row, None);
        assert_eq!(sel.anchor_source_idx, Some(5_000));
    }

    #[test]
    fn test_resolve_selected_source_idx_bounds() {
        use super::resolve_selected_source_idx;

        // Absent selection or empty visible set must return None (never silently default to Some(0))
        assert_eq!(resolve_selected_source_idx(&[], None), None);
        assert_eq!(resolve_selected_source_idx(&[], Some(0)), None);
        assert_eq!(resolve_selected_source_idx(&[], Some(5)), None);

        let visible = [10usize, 25, 42];
        assert_eq!(resolve_selected_source_idx(&visible, None), None);
        assert_eq!(resolve_selected_source_idx(&visible, Some(0)), Some(10));
        assert_eq!(resolve_selected_source_idx(&visible, Some(1)), Some(25));
        assert_eq!(resolve_selected_source_idx(&visible, Some(2)), Some(42));
        assert_eq!(resolve_selected_source_idx(&visible, Some(3)), None);
        assert_eq!(
            resolve_selected_source_idx(&visible, Some(usize::MAX)),
            None
        );

        // Stale selection cleared by trim must resolve to None
        let mut sel = SelectionModel::new();
        sel.select(3, 50);
        sel.shift_on_trim(5, 10);
        assert_eq!(
            resolve_selected_source_idx(&visible, sel.selected_row),
            None
        );
    }

    #[test]
    fn test_selection_model_single_and_clear() {
        let mut sel = SelectionModel::new();
        assert!(sel.is_empty());
        assert_eq!(sel.selected_count(), 0);

        sel.select(4, 100);
        assert!(!sel.is_empty());
        assert_eq!(sel.selected_row, Some(4));
        assert_eq!(sel.anchor_source_idx, Some(100));
        assert_eq!(sel.range_anchor_row, Some(4));
        assert_eq!(sel.selected_ranges, vec![(4, 4)]);
        assert_eq!(sel.selected_count(), 1);
        assert!(sel.is_row_selected(4));
        assert!(!sel.is_row_selected(3));

        sel.clear();
        assert!(sel.is_empty());
        assert_eq!(sel.selected_row, None);
        assert_eq!(sel.anchor_source_idx, None);
        assert_eq!(sel.range_anchor_row, None);
        assert!(sel.selected_ranges.is_empty());
        assert_eq!(sel.selected_count(), 0);
    }

    #[test]
    fn test_toggle_row_discontiguous_and_lead_fallback() {
        let visible = [10usize, 20, 30, 40, 50, 60, 70];
        let mut sel = SelectionModel::new();

        // Toggle ON 2, 5, 3, 4 -> merges into [(2, 5)]
        sel.toggle_row(2, &visible);
        assert_eq!(sel.selected_ranges, vec![(2, 2)]);
        sel.toggle_row(5, &visible);
        assert_eq!(sel.selected_ranges, vec![(2, 2), (5, 5)]);
        sel.toggle_row(3, &visible);
        assert_eq!(sel.selected_ranges, vec![(2, 3), (5, 5)]);
        sel.toggle_row(4, &visible);
        assert_eq!(sel.selected_ranges, vec![(2, 5)]);
        assert_eq!(sel.selected_row, Some(4));
        assert_eq!(sel.anchor_source_idx, Some(50));

        // Toggle OFF middle row 3 (non-lead) -> splits to [(2, 2), (4, 5)]
        // range_anchor_row becomes Some(3) while lead stays 4 / source 50
        sel.toggle_row(3, &visible);
        assert_eq!(sel.selected_ranges, vec![(2, 2), (4, 5)]);
        assert_eq!(sel.range_anchor_row, Some(3));
        assert_eq!(sel.selected_row, Some(4));
        assert_eq!(sel.anchor_source_idx, Some(50));

        // Toggle OFF active lead row 4 -> nearest remaining is 5 (dist 1 vs dist 2 to 2)
        sel.toggle_row(4, &visible);
        assert_eq!(sel.selected_ranges, vec![(2, 2), (5, 5)]);
        assert_eq!(sel.selected_row, Some(5));
        assert_eq!(sel.range_anchor_row, Some(5));
        assert_eq!(sel.anchor_source_idx, Some(60));

        // Tie-break left on equal distance: [(2, 2), (4, 4), (6, 6)], toggle OFF lead 4 -> 2
        let mut tie_sel = SelectionModel::new();
        tie_sel.toggle_row(2, &visible);
        tie_sel.toggle_row(6, &visible);
        tie_sel.toggle_row(4, &visible);
        assert_eq!(tie_sel.selected_ranges, vec![(2, 2), (4, 4), (6, 6)]);
        assert_eq!(tie_sel.selected_row, Some(4));
        tie_sel.toggle_row(4, &visible);
        assert_eq!(tie_sel.selected_ranges, vec![(2, 2), (6, 6)]);
        assert_eq!(tie_sel.selected_row, Some(2));
        assert_eq!(tie_sel.range_anchor_row, Some(2));
        assert_eq!(tie_sel.anchor_source_idx, Some(30));

        // Toggle OFF remaining rows -> empty
        tie_sel.toggle_row(6, &visible);
        assert_eq!(tie_sel.range_anchor_row, Some(6));
        assert_eq!(tie_sel.selected_row, Some(2));
        assert_eq!(tie_sel.anchor_source_idx, Some(30));
        tie_sel.toggle_row(2, &visible);
        assert!(tie_sel.is_empty());
        assert_eq!(tie_sel.range_anchor_row, None);
        assert_eq!(tie_sel.selected_row, None);
        assert_eq!(tie_sel.anchor_source_idx, None);

        // Toggle ON out-of-bounds row -> no-op
        tie_sel.toggle_row(99, &visible);
        assert!(tie_sel.is_empty());
    }

    #[test]
    fn test_select_range_and_add_range() {
        let mut sel = SelectionModel::new();
        sel.select_range(3, 8, 80);
        assert_eq!(sel.selected_ranges, vec![(3, 8)]);
        assert_eq!(sel.range_anchor_row, Some(3));
        assert_eq!(sel.selected_row, Some(8));
        assert_eq!(sel.anchor_source_idx, Some(80));

        sel.select_range(8, 3, 30);
        assert_eq!(sel.selected_ranges, vec![(3, 8)]);
        assert_eq!(sel.range_anchor_row, Some(8));
        assert_eq!(sel.selected_row, Some(3));
        assert_eq!(sel.anchor_source_idx, Some(30));

        // add_range unions overlapping and adjacent ranges into normalized disjoint intervals
        let mut add_sel = SelectionModel::new();
        add_sel.select(1, 10);
        add_sel.add_range(5, 7, 70);
        assert_eq!(add_sel.selected_ranges, vec![(1, 1), (5, 7)]);
        // Adjacent union (2..=4 bridges (1,1) and (5,7))
        add_sel.add_range(2, 4, 40);
        assert_eq!(add_sel.selected_ranges, vec![(1, 7)]);
        assert_eq!(add_sel.range_anchor_row, Some(2));
        assert_eq!(add_sel.selected_row, Some(4));
        // Non-adjacent interval
        add_sel.add_range(10, 12, 120);
        assert_eq!(add_sel.selected_ranges, vec![(1, 7), (10, 12)]);
        assert_eq!(add_sel.selected_count(), 10);
        let collected: Vec<usize> = add_sel.iter_selected_rows().collect();
        assert_eq!(collected, vec![1, 2, 3, 4, 5, 6, 7, 10, 11, 12]);
        // Overlapping union across disjoint intervals (6..=11 merges (1, 7) and (10, 12))
        add_sel.add_range(6, 11, 110);
        assert_eq!(add_sel.selected_ranges, vec![(1, 12)]);
        assert_eq!(add_sel.range_anchor_row, Some(6));
        assert_eq!(add_sel.selected_row, Some(11));
        assert_eq!(add_sel.anchor_source_idx, Some(110));
        assert_eq!(add_sel.selected_count(), 12);
    }

    #[test]
    fn test_select_all_and_scale_o1_interval() {
        let mut sel = SelectionModel::new();
        sel.select(2, 20);
        sel.select_all(&[]);
        assert!(sel.is_empty());

        let small_vis = [100, 200, 300, 400];
        sel.select(2, 300);
        sel.select_all(&small_vis);
        assert_eq!(sel.selected_ranges, vec![(0, 3)]);
        assert_eq!(sel.range_anchor_row, Some(0));
        assert_eq!(sel.selected_row, Some(2));
        assert_eq!(sel.anchor_source_idx, Some(300));

        // 2,000,000 rows represented as 1 O(1) interval
        let large_vis: Vec<usize> = (0..2_000_000).collect();
        let mut large_sel = SelectionModel::new();
        large_sel.select_all(&large_vis);
        assert_eq!(large_sel.selected_ranges.len(), 1);
        assert_eq!(large_sel.selected_ranges, vec![(0, 1_999_999)]);
        assert_eq!(large_sel.selected_count(), 2_000_000);
        assert!(large_sel.is_row_selected(0));
        assert!(large_sel.is_row_selected(1_234_567));
        assert!(!large_sel.is_row_selected(2_000_000));
    }

    #[test]
    fn test_shift_on_trim_preserves_existing_and_multiselect() {
        // Case 1: multi-select [(2, 3), (8, 10)] with lead at row 2 and evicted lead source (< 100)
        let mut sel_evicted = SelectionModel {
            selected_row: Some(2),
            anchor_source_idx: Some(50),
            range_anchor_row: Some(2),
            selected_ranges: vec![(2, 3), (8, 10)],
        };
        sel_evicted.shift_on_trim(5, 100);
        assert_eq!(sel_evicted.selected_ranges, vec![(3, 5)]);
        assert_eq!(sel_evicted.selected_row, Some(3));
        assert_eq!(sel_evicted.anchor_source_idx, None);

        // Case 2: multi-select [(2, 3), (8, 10)] with lead at row 2 and surviving lead source (>= 100)
        // Still clears stale anchor_source_idx = None so reconcile_lead_source_idx resolves promoted row 3
        let mut sel_surviving = SelectionModel {
            selected_row: Some(2),
            anchor_source_idx: Some(150),
            range_anchor_row: Some(2),
            selected_ranges: vec![(2, 3), (8, 10)],
        };
        sel_surviving.shift_on_trim(5, 100);
        assert_eq!(sel_surviving.selected_ranges, vec![(3, 5)]);
        assert_eq!(sel_surviving.selected_row, Some(3));
        assert_eq!(sel_surviving.anchor_source_idx, None);

        // Case 3: emptied intervals with surviving anchor_source_idx and pre-existing range_anchor_row
        let mut sel_emptied = SelectionModel {
            selected_row: Some(1),
            anchor_source_idx: Some(25_000),
            range_anchor_row: Some(10),
            selected_ranges: vec![(1, 2)],
        };
        sel_emptied.shift_on_trim(5, 20_000);
        assert!(sel_emptied.selected_ranges.is_empty());
        assert_eq!(sel_emptied.selected_row, None);
        assert_eq!(sel_emptied.range_anchor_row, None);
        assert_eq!(sel_emptied.anchor_source_idx, Some(5_000));
    }

    #[test]
    fn test_reconcile_lead_source_idx_after_clamp() {
        let visible = [100usize, 200, 300];
        let mut sel = SelectionModel {
            selected_row: Some(10),
            anchor_source_idx: None,
            range_anchor_row: Some(10),
            selected_ranges: vec![(1, 10)],
        };
        sel.reconcile_lead_source_idx(&visible);
        assert_eq!(sel.selected_ranges, vec![(1, 2)]);
        assert_eq!(sel.selected_row, Some(2));
        assert_eq!(sel.range_anchor_row, Some(2));
        assert_eq!(sel.anchor_source_idx, Some(300));
    }

    #[test]
    fn test_clamp_to_visible_len() {
        let mut sel = SelectionModel {
            selected_row: Some(12),
            anchor_source_idx: Some(999),
            range_anchor_row: Some(12),
            selected_ranges: vec![(2, 4), (8, 15)],
        };
        sel.clamp_to_visible_len(10);
        assert_eq!(sel.selected_ranges, vec![(2, 4), (8, 9)]);
        assert_eq!(sel.range_anchor_row, Some(9));
        assert_eq!(sel.selected_row, Some(9));

        sel.clamp_to_visible_len(0);
        assert!(sel.is_empty());
        assert_eq!(sel.selected_row, None);
        assert_eq!(sel.anchor_source_idx, None);
        assert_eq!(sel.range_anchor_row, None);
    }

    #[test]
    fn test_shift_on_trim_enforces_invariant_5_when_ranges_drain_with_out_of_sync_lead() {
        let mut sel = SelectionModel {
            selected_row: Some(10),
            anchor_source_idx: None,
            range_anchor_row: Some(10),
            selected_ranges: vec![(1, 2)],
        };
        sel.shift_on_trim(5, 100);
        assert!(sel.selected_ranges.is_empty());
        assert_eq!(sel.selected_row, None);
        assert_eq!(sel.range_anchor_row, None);
        assert!(sel.is_empty());
    }
}
