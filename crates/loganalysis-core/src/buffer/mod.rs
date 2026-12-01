pub mod column;
pub mod correlation;
pub mod file_buffer;
pub mod merged_buffer;
pub mod stream_buffer;
pub mod timestamp;

use std::borrow::Cow;
use std::sync::Arc;

pub use column::{
    compute_facet_tags, parse_column_line_auto, parse_column_line_with_parsers,
    parse_logcat_column_line, BriefColumnParser, LogFormatParser, ParsedColumnLine,
    ThreadtimeColumnParser, BRIEF_COLUMN_PARSER, DEFAULT_COLUMN_PARSERS, THREADTIME_COLUMN_PARSER,
};
pub use correlation::find_nearest_timestamp_row;
pub use file_buffer::FileLogBuffer;
pub type SingleLogBuffer = FileLogBuffer;
pub use merged_buffer::{MergedLineRef, MergedLogBuffer};
pub use stream_buffer::{SharedStreamBuffer, StreamBufferInner, StreamLogBuffer, STREAM_PAGE_SIZE};
pub use timestamp::{
    compute_delta_micros, compute_delta_micros_typed, extract_timestamp,
    extract_timestamp_with_kind, format_delta_micros, format_epoch_utc, LatencyLevel, LogTimestamp,
    ParsedTimestamp, TimestampKind, EARLY_YEAR_THRESHOLD_MICROS,
};

/// Unified log source enum representing either a file-backed mmap buffer, streaming buffer, or merged multi-file buffer.
pub enum ActiveLogSource {
    File(FileLogBuffer),
    Stream(StreamLogBuffer),
    Merged(MergedLogBuffer),
}

impl std::fmt::Debug for ActiveLogSource {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::File(_) => write!(f, "ActiveLogSource::File"),
            Self::Stream(s) => write!(f, "ActiveLogSource::Stream({:?})", s),
            Self::Merged(m) => write!(
                f,
                "ActiveLogSource::Merged({} files, {} lines)",
                m.source_count(),
                m.line_count()
            ),
        }
    }
}

impl ActiveLogSource {
    /// Returns the (source_id, source_file_name) if this source is a multi-file merged buffer.
    pub fn get_line_source_info(&self, idx: usize) -> Option<(u8, &str)> {
        <Self as LogSource>::get_line_source_info(self, idx)
    }

    /// Returns the cumulative number of leading lines evicted from a streaming buffer.
    pub fn total_trimmed(&self) -> usize {
        <Self as LogSource>::total_trimmed(self)
    }

    /// Returns how many leading lines were evicted since `prev_total_trimmed`.
    pub fn head_trimmed_since(&self, prev_total_trimmed: usize) -> usize {
        <Self as LogSource>::head_trimmed_since(self, prev_total_trimmed)
    }

    /// Returns `true` if the active source relies on an OS memory mapping whose underlying
    /// file has been truncated on disk below its mapped byte size.
    pub fn is_truncated_on_disk(&self) -> bool {
        <Self as LogSource>::is_truncated_on_disk(self)
    }
}

impl LogSource for ActiveLogSource {
    #[inline]
    fn line_count(&self) -> usize {
        match self {
            Self::File(f) => f.line_count(),
            Self::Stream(s) => s.line_count(),
            Self::Merged(m) => m.line_count(),
        }
    }

    #[inline]
    fn get_raw_line(&self, idx: usize) -> Option<&[u8]> {
        match self {
            Self::File(f) => f.get_raw_line(idx),
            Self::Stream(s) => s.get_raw_line(idx),
            Self::Merged(m) => m.get_raw_line(idx),
        }
    }

    #[inline]
    fn get_line(&self, idx: usize) -> Option<Cow<'_, str>> {
        match self {
            Self::File(f) => f.get_line(idx),
            Self::Stream(s) => s.get_line(idx),
            Self::Merged(m) => m.get_line(idx),
        }
    }

    #[inline]
    fn get_line_arc(&self, idx: usize) -> Option<Arc<str>> {
        match self {
            Self::File(f) => f.get_line_arc(idx),
            Self::Stream(s) => s.get_line_arc(idx),
            Self::Merged(m) => m.get_line_arc(idx),
        }
    }

    #[inline]
    fn get_measured_length(&self, idx: usize) -> usize {
        match self {
            Self::File(f) => f.get_measured_length(idx),
            Self::Stream(s) => s.get_measured_length(idx),
            Self::Merged(m) => m.get_measured_length(idx),
        }
    }

    #[inline]
    fn get_timestamp_micros(&self, idx: usize) -> Option<i64> {
        match self {
            Self::File(f) => f.get_timestamp_micros(idx),
            Self::Stream(s) => s.get_timestamp_micros(idx),
            Self::Merged(m) => m.get_timestamp_micros(idx),
        }
    }

    #[inline]
    fn max_line_len(&self) -> usize {
        match self {
            Self::File(f) => <FileLogBuffer as LogSource>::max_line_len(f),
            Self::Stream(s) => <StreamLogBuffer as LogSource>::max_line_len(s),
            Self::Merged(m) => <MergedLogBuffer as LogSource>::max_line_len(m),
        }
    }

    #[inline]
    fn byte_size(&self) -> usize {
        match self {
            Self::File(f) => <FileLogBuffer as LogSource>::byte_size(f),
            Self::Stream(s) => <StreamLogBuffer as LogSource>::byte_size(s),
            Self::Merged(m) => <MergedLogBuffer as LogSource>::byte_size(m),
        }
    }

    #[inline]
    fn storage_backend_label(&self) -> &'static str {
        match self {
            Self::File(f) => <FileLogBuffer as LogSource>::storage_backend_label(f),
            Self::Stream(s) => <StreamLogBuffer as LogSource>::storage_backend_label(s),
            Self::Merged(m) => <MergedLogBuffer as LogSource>::storage_backend_label(m),
        }
    }

    #[inline]
    fn total_trimmed(&self) -> usize {
        match self {
            Self::File(f) => <FileLogBuffer as LogSource>::total_trimmed(f),
            Self::Stream(s) => <StreamLogBuffer as LogSource>::total_trimmed(s),
            Self::Merged(m) => <MergedLogBuffer as LogSource>::total_trimmed(m),
        }
    }

    #[inline]
    fn head_trimmed_since(&self, prev_total_trimmed: usize) -> usize {
        match self {
            Self::File(f) => {
                <FileLogBuffer as LogSource>::head_trimmed_since(f, prev_total_trimmed)
            }
            Self::Stream(s) => {
                <StreamLogBuffer as LogSource>::head_trimmed_since(s, prev_total_trimmed)
            }
            Self::Merged(m) => {
                <MergedLogBuffer as LogSource>::head_trimmed_since(m, prev_total_trimmed)
            }
        }
    }

    fn is_truncated_on_disk(&self) -> bool {
        match self {
            Self::File(f) => <FileLogBuffer as LogSource>::is_truncated_on_disk(f),
            Self::Stream(s) => <StreamLogBuffer as LogSource>::is_truncated_on_disk(s),
            Self::Merged(m) => <MergedLogBuffer as LogSource>::is_truncated_on_disk(m),
        }
    }

    #[inline]
    fn get_line_source_info(&self, idx: usize) -> Option<(u8, &str)> {
        match self {
            Self::File(f) => <FileLogBuffer as LogSource>::get_line_source_info(f, idx),
            Self::Stream(s) => <StreamLogBuffer as LogSource>::get_line_source_info(s, idx),
            Self::Merged(m) => <MergedLogBuffer as LogSource>::get_line_source_info(m, idx),
        }
    }
}

/// A common trait for log data sources (mmap file or streaming memory buffer)
pub trait LogSource: Send + Sync {
    /// Total number of lines in this log source
    fn line_count(&self) -> usize;

    /// Retrieve the raw line bytes for a 0-based line index (without trailing \r or \n)
    fn get_raw_line(&self, idx: usize) -> Option<&[u8]>;

    /// Retrieve the line as a UTF-8 string with lossy replacement
    fn get_line(&self, idx: usize) -> Option<Cow<'_, str>> {
        self.get_raw_line(idx)
            .map(|bytes| String::from_utf8_lossy(bytes))
    }

    /// Retrieve the line as an `Arc<str>`, reusing existing Arc when available to eliminate copying
    fn get_line_arc(&self, idx: usize) -> Option<Arc<str>> {
        self.get_line(idx).map(|s| Arc::from(s.as_ref()))
    }

    /// Retrieve the measured character display column width of the line (excluding trailing whitespace/newlines).
    /// Uses East Asian Unicode width so CJK full-width characters reserve 2 monospace columns.
    fn get_measured_length(&self, idx: usize) -> usize {
        self.get_raw_line(idx)
            .map(measure_display_width)
            .unwrap_or(0)
    }

    /// Retrieve the microsecond timestamp for line idx (normalized across year rollovers).
    fn get_timestamp_micros(&self, idx: usize) -> Option<i64> {
        self.get_raw_line(idx)
            .and_then(extract_timestamp)
            .map(|t| t.total_micros)
    }

    /// Returns the cached maximum display column width across lines in this source.
    fn max_line_len(&self) -> usize {
        0
    }

    /// Returns the estimated or exact memory/mapped byte footprint of this source.
    fn byte_size(&self) -> usize {
        self.line_count().saturating_mul(128)
    }

    /// Returns a human-readable storage backend label (`"Heap"`, `"MMap"`, `"Merged"`).
    fn storage_backend_label(&self) -> &'static str {
        "Heap"
    }

    /// Returns the cumulative number of leading lines evicted from a streaming ring buffer.
    fn total_trimmed(&self) -> usize {
        0
    }

    /// Returns how many leading lines were evicted since `prev_total_trimmed`.
    fn head_trimmed_since(&self, prev_total_trimmed: usize) -> usize {
        self.total_trimmed().saturating_sub(prev_total_trimmed)
    }

    /// Returns `true` if this source relies on an OS memory mapping whose underlying
    /// file has shrunk on disk below its mapped byte size.
    fn is_truncated_on_disk(&self) -> bool {
        false
    }

    /// Returns `(source_id, source_file_name)` for multi-file merged buffers.
    fn get_line_source_info(&self, _idx: usize) -> Option<(u8, &str)> {
        None
    }
}

/// Measures the monospace display column width of raw line bytes (excluding trailing ASCII whitespace/newlines).
/// Uses a zero-allocation fast path for printable ASCII lines and falls back to Unicode width for UTF-8/CJK text.
#[inline]
pub fn measure_display_width(bytes: &[u8]) -> usize {
    let trimmed = trim_trailing_whitespace(bytes);
    if trimmed.iter().all(|&b| (0x20..=0x7e).contains(&b)) {
        trimmed.len()
    } else {
        let s = String::from_utf8_lossy(trimmed);
        unicode_width::UnicodeWidthStr::width(s.as_ref())
    }
}

/// Helper function to trim trailing `\r` and `\n` from a byte slice
#[inline]
pub fn trim_line_end(mut slice: &[u8]) -> &[u8] {
    while let Some((&last, rest)) = slice.split_last() {
        if last == b'\n' || last == b'\r' {
            slice = rest;
        } else {
            break;
        }
    }
    slice
}

/// Helper function to trim trailing whitespace including `\r` and `\n` for measurements
#[inline]
pub fn trim_trailing_whitespace(mut slice: &[u8]) -> &[u8] {
    while let Some((&last, rest)) = slice.split_last() {
        if last.is_ascii_whitespace() {
            slice = rest;
        } else {
            break;
        }
    }
    slice
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::Write;
    use tempfile::NamedTempFile;

    #[test]
    fn test_active_log_source_is_truncated_on_disk() {
        // 1. Stream source is never disk-truncated
        let mut stream = StreamLogBuffer::new(100, 10);
        stream.append_chunk(vec!["01-01 10:00:00.000 line".to_string()]);
        let stream_src = ActiveLogSource::Stream(stream);
        assert!(!stream_src.is_truncated_on_disk());

        // 2. Heap-backed FileLogBuffer remains false even after disk truncation
        let mut heap_file = NamedTempFile::new().expect("create heap temp");
        writeln!(heap_file, "01-01 10:00:00.000 heap line one").unwrap();
        heap_file.flush().unwrap();
        let heap_src =
            ActiveLogSource::File(FileLogBuffer::open_heap(heap_file.path()).expect("open_heap"));
        assert!(!heap_src.is_truncated_on_disk());
        heap_file.as_file().set_len(2).unwrap();
        heap_file.as_file().sync_all().unwrap();
        assert!(!heap_src.is_truncated_on_disk());

        // 3. Mmap-backed FileLogBuffer reflects disk truncation
        let mut mmap_file = NamedTempFile::new().expect("create mmap temp");
        writeln!(mmap_file, "01-01 10:00:00.000 mmap line one with padding").unwrap();
        mmap_file.flush().unwrap();
        let mmap_src =
            ActiveLogSource::File(FileLogBuffer::open_mmap(mmap_file.path()).expect("open_mmap"));
        assert!(!mmap_src.is_truncated_on_disk());
        #[cfg(unix)]
        {
            mmap_file.as_file().set_len(5).unwrap();
            mmap_file.as_file().sync_all().unwrap();
            assert!(mmap_src.is_truncated_on_disk());
        }

        // 4. Merged(Mmap) reflects underlying truncation of any member file
        let mut merged_a = NamedTempFile::new().expect("create merged_a");
        let mut merged_b = NamedTempFile::new().expect("create merged_b");
        writeln!(merged_a, "01-01 10:00:00.000 merged a line").unwrap();
        writeln!(merged_b, "01-01 10:00:01.000 merged b line").unwrap();
        merged_a.flush().unwrap();
        merged_b.flush().unwrap();
        let merged = MergedLogBuffer::from_sources(
            vec![
                Arc::new(FileLogBuffer::open_mmap(merged_a.path()).expect("mmap a")),
                Arc::new(FileLogBuffer::open_mmap(merged_b.path()).expect("mmap b")),
            ],
            vec!["a.log".into(), "b.log".into()],
        )
        .expect("from_sources");
        let merged_src = ActiveLogSource::Merged(merged);
        assert!(!merged_src.is_truncated_on_disk());
        #[cfg(unix)]
        {
            merged_b.as_file().set_len(4).unwrap();
            merged_b.as_file().sync_all().unwrap();
            assert!(merged_src.is_truncated_on_disk());
        }
    }

    #[test]
    fn test_log_source_polymorphic_metadata() {
        // 1. FileLogBuffer::open_heap via &dyn LogSource
        let mut heap_file = NamedTempFile::new().expect("create heap temp");
        let heap_content = b"01-01 10:00:00.000 short\n01-01 10:00:01.000 longest_line_here\n";
        heap_file.write_all(heap_content).unwrap();
        heap_file.flush().unwrap();
        let heap_buf = FileLogBuffer::open_heap(heap_file.path()).expect("open_heap");
        let heap_dyn: &dyn LogSource = &heap_buf;
        assert_eq!(heap_dyn.storage_backend_label(), "Heap");
        assert_eq!(heap_dyn.byte_size(), heap_content.len());
        assert_eq!(heap_dyn.max_line_len(), heap_buf.max_line_len());
        assert_eq!(heap_dyn.total_trimmed(), 0);
        assert_eq!(heap_dyn.head_trimmed_since(0), 0);
        assert!(!heap_dyn.is_truncated_on_disk());
        assert_eq!(heap_dyn.get_line_source_info(0), None);

        // 2. FileLogBuffer::open_mmap via &dyn LogSource (+ Unix truncation)
        let mut mmap_file = NamedTempFile::new().expect("create mmap temp");
        let mmap_content = b"01-01 10:00:00.000 mmap payload line with extra padding\n";
        mmap_file.write_all(mmap_content).unwrap();
        mmap_file.flush().unwrap();
        let mmap_buf = FileLogBuffer::open_mmap(mmap_file.path()).expect("open_mmap");
        let mmap_dyn: &dyn LogSource = &mmap_buf;
        assert_eq!(mmap_dyn.storage_backend_label(), "MMap");
        assert_eq!(mmap_dyn.byte_size(), mmap_content.len());
        assert_eq!(mmap_dyn.max_line_len(), mmap_buf.max_line_len());
        assert_eq!(mmap_dyn.total_trimmed(), 0);
        assert_eq!(mmap_dyn.head_trimmed_since(0), 0);
        assert_eq!(mmap_dyn.get_line_source_info(0), None);
        assert!(!mmap_dyn.is_truncated_on_disk());
        #[cfg(unix)]
        {
            mmap_file.as_file().set_len(4).unwrap();
            mmap_file.as_file().sync_all().unwrap();
            assert!(mmap_dyn.is_truncated_on_disk());
        }

        // 3. StreamLogBuffer after append + trim via &dyn LogSource
        let mut stream = StreamLogBuffer::new(4, 2);
        stream.append_chunk(vec![
            "01-01 10:00:00.000 s1".to_string(),
            "01-01 10:00:01.000 s2_wider".to_string(),
            "01-01 10:00:02.000 s3".to_string(),
            "01-01 10:00:03.000 s4".to_string(),
            "01-01 10:00:04.000 s5".to_string(),
            "01-01 10:00:05.000 s6".to_string(),
        ]);
        let trimmed = stream.trim_if_needed().expect("trim");
        assert!(trimmed > 0);
        let stream_dyn: &dyn LogSource = &stream;
        assert_eq!(stream_dyn.storage_backend_label(), "Heap");
        assert_eq!(stream_dyn.byte_size(), stream_dyn.line_count() * 128);
        assert_eq!(stream_dyn.total_trimmed(), trimmed);
        assert_eq!(stream_dyn.head_trimmed_since(1), trimmed - 1);
        assert_eq!(stream_dyn.max_line_len(), stream.max_line_len());
        assert!(!stream_dyn.is_truncated_on_disk());
        assert_eq!(stream_dyn.get_line_source_info(0), None);

        // 4. MergedLogBuffer via &dyn LogSource (+ Unix truncation propagation)
        let mut ma = NamedTempFile::new().expect("create ma");
        let mut mb = NamedTempFile::new().expect("create mb");
        writeln!(ma, "01-01 10:00:00.000 alpha_from_a").unwrap();
        writeln!(mb, "01-01 10:00:01.000 beta_from_b_longer").unwrap();
        ma.flush().unwrap();
        mb.flush().unwrap();
        let merged = MergedLogBuffer::from_sources(
            vec![
                Arc::new(FileLogBuffer::open_mmap(ma.path()).expect("mmap ma")),
                Arc::new(FileLogBuffer::open_mmap(mb.path()).expect("mmap mb")),
            ],
            vec!["alpha.log".into(), "beta.log".into()],
        )
        .expect("from_sources");
        let merged_dyn: &dyn LogSource = &merged;
        assert_eq!(merged_dyn.storage_backend_label(), "Merged");
        assert_eq!(merged_dyn.byte_size(), merged_dyn.line_count() * 128);
        assert_eq!(merged_dyn.max_line_len(), merged.max_line_len());
        assert_eq!(merged_dyn.get_line_source_info(0), Some((0, "alpha.log")));
        assert_eq!(merged_dyn.get_line_source_info(1), Some((1, "beta.log")));
        assert_eq!(merged_dyn.total_trimmed(), 0);
        assert_eq!(merged_dyn.head_trimmed_since(0), 0);
        assert!(!merged_dyn.is_truncated_on_disk());
        #[cfg(unix)]
        {
            mb.as_file().set_len(2).unwrap();
            mb.as_file().sync_all().unwrap();
            assert!(merged_dyn.is_truncated_on_disk());
        }

        // 5. ActiveLogSource trait dispatch & inherent forwarders
        let active_stream = ActiveLogSource::Stream(stream);
        let active_dyn: &dyn LogSource = &active_stream;
        assert_eq!(active_dyn.max_line_len(), active_stream.max_line_len());
        assert_eq!(active_dyn.total_trimmed(), active_stream.total_trimmed());
        assert_eq!(
            active_dyn.head_trimmed_since(1),
            active_stream.head_trimmed_since(1)
        );
        assert_eq!(
            active_dyn.is_truncated_on_disk(),
            active_stream.is_truncated_on_disk()
        );
        assert_eq!(
            active_dyn.get_line_source_info(0),
            active_stream.get_line_source_info(0)
        );
        assert_eq!(active_dyn.storage_backend_label(), "Heap");
        assert_eq!(active_dyn.byte_size(), active_dyn.line_count() * 128);
    }
}
