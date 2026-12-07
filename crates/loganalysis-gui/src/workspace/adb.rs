use crossbeam_channel::{bounded, TryRecvError};
use gpui::*;
use loganalysis_core::*;
use std::sync::atomic::Ordering;
use std::sync::Arc;
use std::time::Duration;

use super::LogAnalysisWorkspace;

pub(crate) const ANALYTICS_PAGE_SIZE: usize = 1024;

/// Copy-on-Write paged mirror of filtered rows storing `(abs_source_idx, style)` in
/// `1024`-entry `Arc` pages so streaming analytics snapshots avoid multi-MB UI-thread clones.
#[derive(Clone, Default)]
pub(crate) struct PagedAnalyticsRows {
    pages: Vec<Arc<Vec<(usize, ResolvedStyle)>>>,
    len: usize,
}

impl PagedAnalyticsRows {
    pub(crate) fn new() -> Self {
        Self::default()
    }

    pub(crate) fn len(&self) -> usize {
        self.len
    }

    pub(crate) fn rebuild_from_filter_result(res: &FilterResult, total_trimmed: usize) -> Self {
        let mut pages = Vec::with_capacity(res.visible_indices.len().div_ceil(ANALYTICS_PAGE_SIZE));
        let mut current: Vec<(usize, ResolvedStyle)> =
            Vec::with_capacity(ANALYTICS_PAGE_SIZE.min(res.visible_indices.len()));
        for (&idx, &style) in res.visible_indices.iter().zip(res.visible_styles.iter()) {
            current.push((total_trimmed.saturating_add(idx), style));
            if current.len() == ANALYTICS_PAGE_SIZE {
                pages.push(Arc::new(std::mem::replace(
                    &mut current,
                    Vec::with_capacity(ANALYTICS_PAGE_SIZE),
                )));
            }
        }
        if !current.is_empty() {
            pages.push(Arc::new(current));
        }
        Self {
            pages,
            len: res.visible_indices.len(),
        }
    }

    /// Drops leading entries whose absolute source index is `< new_total_trimmed` while keeping
    /// all surviving trailing `Arc` pages shared untouched.
    pub(crate) fn trim_before(&mut self, new_total_trimmed: usize) {
        if new_total_trimmed == 0 || self.pages.is_empty() {
            return;
        }
        let mut dropped_full_pages = 0usize;
        for page in &self.pages {
            if page
                .last()
                .is_some_and(|&(abs_idx, _)| abs_idx < new_total_trimmed)
            {
                self.len = self.len.saturating_sub(page.len());
                dropped_full_pages += 1;
            } else {
                break;
            }
        }
        if dropped_full_pages > 0 {
            self.pages.drain(..dropped_full_pages);
        }
        if let Some(first_page) = self.pages.first_mut() {
            if first_page
                .first()
                .is_some_and(|&(abs_idx, _)| abs_idx < new_total_trimmed)
            {
                let split = first_page.partition_point(|&(abs_idx, _)| abs_idx < new_total_trimmed);
                if split > 0 {
                    Arc::make_mut(first_page).drain(..split);
                    self.len = self.len.saturating_sub(split);
                }
            }
        }
    }

    /// Appends newly visible rows `res.visible_indices[prev_visible_len..]` into the tail page.
    pub(crate) fn append_batch(
        &mut self,
        res: &FilterResult,
        prev_visible_len: usize,
        total_trimmed: usize,
    ) {
        let end = res.visible_indices.len().min(res.visible_styles.len());
        if prev_visible_len >= end {
            return;
        }
        for (&idx, &style) in res.visible_indices[prev_visible_len..end]
            .iter()
            .zip(res.visible_styles[prev_visible_len..end].iter())
        {
            let entry = (total_trimmed.saturating_add(idx), style);
            if self
                .pages
                .last()
                .is_some_and(|last| last.len() < ANALYTICS_PAGE_SIZE)
            {
                let last_arc = self.pages.last_mut().expect("tail page exists");
                Arc::make_mut(last_arc).push(entry);
            } else {
                let mut page = Vec::with_capacity(ANALYTICS_PAGE_SIZE);
                page.push(entry);
                self.pages.push(Arc::new(page));
            }
            self.len += 1;
        }
    }

    /// Converts absolute indices back to local source indices off the UI thread.
    pub(crate) fn materialize_local(
        &self,
        snapshot_total_trimmed: usize,
    ) -> (Vec<usize>, Vec<ResolvedStyle>) {
        let mut indices = Vec::with_capacity(self.len);
        let mut styles = Vec::with_capacity(self.len);
        for page in &self.pages {
            for &(abs_idx, style) in page.iter() {
                indices.push(abs_idx.saturating_sub(snapshot_total_trimmed));
                styles.push(style);
            }
        }
        (indices, styles)
    }
}

#[derive(Clone)]
pub(crate) enum SnapshotPayload {
    SharedResult(Arc<FilterResult>),
    Paged {
        rows: PagedAnalyticsRows,
        snapshot_total_trimmed: usize,
    },
}

#[derive(Clone)]
pub(crate) struct StreamAnalyticsJob {
    src: Arc<ActiveLogSource>,
    payload: SnapshotPayload,
    include_timeline: bool,
    analytics_gen: u64,
    source_gen: u64,
}

/// Returns `true` when an analytics computation is needed for `(revision, include_timeline)`.
#[inline]
pub(crate) fn should_schedule_stream_analytics(
    last_snapshot: Option<(u64, bool)>,
    current_key: (u64, bool),
) -> bool {
    last_snapshot != Some(current_key)
}

/// Computes the exact newly visible filtered line delta when resuming from a paused ADB stream.
#[inline]
pub(crate) fn compute_resume_unseen_delta(
    pre_reconcile_visible_len: usize,
    baseline_visible: usize,
) -> usize {
    pre_reconcile_visible_len.saturating_sub(baseline_visible)
}

/// Returns `true` when an async analytics computation matches the active log source and generation.
#[inline]
pub(crate) fn is_stream_analytics_result_current(
    current_analytics_gen: u64,
    job_analytics_gen: u64,
    current_source_gen: u64,
    job_source_gen: u64,
    has_log_source: bool,
) -> bool {
    has_log_source
        && current_analytics_gen == job_analytics_gen
        && current_source_gen == job_source_gen
}

/// Shifts `result` head indices and decrements trimmed hit counters (`[INV-09]`)
/// without evaluating any new lines (`0..0`).
pub(crate) fn trim_filter_result_head_only(
    result: &mut FilterResult,
    source: &ActiveLogSource,
    compiled: &CompiledStreamFilters,
    trimmed: usize,
    show_only: bool,
) {
    if trimmed > 0 {
        compiled.append_streaming_batch(result, source, 0..0, trimmed, show_only);
    }
}

/// Returns `true` when an async full-buffer `reapply_filters` pass for the active
/// `filter_cancel_gen` generation is currently in flight for the live stream.
#[inline]
pub(crate) fn is_full_reapply_in_flight(pending_gen: Option<u64>, current_cancel_gen: u64) -> bool {
    pending_gen.is_some_and(|g| g == current_cancel_gen)
}

async fn compute_and_apply_stream_analytics(
    this: &WeakEntity<LogAnalysisWorkspace>,
    async_cx: &mut AsyncApp,
    bg_executor: &BackgroundExecutor,
    job: StreamAnalyticsJob,
) {
    let src_for_compute = job.src;
    let payload = job.payload;
    let include_timeline = job.include_timeline;
    let analytics_gen = job.analytics_gen;
    let source_gen = job.source_gen;

    let (heatmap, timeline) = bg_executor
        .spawn(async move {
            let owned_vectors;
            let (indices_slice, styles_slice): (&[usize], &[ResolvedStyle]) = match &payload {
                SnapshotPayload::SharedResult(res) => (&res.visible_indices, &res.visible_styles),
                SnapshotPayload::Paged {
                    rows,
                    snapshot_total_trimmed,
                } => {
                    owned_vectors = rows.materialize_local(*snapshot_total_trimmed);
                    (&owned_vectors.0, &owned_vectors.1)
                }
            };
            let hm = Arc::new(HeatmapData::compute(
                &*src_for_compute,
                indices_slice,
                styles_slice,
                200,
            ));
            let tl = if include_timeline {
                Some(Arc::new(EpsTimelineData::compute(
                    &*src_for_compute,
                    indices_slice,
                    styles_slice,
                    80,
                )))
            } else {
                None
            };
            (hm, tl)
        })
        .await;

    let _ = this.update(async_cx, |workspace, cx| {
        if is_stream_analytics_result_current(
            workspace.analytics_cancel_gen.load(Ordering::SeqCst),
            analytics_gen,
            workspace.primary_source_gen,
            source_gen,
            workspace.log_source.is_some(),
        ) {
            workspace.heatmap_data = Some(heatmap);
            if timeline.is_some() && workspace.is_timeline_visible {
                workspace.timeline_data = timeline;
            }
            cx.notify();
        }
    });
}

/// Appends one or more incoming log chunks to a streaming [`ActiveLogSource`] using
/// copy-on-write (`Arc::get_mut` when unique; page-`Arc` clone when shared with a
/// background filter/analytics snapshot), returning `(new_line_count, trimmed_count)`.
pub(crate) fn append_stream_chunks_cow(
    source: &mut Arc<ActiveLogSource>,
    chunks: impl IntoIterator<Item = Vec<String>>,
) -> (usize, usize) {
    if let Some(active_src) = Arc::get_mut(source) {
        if let ActiveLogSource::Stream(ref mut stream) = active_src {
            for chunk in chunks {
                stream.append_chunk(chunk);
            }
            let trimmed = stream.trim_if_needed().unwrap_or(0);
            return (stream.line_count(), trimmed);
        }
        return (0, 0);
    }
    if let ActiveLogSource::Stream(ref stream) = **source {
        let mut new_stream = stream.clone();
        for chunk in chunks {
            new_stream.append_chunk(chunk);
        }
        let trimmed = new_stream.trim_if_needed().unwrap_or(0);
        let new_len = new_stream.line_count();
        *source = Arc::new(ActiveLogSource::Stream(new_stream));
        return (new_len, trimmed);
    }
    (0, 0)
}

impl LogAnalysisWorkspace {
    /// Returns rich metadata for currently selected ADB device
    pub fn get_selected_device_info(&self) -> Option<&loganalysis_core::AdbDeviceInfo> {
        let serial = self.adb.selected_device.as_ref()?;
        self.adb.device_details.iter().find(|d| &d.serial == serial)
    }

    /// Selects an ADB device by serial and updates state
    pub fn select_adb_device(&mut self, serial: String, cx: &mut Context<Self>) {
        self.adb.selected_device = Some(serial.clone());
        self.adb.is_device_selector_open = false;
        if let Some(dev) = self.adb.device_details.iter().find(|d| d.serial == serial) {
            self.status_text = format!("Selected ADB device: {}", dev.display_name()).into();
        } else {
            self.status_text = format!("Selected ADB device: {}", serial).into();
        }
        cx.notify();
    }

    /// Toggles the floating device selector dropdown
    pub fn toggle_device_selector(&mut self, cx: &mut Context<Self>) {
        self.adb.is_device_selector_open = !self.adb.is_device_selector_open;
        if self.adb.is_device_selector_open {
            self.is_overflow_menu_open = false;
        }
        cx.notify();
    }

    /// Closes the floating device selector dropdown if open
    pub fn close_device_selector(&mut self, cx: &mut Context<Self>) {
        if self.adb.is_device_selector_open {
            self.adb.is_device_selector_open = false;
            cx.notify();
        }
    }

    /// Scans for connected ADB devices asynchronously with rich metadata
    pub fn refresh_adb_devices(&mut self, cx: &mut Context<Self>) {
        self.adb.scan_gen = self.adb.scan_gen.wrapping_add(1);
        let scan_gen = self.adb.scan_gen;
        self.adb.is_scanning = true;
        self.status_text = "Scanning ADB devices...".into();
        cx.notify();

        cx.spawn(move |this: WeakEntity<Self>, cx: &mut AsyncApp| {
            let bg_executor = cx.background_executor().clone();
            let mut async_cx = cx.clone();

            async move {
                let res = bg_executor
                    .spawn(async move {
                        loganalysis_core::scan_adb_device_details(Duration::from_secs(2))
                    })
                    .await;

                let _ = this.update(&mut async_cx, |workspace, cx| {
                    if workspace.adb.scan_gen != scan_gen {
                        return;
                    }
                    workspace.adb.is_scanning = false;
                    match res {
                        Ok(devices) => {
                            let ready_devices: Vec<String> = devices
                                .iter()
                                .filter(|d| d.is_ready())
                                .map(|d| d.serial.clone())
                                .collect();

                            // Preserve existing selection if still available and ready
                            if let Some(curr) = &workspace.adb.selected_device {
                                if !ready_devices.contains(curr) {
                                    workspace.adb.selected_device = ready_devices.first().cloned();
                                }
                            } else {
                                workspace.adb.selected_device = ready_devices.first().cloned();
                            }

                            workspace.adb.devices = ready_devices;
                            workspace.adb.device_details = devices;

                            if let Some(info) = workspace.get_selected_device_info() {
                                workspace.status_text = format!(
                                    "ADB connected: {} ({} found)",
                                    info.short_name(),
                                    workspace.adb.device_details.len()
                                )
                                .into();
                            } else if !workspace.adb.device_details.is_empty() {
                                workspace.status_text = format!(
                                    "Found {} ADB devices (none authorized)",
                                    workspace.adb.device_details.len()
                                )
                                .into();
                            } else {
                                workspace.status_text = "No ADB devices connected".into();
                            }
                        }
                        Err(e) => {
                            workspace.status_text = format!("ADB scan error: {}", e).into();
                        }
                    }
                    cx.notify();
                });
            }
        })
        .detach();
    }

    /// Starts streaming logcat from selected ADB device with zero-copy chunk ingestion
    pub fn start_adb_stream(&mut self, cx: &mut Context<Self>) {
        if self.adb.is_streaming {
            return;
        }

        // Close device selector dropdown if open
        self.adb.is_device_selector_open = false;

        // Auto-select first available ready device if none selected
        if self.adb.selected_device.is_none() {
            if let Some(first) = self.adb.devices.first() {
                self.adb.selected_device = Some(first.clone());
            }
        }

        let serial = self.adb.selected_device.as_deref();
        let target_display = if let Some(info) = self.get_selected_device_info() {
            info.display_name()
        } else if let Some(s) = serial {
            s.to_string()
        } else {
            "Default Device".to_string()
        };

        // Bounded ingestion channel (256 chunks) prevents unbounded memory blowup on bursts
        let (tx, rx) = bounded(256);
        let stop_flag = Arc::new(std::sync::atomic::AtomicBool::new(false));

        match start_logcat_stream(serial, tx, stop_flag.clone()) {
            Ok(handle) => {
                let stream_gen = self.advance_primary_source_gen();
                self.adb.stream_handle = Some(handle);
                self.adb.is_streaming = true;
                self.adb.is_paused = false;
                self.adb.auto_scroll = true;
                self.adb.clear_paused_buffer();
                self.adb.clear_unseen_live_lines();

                self.reset_derived_log_state();
                let stream_buf = StreamLogBuffer::default();
                self.primary_source_truncated = false;
                self.log_source = Some(Arc::new(ActiveLogSource::Stream(stream_buf)));
                let compiled = self.rebuild_cached_stream_filters();
                self.filter_result =
                    Some(Arc::new(FilterResult::empty_for_rules(compiled.rules())));
                self.analytics_rows_mirror = Some(PagedAnalyticsRows::new());
                self.adb.pending_full_reapply_gen = None;
                self.active_file_name = None;
                self.status_text = format!("Streaming live ADB: {}", target_display).into();

                // Non-blocking async loop with batching, throttling & bounded buffers to avoid starving GPUI executor
                cx.spawn(move |this: WeakEntity<Self>, cx: &mut AsyncApp| {
                    let mut async_cx = cx.clone();
                    let timer_executor = cx.background_executor().clone();
                    async move {
                        let mut last_reapply = std::time::Instant::now();
                        let mut pending_filter_reapply = false;
                        let mut accumulated_trimmed = 0usize;

                        // P1 Fix: Throttle HeatmapData::compute and EpsTimelineData::compute
                        // to at most once every 150-200ms during active streaming, or when stream is idle/paused,
                        // preventing Rayon parallel reductions from blocking the GPUI main thread during high-rate bursts.
                        const STREAMING_ANALYTICS_THROTTLE: Duration = Duration::from_millis(150);
                        let mut last_analytics_compute = std::time::Instant::now()
                            .checked_sub(STREAMING_ANALYTICS_THROTTLE)
                            .unwrap_or_else(std::time::Instant::now);
                        let mut pending_analytics_compute = false;

                        loop {
                            let mut batch = Vec::new();
                            let mut is_disconnected = false;

                            // Drain available chunks up to 5000 lines
                            loop {
                                match rx.try_recv() {
                                    Ok(chunk) => {
                                        batch.extend(chunk);
                                        if batch.len() >= 5000 {
                                            break;
                                        }
                                    }
                                    Err(TryRecvError::Empty) => break,
                                    Err(TryRecvError::Disconnected) => {
                                        is_disconnected = true;
                                        break;
                                    }
                                }
                            }

                            if !batch.is_empty() {
                                let should_compute_analytics = last_analytics_compute.elapsed()
                                    >= STREAMING_ANALYTICS_THROTTLE
                                    || is_disconnected;

                                let (should_continue, tr, analytics_job) = this
                                    .update(&mut async_cx, |workspace, cx| {
                                        if workspace.primary_source_gen != stream_gen
                                            || !workspace.adb.is_streaming
                                        {
                                            return (false, 0, None);
                                        }
                                        let mut trimmed_count = 0;
                                        let mut analytics_job = None;

                                        if workspace.adb.is_paused {
                                            // Buffer chunks with bounded capacity to prevent OOM
                                            let chunk_len = batch.len();
                                            workspace.adb.paused_line_count += chunk_len;
                                            workspace.adb.paused_buffer.push_back(batch);

                                            while workspace.adb.paused_line_count
                                                > loganalysis_core::MAX_MONITOR_LINES
                                            {
                                                if let Some(front) =
                                                    workspace.adb.paused_buffer.pop_front()
                                                {
                                                    workspace.adb.paused_line_count = workspace
                                                        .adb
                                                        .paused_line_count
                                                        .saturating_sub(front.len());
                                                } else {
                                                    break;
                                                }
                                            }
                                        } else if let Some(src) = &mut workspace.log_source {
                                            let batch_len = batch.len();
                                            let prev_visible_len = workspace
                                                .filter_result
                                                .as_ref()
                                                .map_or(0, |r| r.visible_indices.len());
                                            let mut dropped_visible = 0usize;
                                            let (new_total_len, new_lines_range, trimmed) = {
                                                let (len, tr) =
                                                    append_stream_chunks_cow(src, [batch]);
                                                let start = len.saturating_sub(batch_len);
                                                (len, start..len, tr)
                                            };
                                            trimmed_count = trimmed;
                                            if trimmed > 0 {
                                                workspace.search_ctrl.abort_ongoing_searches();
                                                dropped_visible = workspace
                                                    .filter_result
                                                    .as_ref()
                                                    .map_or(0, |res| {
                                                        res.visible_indices
                                                            .partition_point(|&idx| idx < trimmed)
                                                    });
                                                if workspace.bookmarks.shift_on_trim(trimmed)
                                                    && workspace.input_focus
                                                        == crate::types::InputFocusTarget::BookmarkNote
                                                {
                                                    workspace.input_focus =
                                                        crate::types::InputFocusTarget::None;
                                                }
                                                workspace
                                                    .selection
                                                    .shift_on_trim(dropped_visible, trimmed);
                                                if workspace.filter_result.is_none()
                                                    || workspace.selection.selected_row.is_none()
                                                {
                                                    workspace
                                                        .reset_line_detail_scroll_if_line_changed();
                                                }
                                                workspace
                                                    .adjust_primary_scroll_on_trim(dropped_visible);
                                            }

                                            // Incremental filtering: evaluate only newly arrived lines without full buffer Rayon pass
                                            let full_reapply_in_flight = is_full_reapply_in_flight(
                                                workspace.adb.pending_full_reapply_gen,
                                                workspace.filter_cancel_gen.load(Ordering::SeqCst),
                                            );
                                            let compiled = workspace.ensure_cached_stream_filters();
                                            let mut has_filter_result = false;
                                            let mut visible_count = 0usize;
                                            if full_reapply_in_flight {
                                                if let (Some(filter_res), Some(src_ref)) = (
                                                    &mut workspace.filter_result,
                                                    &workspace.log_source,
                                                ) {
                                                    has_filter_result = true;
                                                    if trimmed > 0 {
                                                        let show_only = workspace.show_only_filtered;
                                                        let res_mut = Arc::make_mut(filter_res);
                                                        trim_filter_result_head_only(
                                                            res_mut,
                                                            src_ref,
                                                            &compiled,
                                                            trimmed,
                                                            show_only,
                                                        );
                                                        if workspace.selection.selected_row.is_some()
                                                            && workspace
                                                                .selection
                                                                .anchor_source_idx
                                                                .is_none()
                                                        {
                                                            workspace
                                                                .selection
                                                                .reconcile_lead_source_idx(
                                                                    &res_mut.visible_indices,
                                                                );
                                                        }
                                                        workspace.filter_result_revision = workspace
                                                            .filter_result_revision
                                                            .wrapping_add(1);
                                                        let current_total_trimmed =
                                                            src_ref.total_trimmed();
                                                        if let Some(mirror) =
                                                            workspace.analytics_rows_mirror.as_mut()
                                                        {
                                                            mirror.trim_before(current_total_trimmed);
                                                        }
                                                    }
                                                    visible_count = filter_res.visible_indices.len();
                                                    let total_matched = filter_res.total_matched_lines;
                                                    workspace.status_text = format!(
                                                        "Visible: {} / {} lines ({} matched)",
                                                        visible_count, new_total_len, total_matched
                                                    )
                                                    .into();
                                                }
                                            } else if let (Some(filter_res), Some(src_ref)) = (
                                                &mut workspace.filter_result,
                                                &workspace.log_source,
                                            ) {
                                                has_filter_result = true;
                                                let show_only = workspace.show_only_filtered;
                                                let res_mut = Arc::make_mut(filter_res);
                                                compiled.append_streaming_batch(
                                                    res_mut,
                                                    &**src_ref,
                                                    new_lines_range,
                                                    trimmed,
                                                    show_only,
                                                );
                                                if workspace.selection.selected_row.is_some()
                                                    && workspace
                                                        .selection
                                                        .anchor_source_idx
                                                        .is_none()
                                                {
                                                    workspace
                                                        .selection
                                                        .reconcile_lead_source_idx(
                                                            &res_mut.visible_indices,
                                                        );
                                                }

                                                visible_count = res_mut.visible_indices.len();
                                                let total_matched = res_mut.total_matched_lines;
                                                let current_total_trimmed = src_ref.total_trimmed();
                                                workspace.filter_result_revision =
                                                    workspace.filter_result_revision.wrapping_add(1);
                                                if let Some(mirror) =
                                                    workspace.analytics_rows_mirror.as_mut()
                                                {
                                                    if trimmed > 0 {
                                                        mirror.trim_before(current_total_trimmed);
                                                    }
                                                    let prev_mirror_len = mirror.len();
                                                    mirror.append_batch(
                                                        res_mut,
                                                        prev_mirror_len,
                                                        current_total_trimmed,
                                                    );
                                                } else {
                                                    workspace.analytics_rows_mirror = Some(
                                                        PagedAnalyticsRows::rebuild_from_filter_result(
                                                            res_mut,
                                                            current_total_trimmed,
                                                        ),
                                                    );
                                                }

                                                workspace.status_text = format!(
                                                    "Visible: {} / {} lines ({} matched)",
                                                    visible_count, new_total_len, total_matched
                                                )
                                                .into();
                                            }
                                            if trimmed > 0 && has_filter_result {
                                                workspace
                                                    .reset_line_detail_scroll_if_line_changed();
                                            }
                                            if has_filter_result {
                                                // Offload heavy Rayon HeatmapData & EpsTimelineData computation to background executor
                                                if should_compute_analytics
                                                    && !full_reapply_in_flight
                                                {
                                                    analytics_job =
                                                        workspace.prepare_stream_analytics_job();
                                                }
                                            } else if !full_reapply_in_flight {
                                                // Initial pass if filter_result was not yet computed
                                                workspace.reapply_filters(cx);
                                            }

                                            if super::should_auto_sample_facets(
                                                workspace.filter_dock.has_auto_sampled_facets,
                                                workspace.filter_dock.facet_tags.is_empty(),
                                                new_total_len,
                                            ) {
                                                workspace.filter_dock.has_auto_sampled_facets =
                                                    true;
                                                workspace.refresh_facet_tags_async(cx);
                                            }

                                            // Smart Auto-Scroll to bottom if enabled, else track unseen newly visible lines
                                            let newly_visible = if has_filter_result {
                                                (visible_count.saturating_add(dropped_visible))
                                                    .saturating_sub(prev_visible_len)
                                            } else {
                                                batch_len
                                            };
                                            if workspace.adb.auto_scroll {
                                                workspace.adb.clear_unseen_live_lines();
                                                workspace.scroll_primary_to_latest_bottom();
                                            } else {
                                                workspace
                                                    .adb
                                                    .record_unseen_live_lines(newly_visible);
                                            }
                                        }

                                        if is_disconnected {
                                            workspace.adb.is_streaming = false;
                                            workspace.adb.is_paused = false;
                                            workspace.adb.clear_paused_buffer();
                                            workspace.adb.clear_unseen_live_lines();
                                            workspace.status_text =
                                                "ADB stream disconnected".into();
                                        }

                                        cx.notify();
                                        (workspace.adb.is_streaming, trimmed_count, analytics_job)
                                    })
                                    .unwrap_or((false, 0, None));

                                if let Some(job) = analytics_job {
                                    compute_and_apply_stream_analytics(
                                        &this,
                                        &mut async_cx,
                                        &timer_executor,
                                        job,
                                    )
                                    .await;

                                    last_analytics_compute = std::time::Instant::now();
                                    pending_analytics_compute = false;
                                } else {
                                    pending_analytics_compute = !should_compute_analytics;
                                }

                                if tr > 0 {
                                    accumulated_trimmed += tr;
                                    if accumulated_trimmed >= 10_000
                                        || last_reapply.elapsed() >= Duration::from_secs(5)
                                    {
                                        pending_filter_reapply = true;
                                    }
                                }

                                if !should_continue || is_disconnected {
                                    break;
                                }
                            } else if is_disconnected {
                                // Subprocess closed pipe: cleanly exit streaming state and terminate async loop
                                let analytics_job = this
                                    .update(&mut async_cx, |workspace, cx| {
                                        if workspace.primary_source_gen != stream_gen
                                            || !workspace.adb.is_streaming
                                        {
                                            return None;
                                        }
                                        workspace.adb.is_streaming = false;
                                        workspace.adb.is_paused = false;
                                        workspace.adb.clear_paused_buffer();
                                        workspace.adb.clear_unseen_live_lines();
                                        workspace.status_text = "ADB stream disconnected".into();
                                        cx.notify();

                                        if pending_analytics_compute {
                                            workspace.prepare_stream_analytics_job()
                                        } else {
                                            None
                                        }
                                    })
                                    .unwrap_or(None);

                                if let Some(job) = analytics_job {
                                    compute_and_apply_stream_analytics(
                                        &this,
                                        &mut async_cx,
                                        &timer_executor,
                                        job,
                                    )
                                    .await;
                                }
                                break;
                            } else {
                                // Flush any pending throttled filter reapply when channel is empty
                                if pending_filter_reapply
                                    && last_reapply.elapsed() >= Duration::from_millis(60)
                                {
                                    let _ = this.update(&mut async_cx, |workspace, cx| {
                                        if workspace.primary_source_gen == stream_gen
                                            && workspace.adb.is_streaming
                                            && !workspace.adb.is_paused
                                            && !is_full_reapply_in_flight(
                                                workspace.adb.pending_full_reapply_gen,
                                                workspace.filter_cancel_gen.load(Ordering::SeqCst),
                                            )
                                        {
                                            workspace.reapply_filters(cx);
                                        }
                                    });
                                    last_reapply = std::time::Instant::now();
                                    pending_filter_reapply = false;
                                    accumulated_trimmed = 0;
                                    pending_analytics_compute = false;
                                } else if pending_analytics_compute {
                                    // Flush pending throttled heatmap/timeline compute asynchronously when channel is idle or paused
                                    let analytics_job = this
                                        .update(&mut async_cx, |workspace, _cx| {
                                            if workspace.primary_source_gen == stream_gen
                                                && workspace.adb.is_streaming
                                            {
                                                workspace.prepare_stream_analytics_job()
                                            } else {
                                                None
                                            }
                                        })
                                        .unwrap_or(None);

                                    if let Some(job) = analytics_job {
                                        compute_and_apply_stream_analytics(
                                            &this,
                                            &mut async_cx,
                                            &timer_executor,
                                            job,
                                        )
                                        .await;
                                    }

                                    last_analytics_compute = std::time::Instant::now();
                                    pending_analytics_compute = false;
                                }

                                // Yield execution cooperatively to GPUI async executor
                                timer_executor.timer(Duration::from_millis(16)).await;
                                let still_streaming = this
                                    .update(&mut async_cx, |workspace, _| {
                                        workspace.primary_source_gen == stream_gen
                                            && workspace.adb.is_streaming
                                    })
                                    .unwrap_or(false);
                                if !still_streaming {
                                    break;
                                }
                            }
                        }
                    }
                })
                .detach();
            }
            Err(e) => {
                self.status_text = format!("Failed to start ADB stream: {}", e).into();
            }
        }
        cx.notify();
    }

    /// Prepares a generation-stamped analytics computation snapshot if both a log source and filter result exist.
    pub(crate) fn prepare_stream_analytics_job(&mut self) -> Option<StreamAnalyticsJob> {
        let (Some(filter_res), Some(src_ref)) = (&self.filter_result, &self.log_source) else {
            return None;
        };
        if src_ref.is_truncated_on_disk() {
            return None;
        }
        let snapshot_key = (self.filter_result_revision, self.is_timeline_visible);
        if !should_schedule_stream_analytics(self.last_analytics_snapshot, snapshot_key) {
            return None;
        }

        let payload = if self.adb.is_streaming || matches!(&**src_ref, ActiveLogSource::Stream(_)) {
            let snapshot_total_trimmed = src_ref.total_trimmed();
            let rows = self.analytics_rows_mirror.get_or_insert_with(|| {
                PagedAnalyticsRows::rebuild_from_filter_result(filter_res, snapshot_total_trimmed)
            });
            SnapshotPayload::Paged {
                rows: rows.clone(),
                snapshot_total_trimmed,
            }
        } else {
            SnapshotPayload::SharedResult(Arc::clone(filter_res))
        };

        self.last_analytics_snapshot = Some(snapshot_key);
        let analytics_gen = self.analytics_cancel_gen.fetch_add(1, Ordering::SeqCst) + 1;
        Some(StreamAnalyticsJob {
            src: Arc::clone(src_ref),
            payload,
            include_timeline: self.is_timeline_visible,
            analytics_gen,
            source_gen: self.primary_source_gen,
        })
    }

    /// Spawns asynchronous heatmap/timeline computation guarded by `analytics_cancel_gen` and source identity.
    pub(crate) fn spawn_and_apply_stream_analytics(&mut self, cx: &mut Context<Self>) {
        let Some(job) = self.prepare_stream_analytics_job() else {
            return;
        };

        cx.spawn(move |this: WeakEntity<Self>, cx: &mut AsyncApp| {
            let bg_executor = cx.background_executor().clone();
            let mut async_cx = cx.clone();
            async move {
                compute_and_apply_stream_analytics(&this, &mut async_cx, &bg_executor, job).await;
            }
        })
        .detach();
    }

    /// Stops ADB streaming cleanly via RAII handle
    pub fn stop_adb_stream(&mut self, cx: &mut Context<Self>) {
        self.adb.stop_stream();
        self.spawn_and_apply_stream_analytics(cx);
        self.status_text = "ADB stream stopped".into();
        cx.notify();
    }

    /// Toggles ADB stream pause and flushes buffered chunks when resumed
    pub fn toggle_pause_stream(&mut self, cx: &mut Context<Self>) {
        if self.adb.is_streaming {
            self.adb.is_paused = !self.adb.is_paused;
            if !self.adb.is_paused {
                // Flush buffered chunks
                let prev_visible_len = self
                    .filter_result
                    .as_ref()
                    .map_or(0, |r| r.visible_indices.len());
                let buffered = std::mem::take(&mut self.adb.paused_buffer);
                self.adb.paused_line_count = 0;
                if !buffered.is_empty() {
                    let flushed_trim = if let Some(src) = &mut self.log_source {
                        let (_new_len, trimmed) = append_stream_chunks_cow(src, buffered);
                        let current_total_trimmed = src.total_trimmed();
                        Some((trimmed, current_total_trimmed))
                    } else {
                        None
                    };
                    if let Some((trimmed, current_total_trimmed)) = flushed_trim {
                        let dropped_visible = if trimmed > 0 {
                            self.search_ctrl.abort_ongoing_searches();
                            let dropped = self.filter_result.as_ref().map_or(0, |res| {
                                res.visible_indices.partition_point(|&idx| idx < trimmed)
                            });
                            if self.bookmarks.shift_on_trim(trimmed)
                                && self.input_focus == crate::types::InputFocusTarget::BookmarkNote
                            {
                                self.input_focus = crate::types::InputFocusTarget::None;
                            }
                            self.selection.shift_on_trim(dropped, trimmed);
                            if self.filter_result.is_none() || self.selection.selected_row.is_none()
                            {
                                self.reset_line_detail_scroll_if_line_changed();
                            }
                            self.adjust_primary_scroll_on_trim(dropped);
                            let compiled = self.ensure_cached_stream_filters();
                            let show_only = self.show_only_filtered;
                            if let (Some(filter_res), Some(src_ref)) =
                                (&mut self.filter_result, &self.log_source)
                            {
                                let res_mut = Arc::make_mut(filter_res);
                                trim_filter_result_head_only(
                                    res_mut, src_ref, &compiled, trimmed, show_only,
                                );
                                if self.selection.selected_row.is_some()
                                    && self.selection.anchor_source_idx.is_none()
                                {
                                    self.selection
                                        .reconcile_lead_source_idx(&res_mut.visible_indices);
                                }
                                self.filter_result_revision =
                                    self.filter_result_revision.wrapping_add(1);
                                self.reset_line_detail_scroll_if_line_changed();
                            }
                            if let Some(mirror) = self.analytics_rows_mirror.as_mut() {
                                mirror.trim_before(current_total_trimmed);
                            }
                            dropped
                        } else {
                            0
                        };
                        let baseline_visible = prev_visible_len.saturating_sub(dropped_visible);
                        if self.adb.auto_scroll {
                            self.adb.clear_unseen_live_lines();
                            self.reapply_filters(cx);
                        } else {
                            self.reapply_filters_with_resume_baseline(Some(baseline_visible), cx);
                        }
                    }
                } else if self.adb.auto_scroll {
                    self.adb.clear_unseen_live_lines();
                    self.scroll_primary_to_latest_bottom();
                }
                self.status_text = "ADB streaming RESUMED".into();
            } else {
                self.spawn_and_apply_stream_analytics(cx);
                self.status_text = "ADB streaming PAUSED (Press Ctrl+Space to resume)".into();
            }
            cx.notify();
        }
    }
}

#[cfg(test)]
mod tests {
    use super::{
        append_stream_chunks_cow, compute_resume_unseen_delta, is_full_reapply_in_flight,
        is_stream_analytics_result_current, should_schedule_stream_analytics,
        trim_filter_result_head_only, LogAnalysisWorkspace, PagedAnalyticsRows, SnapshotPayload,
        StreamAnalyticsJob, ANALYTICS_PAGE_SIZE,
    };
    use gpui::Context;
    use loganalysis_core::{
        ActiveLogSource, CompiledStreamFilters, FileLogBuffer, FilterResult, FilterRule, LogSource,
        ResolvedStyle, StreamLogBuffer,
    };
    use std::sync::atomic::{AtomicU64, Ordering};
    use std::sync::Arc;

    #[test]
    fn test_stream_analytics_consolidation_contracts() {
        // Compile-time verification of consolidated analytics dispatcher & call-site methods
        let _: fn(&mut LogAnalysisWorkspace) -> Option<StreamAnalyticsJob> =
            LogAnalysisWorkspace::prepare_stream_analytics_job;
        let _: fn(&mut LogAnalysisWorkspace, &mut Context<LogAnalysisWorkspace>) =
            LogAnalysisWorkspace::spawn_and_apply_stream_analytics;
        let _: fn(&mut LogAnalysisWorkspace, &mut Context<LogAnalysisWorkspace>) =
            LogAnalysisWorkspace::update_analytics_data_async;
        let _: fn(&mut LogAnalysisWorkspace, &mut Context<LogAnalysisWorkspace>) =
            LogAnalysisWorkspace::stop_adb_stream;
        let _: fn(&mut LogAnalysisWorkspace, &mut Context<LogAnalysisWorkspace>) =
            LogAnalysisWorkspace::toggle_pause_stream;

        // Verify generation & source-generation staleness checks on StreamAnalyticsJob
        // (CoW Arc clones must remain accepted when source_gen is unchanged)
        let gen_counter = Arc::new(AtomicU64::new(0));
        let src_a = Arc::new(ActiveLogSource::Stream(StreamLogBuffer::default()));

        let gen1 = gen_counter.fetch_add(1, Ordering::SeqCst) + 1;
        let res = Arc::new(FilterResult {
            visible_indices: vec![0, 2],
            visible_styles: vec![ResolvedStyle::default(); 2],
            ..Default::default()
        });
        let job = StreamAnalyticsJob {
            src: Arc::clone(&src_a),
            payload: SnapshotPayload::SharedResult(Arc::clone(&res)),
            include_timeline: true,
            analytics_gen: gen1,
            source_gen: 7,
        };
        assert!(job.include_timeline);
        match &job.payload {
            SnapshotPayload::SharedResult(r) => {
                assert_eq!(r.visible_indices, vec![0, 2]);
                assert_eq!(r.visible_styles.len(), 2);
            }
            SnapshotPayload::Paged { .. } => panic!("expected SharedResult"),
        }
        assert_eq!(job.source_gen, 7);

        // Matching analytics_gen & source_gen with active log source permits apply
        assert!(is_stream_analytics_result_current(
            gen_counter.load(Ordering::SeqCst),
            job.analytics_gen,
            7,
            job.source_gen,
            true,
        ));

        // Bumped analytics_gen, bumped source_gen, or missing log_source rejects
        let gen2 = gen_counter.fetch_add(1, Ordering::SeqCst) + 1;
        assert!(!is_stream_analytics_result_current(
            gen2,
            job.analytics_gen,
            7,
            job.source_gen,
            true,
        ));
        assert!(!is_stream_analytics_result_current(
            job.analytics_gen,
            job.analytics_gen,
            8,
            job.source_gen,
            true,
        ));
        assert!(!is_stream_analytics_result_current(
            job.analytics_gen,
            job.analytics_gen,
            7,
            job.source_gen,
            false,
        ));
    }

    #[test]
    fn test_is_stream_analytics_result_current_rejects_stale_states() {
        assert!(is_stream_analytics_result_current(5, 5, 11, 11, true));
        assert!(!is_stream_analytics_result_current(6, 5, 11, 11, true));
        assert!(!is_stream_analytics_result_current(5, 5, 12, 11, true));
        assert!(!is_stream_analytics_result_current(5, 5, 11, 11, false));
    }

    #[test]
    fn test_paged_analytics_rows_append_trim_and_cow_sharing() {
        let mut stream = StreamLogBuffer::new(7000, 600);
        let initial_lines: Vec<String> = (0..7000)
            .map(|i| {
                if i % 2 == 0 {
                    format!("01-01 00:00:00.000 1 1 E Tag: line_{i}")
                } else {
                    format!("01-01 00:00:00.000 1 1 I Tag: line_{i}")
                }
            })
            .collect();
        stream.append_chunk(initial_lines);

        let rules = vec![FilterRule {
            text: "E Tag:".to_string(),
            case_sensitive: true,
            active: true,
            ..Default::default()
        }];
        let compiled = CompiledStreamFilters::new(&rules);
        let mut filter_res = loganalysis_core::execute_filtering(&stream, &rules, true, None, 1)
            .expect("initial filter");
        let mut mirror = PagedAnalyticsRows::rebuild_from_filter_result(&filter_res, 0);
        assert_eq!(mirror.len(), filter_res.visible_indices.len());
        assert_eq!(mirror.pages.len(), 4); // 3500 entries -> 1024 + 1024 + 1024 + 428

        // CoW sharing: cloning mirror shares all page Arcs.
        let snapshot_before_append = mirror.clone();
        assert!(Arc::ptr_eq(
            &snapshot_before_append.pages[0],
            &mirror.pages[0]
        ));
        assert!(Arc::ptr_eq(
            &snapshot_before_append.pages[2],
            &mirror.pages[2]
        ));

        let extra_lines: Vec<String> = (7000..10000)
            .map(|i| {
                if i % 2 == 0 {
                    format!("01-01 00:00:01.000 1 1 E Tag: line_{i}")
                } else {
                    format!("01-01 00:00:01.000 1 1 I Tag: line_{i}")
                }
            })
            .collect();
        let prev_len = stream.line_count();
        stream.append_chunk(extra_lines);
        let trimmed = stream.trim_if_needed().unwrap_or(0);
        assert_eq!(trimmed, 3000);
        let new_total_trimmed = stream.total_trimmed();
        let catchup_start = prev_len.saturating_sub(trimmed);
        let src = ActiveLogSource::Stream(stream);
        compiled.append_streaming_batch(
            &mut filter_res,
            &src,
            catchup_start..src.line_count(),
            trimmed,
            true,
        );

        mirror.trim_before(new_total_trimmed);
        let prev_mirror_len = mirror.len();
        mirror.append_batch(&filter_res, prev_mirror_len, new_total_trimmed);

        // Page 0 (1024 entries) was dropped and page 1 (1024 entries) was partially trimmed,
        // so original page 2 (now at index 1) must remain CoW-shared with the pre-trim snapshot.
        assert!(Arc::ptr_eq(
            &snapshot_before_append.pages[2],
            &mirror.pages[1]
        ));

        // Snapshot parity matches FilterResult::visible_indices & visible_styles exactly.
        let (mat_indices, mat_styles) = mirror.materialize_local(new_total_trimmed);
        assert_eq!(mat_indices, filter_res.visible_indices);
        assert_eq!(mat_styles, filter_res.visible_styles);
        assert_eq!(mirror.len(), filter_res.visible_indices.len());
        assert_eq!(std::hint::black_box(ANALYTICS_PAGE_SIZE), 1024);

        // Verify filter_result_revision + last_analytics_snapshot skip predicate
        assert!(should_schedule_stream_analytics(None, (1, false)));
        assert!(!should_schedule_stream_analytics(
            Some((1, false)),
            (1, false)
        ));
        assert!(should_schedule_stream_analytics(
            Some((1, false)),
            (1, true)
        ));
        assert!(should_schedule_stream_analytics(
            Some((1, false)),
            (2, false)
        ));
    }

    #[test]
    fn test_compute_resume_unseen_delta_and_pending_gen_lifecycle() {
        use crate::controllers::AdbController;

        // Filtered case: 1000 raw lines flushed, only 12 new visible rows above baseline 50 -> 12
        assert_eq!(compute_resume_unseen_delta(62, 50), 12);
        // Trimmed case where pre_reconcile_visible_len < baseline saturates safely to 0
        assert_eq!(compute_resume_unseen_delta(40, 50), 0);
        assert_eq!(compute_resume_unseen_delta(50, 50), 0);

        let mut adb = AdbController::new();
        adb.is_streaming = true;
        adb.pending_resume_unseen_gen = Some(7);
        adb.record_unseen_live_lines(5);

        adb.clear_unseen_live_lines();
        assert_eq!(adb.unseen_live_lines, 0);
        assert_eq!(adb.pending_resume_unseen_gen, None);

        adb.pending_resume_unseen_gen = Some(9);
        adb.record_unseen_live_lines(11);
        adb.stop_stream();
        assert_eq!(adb.unseen_live_lines, 0);
        assert_eq!(adb.pending_resume_unseen_gen, None);
    }

    #[test]
    fn test_is_full_reapply_in_flight_lifecycle() {
        assert!(!is_full_reapply_in_flight(None, 0));
        assert!(!is_full_reapply_in_flight(None, 7));
        assert!(is_full_reapply_in_flight(Some(7), 7));
        assert!(!is_full_reapply_in_flight(Some(7), 8));
        assert!(!is_full_reapply_in_flight(Some(8), 7));
    }

    #[test]
    fn test_trim_filter_result_head_only_shifts_indices_and_counts() {
        let mut stream = StreamLogBuffer::new(10, 4);
        let initial_lines: Vec<String> = (0..10)
            .map(|i| match i % 3 {
                0 => format!("01-01 00:00:00.000 1 1 E Tag: line_{i}"),
                1 => format!("01-01 00:00:00.000 1 1 W EXCLUDE: line_{i}"),
                _ => format!("01-01 00:00:00.000 1 1 I Tag: line_{i}"),
            })
            .collect();
        stream.append_chunk(initial_lines);

        let include_rule = FilterRule {
            text: "E Tag:".to_string(),
            case_sensitive: true,
            active: true,
            ..Default::default()
        };
        let exclude_rule = FilterRule {
            text: "EXCLUDE:".to_string(),
            case_sensitive: true,
            exclude: true,
            active: true,
            ..Default::default()
        };
        let rules = vec![include_rule.clone(), exclude_rule.clone()];
        let compiled = CompiledStreamFilters::new(&rules);

        let mut res =
            loganalysis_core::execute_filtering(&stream, &rules, true, None, 1).expect("filter");
        assert_eq!(res.visible_indices, vec![0, 3, 6, 9]);
        assert_eq!(res.count_for_rule(&include_rule.id), 4);
        assert_eq!(res.count_for_rule(&exclude_rule.id), 3);

        // trimmed == 0 must be a complete no-op
        let before_noop = res.clone();
        let src_before = ActiveLogSource::Stream(stream.clone());
        trim_filter_result_head_only(&mut res, &src_before, &compiled, 0, true);
        assert_eq!(res.visible_indices, before_noop.visible_indices);
        assert_eq!(res.filter_counts, before_noop.filter_counts);
        assert_eq!(res.total_matched_lines, before_noop.total_matched_lines);

        // Append 4 more lines so 4 head lines (indices 0..4) are trimmed from ring buffer
        let extra_lines: Vec<String> = (10..14)
            .map(|i| format!("01-01 00:00:01.000 1 1 E Tag: line_{i}"))
            .collect();
        stream.append_chunk(extra_lines);
        let trimmed = stream.trim_if_needed().expect("ring buffer trim");
        assert_eq!(trimmed, 4);

        let src_after = ActiveLogSource::Stream(stream.clone());
        trim_filter_result_head_only(&mut res, &src_after, &compiled, trimmed, true);

        // Only surviving pre-new-batch matches (original 6 -> 2, 9 -> 5) remain; new 6..10 not evaluated
        assert_eq!(res.visible_indices, vec![2, 5]);
        assert!(res.visible_indices.windows(2).all(|w| w[0] < w[1]));
        assert!(res
            .visible_indices
            .iter()
            .all(|&idx| idx < src_after.line_count()));
        // Surviving pre-new-batch lines had original indices 4..10 (4=W EXCLUDE, 5=I, 6=E, 7=W EXCLUDE, 8=I, 9=E)
        assert_eq!(res.total_matched_lines, 2);
        assert_eq!(res.count_for_rule(&include_rule.id), 2);
        assert_eq!(res.count_for_rule(&exclude_rule.id), 2);
    }

    #[test]
    fn test_pause_resume_flush_trim_intervening_live_batch_and_reconcile_parity() {
        let mut stream = StreamLogBuffer::new(100, 10);
        let initial_lines: Vec<String> = (0..90)
            .map(|i| {
                if i % 3 == 0 {
                    format!("01-01 00:00:00.000 1 1 E Tag: init_{i}")
                } else {
                    format!("01-01 00:00:00.000 1 1 I Tag: init_{i}")
                }
            })
            .collect();
        stream.append_chunk(initial_lines);

        let rules = vec![FilterRule {
            text: "E Tag:".to_string(),
            case_sensitive: true,
            active: true,
            ..Default::default()
        }];
        let compiled = CompiledStreamFilters::new(&rules);

        let mut filter_res = loganalysis_core::execute_filtering(&stream, &rules, true, None, 1)
            .expect("initial filter");
        let mut mirror = PagedAnalyticsRows::rebuild_from_filter_result(&filter_res, 0);

        // Pause -> buffer 30 lines, then resume flush into ring buffer -> trims 20 head lines
        let paused_flush: Vec<String> = (90..120)
            .map(|i| {
                if i % 3 == 0 {
                    format!("01-01 00:00:01.000 1 1 E Tag: paused_{i}")
                } else {
                    format!("01-01 00:00:01.000 1 1 I Tag: paused_{i}")
                }
            })
            .collect();
        stream.append_chunk(paused_flush);
        let resume_trimmed = stream.trim_if_needed().expect("resume trim");
        assert_eq!(resume_trimmed, 20);
        assert_eq!(stream.total_trimmed(), 20);
        assert_eq!(stream.line_count(), 100);

        // Synchronous head-trim on UI thread while async reapply_filters starts
        let src_at_resume = ActiveLogSource::Stream(stream.clone());
        trim_filter_result_head_only(
            &mut filter_res,
            &src_at_resume,
            &compiled,
            resume_trimmed,
            true,
        );
        mirror.trim_before(stream.total_trimmed());

        assert!(filter_res.visible_indices.windows(2).all(|w| w[0] < w[1]));
        assert!(filter_res
            .visible_indices
            .iter()
            .all(|&idx| idx < src_at_resume.line_count()));
        assert_eq!(
            mirror.materialize_local(stream.total_trimmed()),
            (
                filter_res.visible_indices.clone(),
                filter_res.visible_styles.clone()
            )
        );

        // Background full reapply captures snapshot (len=100, trimmed=20)
        let snapshot_len = stream.line_count();
        let snapshot_trimmed = stream.total_trimmed();
        let cancel_gen = 7u64;
        let mut pending_full_reapply_gen = Some(cancel_gen);
        assert!(is_full_reapply_in_flight(
            pending_full_reapply_gen,
            cancel_gen
        ));

        // While background reapply is in flight, an intervening live batch arrives & trims 15 lines
        let live_batch: Vec<String> = (120..135)
            .map(|i| {
                if i % 3 == 0 {
                    format!("01-01 00:00:02.000 1 1 E Tag: live_{i}")
                } else {
                    format!("01-01 00:00:02.000 1 1 I Tag: live_{i}")
                }
            })
            .collect();
        stream.append_chunk(live_batch);
        let live_trimmed = stream.trim_if_needed().expect("live batch trim");
        assert_eq!(live_trimmed, 15);
        assert_eq!(stream.total_trimmed(), 35);

        let live_src = ActiveLogSource::Stream(stream);
        // Live handler sees full_reapply_in_flight == true: only head-trims, never appends new_lines_range
        if is_full_reapply_in_flight(pending_full_reapply_gen, cancel_gen) {
            trim_filter_result_head_only(&mut filter_res, &live_src, &compiled, live_trimmed, true);
            mirror.trim_before(live_src.total_trimmed());
        }
        assert!(filter_res.visible_indices.windows(2).all(|w| w[0] < w[1]));
        assert!(filter_res
            .visible_indices
            .iter()
            .all(|&idx| idx < live_src.line_count()));
        assert_eq!(
            mirror.materialize_local(live_src.total_trimmed()),
            (
                filter_res.visible_indices.clone(),
                filter_res.visible_styles.clone()
            )
        );

        // Background reapply finishes on snapshot and reconciles against live_src
        let mut snapshot_res =
            loganalysis_core::execute_filtering(&src_at_resume, &rules, true, None, 1)
                .expect("snapshot filter");
        let mut snapshot_mirror =
            PagedAnalyticsRows::rebuild_from_filter_result(&snapshot_res, snapshot_trimmed);

        pending_full_reapply_gen = None;
        assert!(!is_full_reapply_in_flight(
            pending_full_reapply_gen,
            cancel_gen
        ));

        let caught_up = super::super::reconcile_snapshot_filter_result(
            &mut snapshot_res,
            &live_src,
            snapshot_len,
            snapshot_trimmed,
            &compiled,
            true,
        );
        assert!(caught_up);

        let current_total_trimmed = live_src.total_trimmed();
        snapshot_mirror.trim_before(current_total_trimmed);
        let surviving_len = snapshot_mirror.len();
        snapshot_mirror.append_batch(&snapshot_res, surviving_len, current_total_trimmed);

        // Exact, duplicate-free, sorted parity between filter_result, mirror, and full ground truth
        assert!(snapshot_res.visible_indices.windows(2).all(|w| w[0] < w[1]));
        assert!(snapshot_res
            .visible_indices
            .iter()
            .all(|&idx| idx < live_src.line_count()));
        assert_eq!(snapshot_mirror.len(), snapshot_res.visible_indices.len());
        assert_eq!(
            snapshot_mirror.materialize_local(current_total_trimmed),
            (
                snapshot_res.visible_indices.clone(),
                snapshot_res.visible_styles.clone()
            )
        );

        let expected =
            loganalysis_core::execute_filtering(&live_src, &rules, true, None, 1).expect("truth");
        assert_eq!(snapshot_res.visible_indices, expected.visible_indices);
        assert_eq!(snapshot_res.visible_styles, expected.visible_styles);
        assert_eq!(snapshot_res.filter_counts, expected.filter_counts);
        assert_eq!(snapshot_res.rule_counts, expected.rule_counts);
        assert_eq!(
            snapshot_res.total_matched_lines,
            expected.total_matched_lines
        );
    }

    #[test]
    fn test_paged_analytics_rows_new_initial_burst_parity() {
        let rules = vec![FilterRule {
            text: "E Tag:".to_string(),
            case_sensitive: true,
            active: true,
            ..Default::default()
        }];
        let compiled = CompiledStreamFilters::new(&rules);
        let mut filter_res = FilterResult::empty_for_rules(compiled.rules());
        let mut mirror = PagedAnalyticsRows::new();
        assert_eq!(mirror.len(), 0);

        let mut stream = StreamLogBuffer::new(100, 10);
        stream.append_chunk(vec![
            "01-01 00:00:00.000 1 1 I Tag: boot".to_string(),
            "01-01 00:00:00.100 1 1 E Tag: burst_err_1".to_string(),
            "01-01 00:00:00.200 1 1 E Tag: burst_err_2".to_string(),
        ]);
        let src = ActiveLogSource::Stream(stream);
        compiled.append_streaming_batch(&mut filter_res, &src, 0..src.line_count(), 0, true);
        mirror.append_batch(&filter_res, 0, src.total_trimmed());

        assert_eq!(filter_res.visible_indices, vec![1, 2]);
        assert_eq!(mirror.len(), 2);
        assert_eq!(
            mirror.materialize_local(0),
            (filter_res.visible_indices, filter_res.visible_styles)
        );
    }

    #[test]
    fn test_toggle_eps_timeline_and_stream_analytics_snapshot_guards() {
        // Compile-time signature verification that toggle_eps_timeline delegates to update_analytics_data_async
        let _: fn(&mut LogAnalysisWorkspace, &mut Context<LogAnalysisWorkspace>) =
            LogAnalysisWorkspace::toggle_eps_timeline;
        let _: fn(&mut LogAnalysisWorkspace, &mut Context<LogAnalysisWorkspace>) =
            LogAnalysisWorkspace::toggle_timeline;
        let _: fn(&mut LogAnalysisWorkspace, &mut Context<LogAnalysisWorkspace>) =
            LogAnalysisWorkspace::update_analytics_data_async;

        // Initial analytics pass schedules regardless of timeline visibility
        assert!(should_schedule_stream_analytics(None, (0, false)));
        assert!(should_schedule_stream_analytics(None, (0, true)));

        // Toggling timeline ON after a heatmap-only pass at the same filter_result_revision MUST schedule
        let rev = 42;
        assert!(should_schedule_stream_analytics(
            Some((rev, false)),
            (rev, true)
        ));

        // Re-running with identical (filter_result_revision, is_timeline_visible) is deduplicated
        assert!(!should_schedule_stream_analytics(
            Some((rev, true)),
            (rev, true)
        ));
        assert!(!should_schedule_stream_analytics(
            Some((rev, false)),
            (rev, false)
        ));

        // Advancing filter_result_revision during streaming always schedules a fresh pass
        assert!(should_schedule_stream_analytics(
            Some((rev, true)),
            (rev + 1, true)
        ));
        assert!(should_schedule_stream_analytics(
            Some((rev, false)),
            (rev + 1, false)
        ));

        // Generation/source guards reject stale timeline-toggle results superseded by streaming updates
        assert!(is_stream_analytics_result_current(10, 10, 3, 3, true));
        assert!(!is_stream_analytics_result_current(11, 10, 3, 3, true));
        assert!(!is_stream_analytics_result_current(10, 10, 4, 3, true));
        assert!(!is_stream_analytics_result_current(10, 10, 3, 3, false));
    }

    #[test]
    fn test_append_stream_chunks_cow_unique_shared_and_non_stream() {
        // 1. Unique Arc mutates in-place without cloning
        let mut unique = Arc::new(ActiveLogSource::Stream(StreamLogBuffer::new(4, 2)));
        assert_eq!(Arc::strong_count(&unique), 1);
        let ptr_before = Arc::as_ptr(&unique);
        let (new_len, trimmed) = append_stream_chunks_cow(
            &mut unique,
            [
                vec!["line 0".to_string(), "line 1".to_string()],
                vec!["line 2".to_string()],
            ],
        );
        assert_eq!((new_len, trimmed), (3, 0));
        assert_eq!(Arc::as_ptr(&unique), ptr_before);
        assert_eq!(unique.get_line(2).as_deref(), Some("line 2"));

        // 2. Shared Arc performs CoW clone + trim without mutating snapshot
        let snapshot = Arc::clone(&unique);
        assert!(Arc::strong_count(&unique) > 1);
        let (cow_len, cow_trimmed) = append_stream_chunks_cow(
            &mut unique,
            [vec![
                "line 3".to_string(),
                "line 4".to_string(),
                "line 5".to_string(),
            ]],
        );
        assert_eq!(cow_trimmed, 2);
        assert_eq!(cow_len, 4);
        assert!(!Arc::ptr_eq(&snapshot, &unique));
        assert_eq!(snapshot.line_count(), 3);
        assert_eq!(snapshot.total_trimmed(), 0);
        assert_eq!(snapshot.get_line(0).as_deref(), Some("line 0"));
        assert_eq!(snapshot.get_line(1).as_deref(), Some("line 1"));
        assert_eq!(snapshot.get_line(2).as_deref(), Some("line 2"));
        assert_eq!(unique.line_count(), 4);
        assert_eq!(unique.total_trimmed(), 2);
        assert_eq!(unique.get_line(0).as_deref(), Some("line 2"));
        assert_eq!(unique.get_line(3).as_deref(), Some("line 5"));

        // 3. Non-stream source (File) returns (0, 0) without mutation
        let mut tmp = tempfile::NamedTempFile::new().expect("create temp file");
        std::io::Write::write_all(&mut tmp, b"file line 0\n").unwrap();
        std::io::Write::flush(&mut tmp).unwrap();
        let mut file_src = Arc::new(ActiveLogSource::File(
            FileLogBuffer::open_heap(tmp.path()).expect("open_heap"),
        ));
        let file_ptr = Arc::as_ptr(&file_src);
        let res = append_stream_chunks_cow(&mut file_src, [vec!["ignored".to_string()]]);
        assert_eq!(res, (0, 0));
        assert_eq!(Arc::as_ptr(&file_src), file_ptr);
        assert_eq!(file_src.line_count(), 1);
    }
}
