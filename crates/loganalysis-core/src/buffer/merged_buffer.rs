use std::borrow::Cow;
use std::path::PathBuf;
use std::sync::Arc;

use super::file_buffer::FileLogBuffer;
use super::timestamp::{extract_timestamp_with_kind, TimestampKind};
use super::LogSource;

pub use super::timestamp::{
    EARLY_YEAR_THRESHOLD_MICROS, ONE_YEAR_MICROS, YEAR_ROLLOVER_THRESHOLD_MICROS,
};

/// Reference to a single log line within a multi-file merged index.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct MergedLineRef {
    pub source_id: u8,
    pub source_line_idx: usize,
    pub timestamp_micros: Option<i64>,
}

/// A unified chronological multi-file log source.
/// Merges lines from 2 or more files sorted by microsecond timestamp.
pub struct MergedLogBuffer {
    sources: Vec<Arc<FileLogBuffer>>,
    source_names: Vec<String>,
    merged_index: Vec<MergedLineRef>,
    max_line_len: usize,
}

impl MergedLogBuffer {
    /// Opens multiple log files and merges their lines into a single chronological stream.
    pub fn open_multiple(paths: &[PathBuf]) -> std::io::Result<Self> {
        if paths.is_empty() {
            return Err(std::io::Error::new(
                std::io::ErrorKind::InvalidInput,
                "No paths provided for merge",
            ));
        }
        if paths.len() > 255 {
            return Err(std::io::Error::new(
                std::io::ErrorKind::InvalidInput,
                "Maximum number of merged files is 255",
            ));
        }

        let mut sources = Vec::with_capacity(paths.len());
        let mut source_names = Vec::with_capacity(paths.len());

        for path in paths {
            let buf = FileLogBuffer::open(path)?;
            let name = path
                .file_name()
                .unwrap_or_default()
                .to_string_lossy()
                .to_string();
            sources.push(Arc::new(buf));
            source_names.push(name);
        }

        Self::from_sources(sources, source_names)
    }

    /// Constructs a merged buffer from already opened FileLogBuffers.
    pub fn from_sources(
        sources: Vec<Arc<FileLogBuffer>>,
        source_names: Vec<String>,
    ) -> std::io::Result<Self> {
        if sources.len() != source_names.len() {
            return Err(std::io::Error::new(
                std::io::ErrorKind::InvalidInput,
                format!(
                    "Merged source count ({}) does not match source_names count ({})",
                    sources.len(),
                    source_names.len()
                ),
            ));
        }
        if sources.len() > 255 {
            return Err(std::io::Error::new(
                std::io::ErrorKind::InvalidInput,
                "Maximum number of merged files is 255",
            ));
        }
        let mut total_lines = 0usize;
        for s in &sources {
            total_lines += s.line_count();
        }

        struct SourceTimeInfo {
            first_month_day_ts: Option<i64>,
            last_month_day_ts: Option<i64>,
            first_any_ts: Option<(usize, i64, TimestampKind)>,
        }

        // Pass 1: Scan temporal boundaries for each source using MonthDayTime-only rollover detection
        let mut source_infos = Vec::with_capacity(sources.len());
        for src in &sources {
            let line_count = src.line_count();
            let mut first_any_ts = None;
            let mut first_month_day_ts = None;
            for l_idx in 0..line_count {
                if let Some(raw) = src.get_raw_line(l_idx) {
                    if let Some(p) = extract_timestamp_with_kind(raw) {
                        if first_any_ts.is_none() {
                            first_any_ts = Some((l_idx, p.timestamp.total_micros, p.kind));
                        }
                        if p.kind == TimestampKind::MonthDayTime {
                            first_month_day_ts = Some(p.timestamp.total_micros);
                            break;
                        }
                    }
                }
            }

            let mut last_month_day_ts = None;
            if first_month_day_ts.is_some() {
                for l_idx in (0..line_count).rev() {
                    if let Some(raw) = src.get_raw_line(l_idx) {
                        if let Some(p) = extract_timestamp_with_kind(raw) {
                            if p.kind == TimestampKind::MonthDayTime {
                                last_month_day_ts = Some(p.timestamp.total_micros);
                                break;
                            }
                        }
                    }
                }
            }

            source_infos.push(SourceTimeInfo {
                first_month_day_ts,
                last_month_day_ts,
                first_any_ts,
            });
        }

        let has_late_year = source_infos.iter().any(|info| {
            info.first_month_day_ts
                .is_some_and(|ts| ts >= YEAR_ROLLOVER_THRESHOLD_MICROS)
                || (info
                    .first_month_day_ts
                    .is_some_and(|f| f > EARLY_YEAR_THRESHOLD_MICROS)
                    && info
                        .last_month_day_ts
                        .is_some_and(|l| l >= YEAR_ROLLOVER_THRESHOLD_MICROS))
        });

        let has_early_year = source_infos.iter().any(|info| {
            (info
                .first_month_day_ts
                .is_some_and(|f| f <= EARLY_YEAR_THRESHOLD_MICROS)
                && info
                    .last_month_day_ts
                    .is_some_and(|l| l < YEAR_ROLLOVER_THRESHOLD_MICROS))
                || (info
                    .first_month_day_ts
                    .is_some_and(|f| f >= YEAR_ROLLOVER_THRESHOLD_MICROS)
                    && info
                        .last_month_day_ts
                        .is_some_and(|l| l <= EARLY_YEAR_THRESHOLD_MICROS))
        });

        let ensemble_rollover = has_late_year && has_early_year;

        let mut base_offsets = vec![0i64; sources.len()];
        if ensemble_rollover {
            for (s_id, info) in source_infos.iter().enumerate() {
                if let (Some(first), Some(last)) = (info.first_month_day_ts, info.last_month_day_ts)
                {
                    if first <= EARLY_YEAR_THRESHOLD_MICROS && last < YEAR_ROLLOVER_THRESHOLD_MICROS
                    {
                        base_offsets[s_id] = ONE_YEAR_MICROS;
                    }
                }
            }
        }

        // Pass 2: Populate entries with adjusted timestamps and sort keys
        let mut entries: Vec<(MergedLineRef, Option<i64>)> = Vec::with_capacity(total_lines);
        let mut max_line_len = 0usize;

        for (s_id, src) in sources.iter().enumerate() {
            max_line_len = max_line_len.max(src.max_line_len());
            let line_count = src.line_count();
            let mut file_year_offset = base_offsets[s_id];
            let mut prev_month_day_raw_ts: Option<i64> = None;
            let mut last_ts: Option<i64> = None;

            let first_adjusted_ts = source_infos[s_id].first_any_ts.map(|(_, raw_ts, kind)| {
                if kind == TimestampKind::MonthDayTime {
                    raw_ts.saturating_add(base_offsets[s_id])
                } else {
                    raw_ts
                }
            });

            for l_idx in 0..line_count {
                let parsed = src
                    .get_raw_line(l_idx)
                    .and_then(extract_timestamp_with_kind);

                let (timestamp_micros, sort_ts) = if let Some(p) = parsed {
                    let adjusted = if p.kind == TimestampKind::MonthDayTime {
                        let raw_micros = p.timestamp.total_micros;
                        if let Some(prev) = prev_month_day_raw_ts {
                            // Intra-file year rollover: e.g. 12-31 23:59:59 -> 01-01 00:00:00
                            if raw_micros < prev.saturating_sub(YEAR_ROLLOVER_THRESHOLD_MICROS) {
                                file_year_offset = file_year_offset.saturating_add(ONE_YEAR_MICROS);
                            }
                        }
                        prev_month_day_raw_ts = Some(raw_micros);
                        raw_micros.saturating_add(file_year_offset)
                    } else {
                        p.timestamp.total_micros
                    };
                    last_ts = Some(adjusted);
                    (Some(adjusted), Some(adjusted))
                } else if last_ts.is_some() {
                    // Inherit last known timestamp from this file so multiline exceptions stay grouped
                    (last_ts, last_ts)
                } else {
                    // Leading header before first timestamp (keeps timestamp_micros = None,
                    // while sorting directly in front of this file's first event)
                    (None, first_adjusted_ts)
                };

                entries.push((
                    MergedLineRef {
                        source_id: s_id as u8,
                        source_line_idx: l_idx,
                        timestamp_micros,
                    },
                    sort_ts,
                ));
            }
        }

        // Chronological stable sort with strict total order:
        // None (100%-unstamped sources) sort first, followed by chronological events with
        // leading headers placed directly before their source's first timestamped event.
        entries.sort_by_key(|(r, sort_ts)| (*sort_ts, r.source_id, r.source_line_idx));
        let merged_index = entries.into_iter().map(|(r, _)| r).collect();

        Ok(Self {
            sources,
            source_names,
            merged_index,
            max_line_len,
        })
    }

    /// Returns the maximum line length across all merged files.
    #[inline]
    pub fn max_line_len(&self) -> usize {
        self.max_line_len
    }

    /// Returns the source ID (0-indexed file index) for a given merged row index.
    #[inline]
    pub fn get_line_source_id(&self, idx: usize) -> Option<u8> {
        self.merged_index.get(idx).map(|r| r.source_id)
    }

    /// Returns the name of the source file for a given merged row index.
    #[inline]
    pub fn get_line_source_name(&self, idx: usize) -> Option<&str> {
        let sid = self.get_line_source_id(idx)?;
        self.source_name(sid)
    }

    /// Returns the (source_id, source_name) pair for a given merged row index.
    #[inline]
    pub fn get_line_source_info(&self, idx: usize) -> Option<(u8, &str)> {
        let sid = self.get_line_source_id(idx)?;
        let name = self.source_name(sid)?;
        Some((sid, name))
    }

    /// Returns the adjusted timestamp in microseconds for a given merged row index.
    #[inline]
    pub fn get_line_timestamp_micros(&self, idx: usize) -> Option<i64> {
        self.merged_index.get(idx).and_then(|r| r.timestamp_micros)
    }

    /// Returns the name of the source file for a given source ID.
    #[inline]
    pub fn source_name(&self, source_id: u8) -> Option<&str> {
        self.source_names
            .get(source_id as usize)
            .map(|s| s.as_str())
    }

    /// Returns all source file names.
    #[inline]
    pub fn source_names(&self) -> &[String] {
        &self.source_names
    }

    /// Returns the number of distinct files merged.
    #[inline]
    pub fn source_count(&self) -> usize {
        self.sources.len()
    }

    /// Returns `true` if any underlying mmap-backed source file has shrunk on disk below
    /// its mapped length. Must not be called inside per-line render loops.
    pub fn is_truncated_on_disk(&self) -> bool {
        self.sources.iter().any(|s| s.is_truncated_on_disk())
    }
}

impl LogSource for MergedLogBuffer {
    #[inline]
    fn line_count(&self) -> usize {
        self.merged_index.len()
    }

    #[inline]
    fn get_raw_line(&self, idx: usize) -> Option<&[u8]> {
        let r = self.merged_index.get(idx)?;
        let src = self.sources.get(r.source_id as usize)?;
        src.get_raw_line(r.source_line_idx)
    }

    #[inline]
    fn get_line(&self, idx: usize) -> Option<Cow<'_, str>> {
        let r = self.merged_index.get(idx)?;
        let src = self.sources.get(r.source_id as usize)?;
        src.get_line(r.source_line_idx)
    }

    #[inline]
    fn get_line_arc(&self, idx: usize) -> Option<Arc<str>> {
        let r = self.merged_index.get(idx)?;
        let src = self.sources.get(r.source_id as usize)?;
        src.get_line_arc(r.source_line_idx)
    }

    #[inline]
    fn get_timestamp_micros(&self, idx: usize) -> Option<i64> {
        self.merged_index.get(idx).and_then(|r| r.timestamp_micros)
    }

    #[inline]
    fn max_line_len(&self) -> usize {
        self.max_line_len
    }

    #[inline]
    fn storage_backend_label(&self) -> &'static str {
        "Merged"
    }

    fn is_truncated_on_disk(&self) -> bool {
        MergedLogBuffer::is_truncated_on_disk(self)
    }

    #[inline]
    fn get_line_source_info(&self, idx: usize) -> Option<(u8, &str)> {
        MergedLogBuffer::get_line_source_info(self, idx)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn write_named_temp(bytes: &[u8]) -> tempfile::NamedTempFile {
        let mut f = tempfile::NamedTempFile::new().unwrap();
        std::io::Write::write_all(&mut f, bytes).unwrap();
        std::io::Write::flush(&mut f).unwrap();
        f
    }

    #[test]
    fn test_merge_two_files_interleaved_chronologically() {
        let file_a_data = b"01-01 10:00:00.100 Line A1\n\
                            01-01 10:00:02.000 Line A2\n\
                            01-01 10:00:05.000 Line A3\n";

        let file_b_data = b"01-01 10:00:00.050 Line B1\n\
                            01-01 10:00:01.500 Line B2\n\
                            01-01 10:00:03.000 Line B3\n";

        let a_file = write_named_temp(file_a_data);
        let b_file = write_named_temp(file_b_data);

        let merged = MergedLogBuffer::open_multiple(&[
            a_file.path().to_path_buf(),
            b_file.path().to_path_buf(),
        ])
        .unwrap();
        assert_eq!(merged.line_count(), 6);
        assert_eq!(merged.source_count(), 2);

        // Expected chronological order:
        // 0: B1 (10:00:00.050) [source 1]
        // 1: A1 (10:00:00.100) [source 0]
        // 2: B2 (10:00:01.500) [source 1]
        // 3: A2 (10:00:02.000) [source 0]
        // 4: B3 (10:00:03.000) [source 1]
        // 5: A3 (10:00:05.000) [source 0]

        assert_eq!(merged.get_line_source_id(0), Some(1));
        assert!(merged.get_line(0).unwrap().contains("Line B1"));

        assert_eq!(merged.get_line_source_id(1), Some(0));
        assert!(merged.get_line(1).unwrap().contains("Line A1"));

        assert_eq!(merged.get_line_source_id(2), Some(1));
        assert!(merged.get_line(2).unwrap().contains("Line B2"));

        assert_eq!(merged.get_line_source_id(3), Some(0));
        assert!(merged.get_line(3).unwrap().contains("Line A2"));

        assert_eq!(merged.get_line_source_id(4), Some(1));
        assert!(merged.get_line(4).unwrap().contains("Line B3"));

        assert_eq!(merged.get_line_source_id(5), Some(0));
        assert!(merged.get_line(5).unwrap().contains("Line A3"));
    }

    #[test]
    fn test_merge_preserves_stack_trace_continuity() {
        let file_a_data = b"01-01 10:00:01.000 Exception occurred\n\
                            \tat com.example.App.run(App.java:10)\n\
                            \tat com.example.App.main(App.java:5)\n";

        let file_b_data = b"01-01 10:00:00.500 Server idle\n\
                            01-01 10:00:02.000 Server heartbeat\n";

        let a_file = write_named_temp(file_a_data);
        let b_file = write_named_temp(file_b_data);

        let merged = MergedLogBuffer::open_multiple(&[
            a_file.path().to_path_buf(),
            b_file.path().to_path_buf(),
        ])
        .unwrap();
        assert_eq!(merged.line_count(), 5);

        // Sequence:
        // 0: B Server idle (10:00:00.500)
        // 1: A Exception (10:00:01.000)
        // 2: A stack trace 1 (inherited 10:00:01.000)
        // 3: A stack trace 2 (inherited 10:00:01.000)
        // 4: B Server heartbeat (10:00:02.000)

        assert!(merged.get_line(0).unwrap().contains("Server idle"));
        assert!(merged.get_line(1).unwrap().contains("Exception occurred"));
        assert!(merged.get_line(2).unwrap().contains("App.run"));
        assert!(merged.get_line(3).unwrap().contains("App.main"));
        assert!(merged.get_line(4).unwrap().contains("Server heartbeat"));
    }

    #[test]
    fn test_merge_rejects_more_than_255_sources() {
        let dummy_paths: Vec<PathBuf> = (0..256)
            .map(|i| PathBuf::from(format!("dummy_{}.log", i)))
            .collect();
        let Err(err) = MergedLogBuffer::open_multiple(&dummy_paths) else {
            panic!("expected error for > 255 paths");
        };
        assert_eq!(err.kind(), std::io::ErrorKind::InvalidInput);
        assert!(err.to_string().contains("255"));
    }

    #[test]
    fn test_from_sources_rejects_more_than_255_sources() {
        let tmp = write_named_temp(b"test line\n");

        let buf = Arc::new(FileLogBuffer::open(tmp.path()).unwrap());
        let sources = vec![Arc::clone(&buf); 256];
        let names = vec!["test.log".to_string(); 256];

        let Err(err) = MergedLogBuffer::from_sources(sources, names) else {
            panic!("expected error for > 255 sources");
        };
        assert_eq!(err.kind(), std::io::ErrorKind::InvalidInput);
        assert!(err.to_string().contains("255"));
    }

    #[test]
    fn test_intra_file_year_rollover_dec31_to_jan01() {
        let file_data = b"12-31 23:59:59.999 Line Before Midnight\n\
                          01-01 00:00:00.001 Line After Midnight\n";

        let file = write_named_temp(file_data);

        let merged = MergedLogBuffer::open_multiple(&[file.path().to_path_buf()]).unwrap();
        assert_eq!(merged.line_count(), 2);

        // Row 0 should be Dec 31, Row 1 should be Jan 01
        assert!(merged.get_line(0).unwrap().contains("Line Before Midnight"));
        assert!(merged.get_line(1).unwrap().contains("Line After Midnight"));

        let ts0 = merged.get_line_timestamp_micros(0).unwrap();
        let ts1 = merged.get_line_timestamp_micros(1).unwrap();

        // 2 milliseconds elapsed: from 23:59:59.999 to 00:00:00.001
        assert_eq!(ts1 - ts0, 2_000);
        assert!(
            ts1 > ts0,
            "Jan 01 timestamp must be chronologically after Dec 31"
        );
    }

    #[test]
    fn test_cross_file_year_rollover_source1_dec31_source2_jan01() {
        let file_dec = b"12-31 23:59:58.000 S1 Dec31 58s\n\
                         12-31 23:59:59.500 S1 Dec31 59s\n";

        let file_jan = b"01-01 00:00:00.500 S2 Jan01 00s\n\
                         01-01 00:00:01.000 S2 Jan01 01s\n";

        let dec_file = write_named_temp(file_dec);
        let jan_file = write_named_temp(file_jan);

        let merged = MergedLogBuffer::open_multiple(&[
            dec_file.path().to_path_buf(),
            jan_file.path().to_path_buf(),
        ])
        .unwrap();
        assert_eq!(merged.line_count(), 4);

        // Expected chronological sequence:
        // 0: S1 Dec31 58s (Source 0)
        // 1: S1 Dec31 59s (Source 0)
        // 2: S2 Jan01 00s (Source 1)
        // 3: S2 Jan01 01s (Source 1)
        assert_eq!(merged.get_line_source_id(0), Some(0));
        assert!(merged.get_line(0).unwrap().contains("S1 Dec31 58s"));

        assert_eq!(merged.get_line_source_id(1), Some(0));
        assert!(merged.get_line(1).unwrap().contains("S1 Dec31 59s"));

        assert_eq!(merged.get_line_source_id(2), Some(1));
        assert!(merged.get_line(2).unwrap().contains("S2 Jan01 00s"));

        assert_eq!(merged.get_line_source_id(3), Some(1));
        assert!(merged.get_line(3).unwrap().contains("S2 Jan01 01s"));

        let ts0 = merged.get_line_timestamp_micros(0).unwrap();
        let ts1 = merged.get_line_timestamp_micros(1).unwrap();
        let ts2 = merged.get_line_timestamp_micros(2).unwrap();
        let ts3 = merged.get_line_timestamp_micros(3).unwrap();

        assert!(ts0 < ts1);
        assert!(
            ts1 < ts2,
            "Dec 31 23:59:59.500 must precede Jan 01 00:00:00.500"
        );
        assert!(ts2 < ts3);
        // Time between 23:59:59.500 and 00:00:00.500 is exactly 1 second (1,000,000 micros)
        assert_eq!(ts2 - ts1, 1_000_000);
    }

    #[test]
    fn test_multiline_exception_on_jan01_retains_adjusted_year_timestamp() {
        let file_dec = b"12-31 23:59:59.000 S1 Shutdown initiated\n";
        let file_jan = b"01-01 00:00:01.000 S2 Exception on boot\n\
                         \tat com.example.Boot.init(Boot.java:20)\n\
                         \tat com.example.Boot.main(Boot.java:5)\n\
                         01-01 00:00:02.000 S2 Retry initiated\n";

        let dec_file = write_named_temp(file_dec);
        let jan_file = write_named_temp(file_jan);

        let merged = MergedLogBuffer::open_multiple(&[
            dec_file.path().to_path_buf(),
            jan_file.path().to_path_buf(),
        ])
        .unwrap();
        assert_eq!(merged.line_count(), 5);

        // Expected order:
        // 0: S1 Shutdown (Dec 31)
        // 1: S2 Exception on boot (Jan 01)
        // 2: S2 stack trace line 1 (Jan 01 inherited)
        // 3: S2 stack trace line 2 (Jan 01 inherited)
        // 4: S2 Retry initiated (Jan 01)
        assert!(merged.get_line(0).unwrap().contains("Shutdown initiated"));
        assert!(merged.get_line(1).unwrap().contains("Exception on boot"));
        assert!(merged.get_line(2).unwrap().contains("Boot.init"));
        assert!(merged.get_line(3).unwrap().contains("Boot.main"));
        assert!(merged.get_line(4).unwrap().contains("Retry initiated"));

        let ts0 = merged.get_line_timestamp_micros(0).unwrap();
        let ts1 = merged.get_line_timestamp_micros(1).unwrap();
        let ts2 = merged.get_line_timestamp_micros(2).unwrap();
        let ts3 = merged.get_line_timestamp_micros(3).unwrap();
        let ts4 = merged.get_line_timestamp_micros(4).unwrap();

        assert!(ts0 < ts1);
        assert_eq!(ts1, ts2);
        assert_eq!(ts2, ts3);
        assert!(ts3 < ts4);
    }

    #[test]
    fn test_cross_file_interleaved_dec31_and_jan01_across_multiple_sources() {
        // Source A spans Dec 31 -> Jan 01 (intra-file)
        let file_a = b"12-31 23:59:58.000 S_A Dec 58\n\
                       01-01 00:00:01.000 S_A Jan 01\n";

        // Source B also spans Dec 31 -> Jan 01 (intra-file)
        let file_b = b"12-31 23:59:59.000 S_B Dec 59\n\
                       01-01 00:00:00.500 S_B Jan 00.5\n";

        // Source C only has Jan 01 (cross-file rollover against prior Dec)
        let file_c = b"01-01 00:00:02.000 S_C Jan 02\n";

        let a_file = write_named_temp(file_a);
        let b_file = write_named_temp(file_b);
        let c_file = write_named_temp(file_c);

        let merged = MergedLogBuffer::open_multiple(&[
            a_file.path().to_path_buf(),
            b_file.path().to_path_buf(),
            c_file.path().to_path_buf(),
        ])
        .unwrap();
        assert_eq!(merged.line_count(), 5);

        // Expected sorted order:
        // 0: S_A Dec 58
        // 1: S_B Dec 59
        // 2: S_B Jan 00.5
        // 3: S_A Jan 01
        // 4: S_C Jan 02
        assert!(merged.get_line(0).unwrap().contains("S_A Dec 58"));
        assert!(merged.get_line(1).unwrap().contains("S_B Dec 59"));
        assert!(merged.get_line(2).unwrap().contains("S_B Jan 00.5"));
        assert!(merged.get_line(3).unwrap().contains("S_A Jan 01"));
        assert!(merged.get_line(4).unwrap().contains("S_C Jan 02"));
    }

    #[test]
    fn test_merge_reverse_order_jan01_and_dec31() {
        let file_jan = b"01-01 00:00:00.500 S_Jan Jan01 00s\n\
                         01-01 00:00:01.000 S_Jan Jan01 01s\n";

        let file_dec = b"12-31 23:59:58.000 S_Dec Dec31 58s\n\
                         12-31 23:59:59.500 S_Dec Dec31 59s\n";

        let jan_file = write_named_temp(file_jan);
        let dec_file = write_named_temp(file_dec);

        // Pass in reverse order: [jan, dec]
        let merged = MergedLogBuffer::open_multiple(&[
            jan_file.path().to_path_buf(),
            dec_file.path().to_path_buf(),
        ])
        .unwrap();
        assert_eq!(merged.line_count(), 4);

        // Expected chronological sequence: Dec 31 lines first, Jan 01 lines second
        assert_eq!(merged.get_line_source_id(0), Some(1));
        assert!(merged.get_line(0).unwrap().contains("S_Dec Dec31 58s"));

        assert_eq!(merged.get_line_source_id(1), Some(1));
        assert!(merged.get_line(1).unwrap().contains("S_Dec Dec31 59s"));

        assert_eq!(merged.get_line_source_id(2), Some(0));
        assert!(merged.get_line(2).unwrap().contains("S_Jan Jan01 00s"));

        assert_eq!(merged.get_line_source_id(3), Some(0));
        assert!(merged.get_line(3).unwrap().contains("S_Jan Jan01 01s"));

        let ts1 = merged.get_line_timestamp_micros(1).unwrap();
        let ts2 = merged.get_line_timestamp_micros(2).unwrap();
        assert!(ts1 < ts2);
        // Delta between 23:59:59.500 and 00:00:00.500 is exactly 1 second
        assert_eq!(ts2 - ts1, 1_000_000);
    }

    #[test]
    fn test_log_source_get_timestamp_micros_merged_buffer_preserves_year_offset() {
        let file_dec = b"12-31 23:59:59.000 S1 Dec\n";
        let file_jan = b"01-01 00:00:01.000 S2 Jan\n";

        let dec_file = write_named_temp(file_dec);
        let jan_file = write_named_temp(file_jan);

        let merged = MergedLogBuffer::open_multiple(&[
            dec_file.path().to_path_buf(),
            jan_file.path().to_path_buf(),
        ])
        .unwrap();
        let source: &dyn LogSource = &merged;

        let ts0 = source.get_timestamp_micros(0).expect("ts0 should exist");
        let ts1 = source.get_timestamp_micros(1).expect("ts1 should exist");

        // ts1 must have the ONE_YEAR_MICROS offset preserved through the trait
        assert!(ts1 > ts0);
        assert_eq!(ts1 - ts0, 2_000_000); // Exactly 2 seconds
    }

    #[test]
    fn test_merge_iso8601_and_time_only_no_spurious_year_rollover() {
        let mut iso_file = tempfile::NamedTempFile::new().unwrap();
        std::io::Write::write_all(&mut iso_file, b"2026-01-01 00:00:05.000 ISO event\n").unwrap();
        let mut time_file = tempfile::NamedTempFile::new().unwrap();
        std::io::Write::write_all(&mut time_file, b"00:00:01.000 TimeOnly event\n").unwrap();

        let merged = MergedLogBuffer::open_multiple(&[
            iso_file.path().to_path_buf(),
            time_file.path().to_path_buf(),
        ])
        .unwrap();

        // TimeOnly (1970-01-01 00:00:01) must NOT receive +ONE_YEAR_MICROS
        let time_only_ts = merged.get_line_timestamp_micros(0).unwrap();
        assert_eq!(time_only_ts, 1_000_000);
        assert!(merged.get_line(0).unwrap().contains("TimeOnly"));
        assert!(merged.get_line(1).unwrap().contains("ISO event"));
    }

    #[test]
    fn test_merge_leading_headers_stay_before_first_event() {
        let mut file_a = tempfile::NamedTempFile::new().unwrap();
        std::io::Write::write_all(
            &mut file_a,
            b"--------- beginning of main\n\
              11-06 10:00:02.000 A second\n",
        )
        .unwrap();

        let mut file_b = tempfile::NamedTempFile::new().unwrap();
        std::io::Write::write_all(&mut file_b, b"11-06 10:00:01.000 B first\n").unwrap();

        let mut file_unstamped = tempfile::NamedTempFile::new().unwrap();
        std::io::Write::write_all(&mut file_unstamped, b"pure metadata line\n").unwrap();

        let merged = MergedLogBuffer::open_multiple(&[
            file_a.path().to_path_buf(),
            file_b.path().to_path_buf(),
            file_unstamped.path().to_path_buf(),
        ])
        .unwrap();

        assert_eq!(merged.line_count(), 4);
        assert!(merged.get_line(0).unwrap().contains("pure metadata line"));
        assert_eq!(merged.get_line_timestamp_micros(0), None);
        assert!(merged.get_line(1).unwrap().contains("B first"));
        assert!(merged.get_line(2).unwrap().contains("beginning of main"));
        assert_eq!(merged.get_line_timestamp_micros(2), None);
        assert!(merged.get_line(3).unwrap().contains("A second"));
    }

    #[test]
    fn test_from_sources_rejects_mismatched_source_names() {
        let mut tmp = tempfile::NamedTempFile::new().unwrap();
        std::io::Write::write_all(&mut tmp, b"hello\n").unwrap();
        let buf = Arc::new(FileLogBuffer::open(tmp.path()).unwrap());

        let err = MergedLogBuffer::from_sources(vec![buf], vec![])
            .err()
            .unwrap();
        assert_eq!(err.kind(), std::io::ErrorKind::InvalidInput);
    }

    #[test]
    fn test_same_year_jan_to_dec_file_and_midyear_merge_no_spurious_year_shift() {
        let mut full_year_file = tempfile::NamedTempFile::new().unwrap();
        std::io::Write::write_all(
            &mut full_year_file,
            b"01-15 10:00:00.000 Jan15 start\n12-20 10:00:00.000 Dec20 end\n",
        )
        .unwrap();
        let mut mid_year_file = tempfile::NamedTempFile::new().unwrap();
        std::io::Write::write_all(
            &mut mid_year_file,
            b"06-01 10:00:00.000 Jun01 mid\n06-02 10:00:00.000 Jun02 mid\n",
        )
        .unwrap();

        // Single [01-15..12-20] source via MergedLogBuffer::from_sources
        let single_src = Arc::new(FileLogBuffer::open(full_year_file.path()).unwrap());
        let single_merged =
            MergedLogBuffer::from_sources(vec![single_src], vec!["full.log".into()]).unwrap();
        let ts_jan_single = single_merged.get_line_timestamp_micros(0).unwrap();
        let ts_dec_single = single_merged.get_line_timestamp_micros(1).unwrap();
        assert!(
            ts_jan_single < ONE_YEAR_MICROS,
            "01-15 in same-year [01-15..12-20] file must remain in Year 0"
        );
        assert!(ts_jan_single < ts_dec_single);

        // Merged [01-15..12-20] + [06-01..06-02]
        let merged = MergedLogBuffer::open_multiple(&[
            full_year_file.path().to_path_buf(),
            mid_year_file.path().to_path_buf(),
        ])
        .unwrap();
        assert_eq!(merged.line_count(), 4);
        assert!(merged.get_line(0).unwrap().contains("Jan15"));
        assert!(merged.get_line(1).unwrap().contains("Jun01"));
        assert!(merged.get_line(2).unwrap().contains("Jun02"));
        assert!(merged.get_line(3).unwrap().contains("Dec20"));

        let ts0 = merged.get_line_timestamp_micros(0).unwrap();
        let ts1 = merged.get_line_timestamp_micros(1).unwrap();
        let ts3 = merged.get_line_timestamp_micros(3).unwrap();
        assert!(ts0 < ONE_YEAR_MICROS);
        assert!(ts0 < ts1 && ts1 < ts3);
    }

    #[test]
    fn test_oscillating_dec31_jan01_saturates_without_overflow_panic() {
        // Repeat enough oscillating 12-31 -> 01-01 pairs to exceed i64::MAX / ONE_YEAR_MICROS (~291,672)
        let pair = b"12-31 23:59:59.000 late\n01-01 00:00:01.000 early\n";
        let pairs = 300_000usize;
        let mut payload = Vec::with_capacity(pair.len() * pairs);
        for _ in 0..pairs {
            payload.extend_from_slice(pair);
        }

        let mut tmp = tempfile::NamedTempFile::new().unwrap();
        std::io::Write::write_all(&mut tmp, &payload).unwrap();

        let src = Arc::new(FileLogBuffer::open(tmp.path()).unwrap());
        let merged = MergedLogBuffer::from_sources(vec![src], vec!["osc.log".into()]).unwrap();
        assert_eq!(merged.line_count(), pairs * 2);
        let last_ts = merged
            .get_line_timestamp_micros(merged.line_count() - 1)
            .unwrap();
        assert_eq!(last_ts, i64::MAX);
    }

    #[test]
    fn test_merged_log_buffer_open_multiple_survives_truncation() {
        let mut file_a = write_named_temp(b"01-01 10:00:00.100 A1\n01-01 10:00:02.000 A2\n");
        let mut file_b = write_named_temp(b"01-01 10:00:00.050 B1\n01-01 10:00:01.500 B2\n");

        let merged = MergedLogBuffer::open_multiple(&[
            file_a.path().to_path_buf(),
            file_b.path().to_path_buf(),
        ])
        .expect("open_multiple");

        assert_eq!(merged.line_count(), 4);

        // Truncate both backing files to 0 bytes on disk.
        file_a.as_file_mut().set_len(0).expect("truncate file_a");
        file_a.as_file_mut().sync_all().expect("sync file_a");
        file_b.as_file_mut().set_len(0).expect("truncate file_b");
        file_b.as_file_mut().sync_all().expect("sync file_b");

        assert_eq!(merged.line_count(), 4);
        assert_eq!(merged.get_line(0).as_deref(), Some("01-01 10:00:00.050 B1"));
        assert_eq!(merged.get_raw_line(1), Some(&b"01-01 10:00:00.100 A1"[..]));
        assert_eq!(
            merged.get_line_arc(2).as_deref(),
            Some("01-01 10:00:01.500 B2")
        );
        assert_eq!(merged.get_line(3).as_deref(), Some("01-01 10:00:02.000 A2"));

        let ts0 = merged.get_timestamp_micros(0).expect("ts0");
        let ts1 = merged.get_timestamp_micros(1).expect("ts1");
        let ts2 = merged.get_timestamp_micros(2).expect("ts2");
        let ts3 = merged.get_timestamp_micros(3).expect("ts3");
        assert!(ts0 < ts1 && ts1 < ts2 && ts2 < ts3);
    }

    #[test]
    fn test_merged_buffer_is_truncated_on_disk() {
        let file_a =
            write_named_temp(b"01-01 10:00:00.100 A1 padding\n01-01 10:00:02.000 A2 padding\n");
        let file_b =
            write_named_temp(b"01-01 10:00:00.050 B1 padding\n01-01 10:00:01.500 B2 padding\n");

        let buf_a = Arc::new(FileLogBuffer::open_mmap(file_a.path()).expect("open_mmap a"));
        let buf_b = Arc::new(FileLogBuffer::open_mmap(file_b.path()).expect("open_mmap b"));
        let merged =
            MergedLogBuffer::from_sources(vec![buf_a, buf_b], vec!["a.log".into(), "b.log".into()])
                .expect("from_sources");

        assert!(!merged.is_truncated_on_disk());

        // On Unix, external file modification succeeds while mmap is active.
        // (Windows blocks shrinking a file with an open mapped view via ERROR_USER_MAPPED_FILE.)
        #[cfg(unix)]
        {
            // Appending to an underlying file must not trigger a false positive.
            use std::io::Write;
            let mut file_a_handle = file_a.as_file();
            writeln!(file_a_handle, "01-01 10:00:03.000 A3 appended").expect("append file_a");
            file_a_handle.sync_all().expect("sync appended");
            assert!(!merged.is_truncated_on_disk());

            // Truncating 1 of 2 mmap-backed files must be detected immediately.
            file_b.as_file().set_len(10).expect("truncate file_b");
            file_b.as_file().sync_all().expect("sync truncated");
            assert!(merged.is_truncated_on_disk());
        }
    }
}
