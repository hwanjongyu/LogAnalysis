pub mod column;
pub mod correlation;
pub mod file_buffer;
pub mod merged_buffer;
pub mod stream_buffer;
pub mod timestamp;

use std::borrow::Cow;
use std::sync::Arc;

pub use column::{
    parse_column_line_auto, parse_column_line_with_parsers, parse_logcat_column_line,
    BriefColumnParser, LogFormatParser, ParsedColumnLine, ThreadtimeColumnParser,
    BRIEF_COLUMN_PARSER, DEFAULT_COLUMN_PARSERS, THREADTIME_COLUMN_PARSER,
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
        match self {
            Self::Merged(m) => {
                let s_id = m.get_line_source_id(idx)?;
                let name = m.source_name(s_id)?;
                Some((s_id, name))
            }
            _ => None,
        }
    }

    /// Returns the cumulative number of leading lines evicted from a streaming buffer.
    pub fn total_trimmed(&self) -> usize {
        match self {
            Self::Stream(s) => s.total_trimmed(),
            _ => 0,
        }
    }

    /// Returns how many leading lines were evicted since `prev_total_trimmed`.
    pub fn head_trimmed_since(&self, prev_total_trimmed: usize) -> usize {
        match self {
            Self::Stream(s) => s.head_trimmed_since(prev_total_trimmed),
            _ => 0,
        }
    }

    /// Returns `true` if the active source relies on an OS memory mapping whose underlying
    /// file has been truncated on disk below its mapped byte size.
    pub fn is_truncated_on_disk(&self) -> bool {
        match self {
            Self::File(f) => f.is_truncated_on_disk(),
            Self::Merged(m) => m.is_truncated_on_disk(),
            Self::Stream(_) => false,
        }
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
}
