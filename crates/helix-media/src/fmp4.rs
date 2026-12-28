//! Bounded, pure-safe-Rust ISO BMFF Fragmented MP4 (`fMP4`) parser and appendable segment buffer.
//!
//! Parses initialization segments (`ftyp` + `moov`) and media segments (`moof` + `mdat`) with
//! strict resource bounds, checked arithmetic, and zero panics on truncated or adversarial input.
//!
//! Does not perform any decoding, network I/O, or `unsafe` operations.

#![forbid(unsafe_code)]

use std::collections::VecDeque;
use std::fmt;

use crate::error::MediaError;
use crate::limits::{MediaLimits, MAX_CHUNK_BYTES};

/// Default maximum container box nesting depth.
pub const DEFAULT_MAX_BOX_DEPTH: usize = 16;
/// Default maximum total boxes inspected in a single segment.
pub const DEFAULT_MAX_BOXES_PER_SEGMENT: usize = 4096;
/// Default maximum byte size of a single appended segment (16 MiB).
pub const DEFAULT_MAX_SEGMENT_BYTES: usize = MAX_CHUNK_BYTES * 16;
/// Default maximum number of tracks allowed in an initialization segment.
pub const DEFAULT_MAX_TRACKS: usize = 16;
/// Default maximum number of sample entries allowed in a single `trun` box.
pub const DEFAULT_MAX_SAMPLES_PER_TRUN: usize = 65_536;
/// Default maximum number of queued media segments held by [`Fmp4SegmentBuffer`].
pub const DEFAULT_MAX_QUEUED_SEGMENTS: usize = 1024;
/// Default maximum number of compatible brand FourCCs parsed from `ftyp`.
pub const DEFAULT_MAX_COMPATIBLE_BRANDS: usize = 64;

const TFHD_FLAG_BASE_DATA_OFFSET_PRESENT: u32 = 0x00_0001;
const TFHD_FLAG_SAMPLE_DESCRIPTION_INDEX_PRESENT: u32 = 0x00_0002;
const TFHD_FLAG_DEFAULT_SAMPLE_DURATION_PRESENT: u32 = 0x00_0008;
const TFHD_FLAG_DEFAULT_SAMPLE_SIZE_PRESENT: u32 = 0x00_0010;
const TFHD_FLAG_DEFAULT_SAMPLE_FLAGS_PRESENT: u32 = 0x00_0020;
const TFHD_FLAG_DEFAULT_BASE_IS_MOOF: u32 = 0x02_0000;

const TRUN_FLAG_DATA_OFFSET_PRESENT: u32 = 0x00_0001;
const TRUN_FLAG_FIRST_SAMPLE_FLAGS_PRESENT: u32 = 0x00_0004;
const TRUN_FLAG_SAMPLE_DURATION_PRESENT: u32 = 0x00_0100;
const TRUN_FLAG_SAMPLE_SIZE_PRESENT: u32 = 0x00_0200;
const TRUN_FLAG_SAMPLE_FLAGS_PRESENT: u32 = 0x00_0400;
const TRUN_FLAG_SAMPLE_CTO_PRESENT: u32 = 0x00_0800;

const RANGE_MERGE_EPSILON_SECS: f64 = 0.002;

/// Resource and security bounds enforced across fMP4 parsing and buffering.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Fmp4Limits {
    /// Maximum nested container box depth.
    pub max_box_depth: usize,
    /// Maximum boxes parsed inside a single segment.
    pub max_boxes_per_segment: usize,
    /// Maximum size in bytes of a single init or media segment.
    pub max_segment_bytes: usize,
    /// Maximum total buffered bytes (init + queued media segments) in [`Fmp4SegmentBuffer`].
    pub max_buffer_bytes: usize,
    /// Maximum tracks accepted inside a `moov` box.
    pub max_tracks: usize,
    /// Maximum sample entries accepted inside a single `trun` box.
    pub max_samples_per_trun: usize,
    /// Maximum number of queued media segments in [`Fmp4SegmentBuffer`].
    pub max_queued_segments: usize,
    /// Maximum compatible brand entries accepted inside `ftyp`.
    pub max_compatible_brands: usize,
    /// Maximum permitted video width (pixels).
    pub max_video_width: u32,
    /// Maximum permitted video height (pixels).
    pub max_video_height: u32,
}

impl Default for Fmp4Limits {
    fn default() -> Self {
        Self::from_media_limits(&MediaLimits::default())
    }
}

impl Fmp4Limits {
    /// Derives fMP4 bounds from the shared [`MediaLimits`] policy.
    pub fn from_media_limits(limits: &MediaLimits) -> Self {
        let max_buffer_bytes = limits.max_stream_buffer_bytes.max(1);
        let max_segment_bytes = DEFAULT_MAX_SEGMENT_BYTES
            .min(max_buffer_bytes)
            .max(1);
        Self {
            max_box_depth: DEFAULT_MAX_BOX_DEPTH,
            max_boxes_per_segment: DEFAULT_MAX_BOXES_PER_SEGMENT,
            max_segment_bytes,
            max_buffer_bytes,
            max_tracks: DEFAULT_MAX_TRACKS,
            max_samples_per_trun: DEFAULT_MAX_SAMPLES_PER_TRUN,
            max_queued_segments: DEFAULT_MAX_QUEUED_SEGMENTS,
            max_compatible_brands: DEFAULT_MAX_COMPATIBLE_BRANDS,
            max_video_width: limits.max_video_width,
            max_video_height: limits.max_video_height,
        }
    }
}

/// Four-character ISO BMFF box or codec identifier (e.g. `avc1`, `mp4a`, `vide`).
#[derive(Clone, Copy, PartialEq, Eq, Hash)]
pub struct FourCc(pub [u8; 4]);

impl FourCc {
    /// Returns the raw four-byte identifier.
    pub const fn as_bytes(self) -> [u8; 4] {
        self.0
    }

    /// Formats the FourCC as printable ASCII, replacing non-printable bytes with `.`.
    pub fn to_ascii_lossy(self) -> String {
        self.0
            .iter()
            .map(|&b| {
                if (0x20..=0x7E).contains(&b) {
                    char::from(b)
                } else {
                    '.'
                }
            })
            .collect()
    }
}

impl fmt::Debug for FourCc {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "FourCc(\"{}\")", self.to_ascii_lossy())
    }
}

impl fmt::Display for FourCc {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.to_ascii_lossy())
    }
}

/// Track kind derived from the `hdlr` handler type box.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Fmp4TrackKind {
    /// Video track (`vide`).
    Video,
    /// Audio track (`soun`).
    Audio,
    /// Any other ISO BMFF handler type (e.g. `subt`, `meta`).
    Other(FourCc),
}

/// Parsed file-type (`ftyp`) box.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Fmp4FileType {
    /// Major brand FourCC.
    pub major_brand: FourCc,
    /// Minor version field.
    pub minor_version: u32,
    /// Compatible brands listed after `minor_version`.
    pub compatible_brands: Vec<FourCc>,
}

/// Metadata for a single track parsed from `moov/trak`.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Fmp4TrackInfo {
    /// Track identifier from `tkhd`.
    pub track_id: u32,
    /// Track handler kind from `hdlr`.
    pub kind: Fmp4TrackKind,
    /// Media timescale (ticks per second) from `mdhd`.
    pub timescale: u32,
    /// Media duration in `timescale` units from `mdhd`.
    pub duration: u64,
    /// Coded or display width in pixels (from `tkhd`, falling back to `stsd`).
    pub width: u32,
    /// Coded or display height in pixels (from `tkhd`, falling back to `stsd`).
    pub height: u32,
    /// First sample description codec FourCC from `stsd` (e.g. `avc1`, `avc3`, `hev1`, `mp4a`, `opus`).
    pub codec: Option<FourCc>,
    /// Audio sample rate (Hz) extracted from audio sample entry when present.
    pub sample_rate: Option<u32>,
    /// Audio channel count extracted from audio sample entry when present.
    pub channels: Option<u16>,
}

/// Parsed initialization segment (`ftyp` + `moov`).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Fmp4InitSegment {
    /// Optional `ftyp` box preceding or accompanying `moov`.
    pub ftyp: Option<Fmp4FileType>,
    /// Movie header (`mvhd`) timescale (0 if `mvhd` was omitted).
    pub movie_timescale: u32,
    /// Movie header (`mvhd`) duration in `movie_timescale` ticks.
    pub movie_duration: u64,
    /// Tracks discovered inside `moov`.
    pub tracks: Vec<Fmp4TrackInfo>,
}

/// Parsed `tfhd` track fragment header box.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Fmp4TrackFragmentHeader {
    /// Target track identifier.
    pub track_id: u32,
    /// Raw 24-bit FullBox flags.
    pub flags: u32,
    /// Optional explicit base data offset.
    pub base_data_offset: Option<u64>,
    /// Optional sample description index override.
    pub sample_description_index: Option<u32>,
    /// Optional default sample duration in track timescale ticks.
    pub default_sample_duration: Option<u32>,
    /// Optional default sample byte size.
    pub default_sample_size: Option<u32>,
    /// Optional default sample flags.
    pub default_sample_flags: Option<u32>,
    /// Whether `default-base-is-moof` flag (`0x020000`) is set.
    pub default_base_is_moof: bool,
}

/// Single sample entry parsed from a `trun` box.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Fmp4TrunSample {
    /// Optional per-sample duration in track timescale ticks.
    pub duration: Option<u32>,
    /// Optional per-sample byte size.
    pub size: Option<u32>,
    /// Optional per-sample flags.
    pub flags: Option<u32>,
    /// Optional per-sample composition time offset (unsigned for v0, signed for v1).
    pub composition_time_offset: Option<i64>,
}

/// Parsed `trun` track fragment run box.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Fmp4TrackRun {
    /// FullBox version (`0` or `1`).
    pub version: u8,
    /// Raw 24-bit FullBox flags.
    pub flags: u32,
    /// Declared sample count.
    pub sample_count: u32,
    /// Optional signed byte offset from base data offset to first sample.
    pub data_offset: Option<i32>,
    /// Optional flags overriding the first sample.
    pub first_sample_flags: Option<u32>,
    /// Parsed sample entries (empty if no per-sample flag bits are set).
    pub samples: Vec<Fmp4TrunSample>,
}

/// Parsed `traf` track fragment container.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Fmp4TrackFragment {
    /// Track fragment header (`tfhd`).
    pub tfhd: Fmp4TrackFragmentHeader,
    /// Base media decode time from `tfdt` (supports both v0 32-bit and v1 64-bit).
    pub base_media_decode_time: Option<u64>,
    /// FullBox version of `tfdt` (`0` or `1`) if present.
    pub tfdt_version: Option<u8>,
    /// Track runs (`trun`) contained within this fragment.
    pub truns: Vec<Fmp4TrackRun>,
}

impl Fmp4TrackFragment {
    /// Total declared samples across all `trun` boxes in this track fragment.
    pub fn total_samples(&self) -> usize {
        self.truns
            .iter()
            .fold(0_usize, |acc, t| acc.saturating_add(t.sample_count as usize))
    }

    /// Total duration in track timescale ticks using per-sample or `tfhd` default durations.
    pub fn total_duration_ticks(&self) -> u64 {
        let default_dur = u64::from(self.tfhd.default_sample_duration.unwrap_or(0));
        self.truns.iter().fold(0_u64, |acc, trun| {
            let run_ticks = if trun.samples.is_empty() {
                u64::from(trun.sample_count).saturating_mul(default_dur)
            } else {
                trun.samples.iter().fold(0_u64, |s_acc, sample| {
                    let d = sample.duration.map_or(default_dur, u64::from);
                    s_acc.saturating_add(d)
                })
            };
            acc.saturating_add(run_ticks)
        })
    }

    /// Total payload byte size declared across `trun` entries (falling back to `tfhd` default size).
    pub fn total_byte_size(&self) -> u64 {
        let default_size = u64::from(self.tfhd.default_sample_size.unwrap_or(0));
        self.truns.iter().fold(0_u64, |acc, trun| {
            let run_bytes = if trun.samples.is_empty() {
                u64::from(trun.sample_count).saturating_mul(default_size)
            } else {
                trun.samples.iter().fold(0_u64, |s_acc, sample| {
                    let sz = sample.size.map_or(default_size, u64::from);
                    s_acc.saturating_add(sz)
                })
            };
            acc.saturating_add(run_bytes)
        })
    }
}

/// Payload byte boundary descriptor for an `mdat` box within a media segment slice.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Fmp4MdatRange {
    /// Start byte offset of the `mdat` box header relative to the segment slice.
    pub box_offset: usize,
    /// Start byte offset of the `mdat` payload relative to the segment slice.
    pub payload_offset: usize,
    /// Length of the `mdat` payload in bytes.
    pub payload_len: usize,
}

/// Parsed `moof` movie fragment header.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Fmp4MovieFragment {
    /// Start byte offset of the `moof` box relative to the segment slice.
    pub moof_offset: usize,
    /// Fragment sequence number from `mfhd`.
    pub sequence_number: u32,
    /// Track fragments (`traf`) inside this `moof`.
    pub tracks: Vec<Fmp4TrackFragment>,
}

/// Parsed media segment containing one or more `moof` and `mdat` boxes.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Fmp4MediaSegment {
    /// Parsed `moof` fragments in stream order.
    pub fragments: Vec<Fmp4MovieFragment>,
    /// Payload boundary descriptors for all `mdat` boxes in stream order.
    pub mdats: Vec<Fmp4MdatRange>,
}

/// Contiguous buffered media time range in seconds.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Fmp4BufferedRange {
    /// Inclusive start timestamp in seconds.
    pub start_secs: f64,
    /// Exclusive end timestamp in seconds.
    pub end_secs: f64,
}

/// Summary of tracks discovered in an initialized [`Fmp4SegmentBuffer`].
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Fmp4TrackSummary {
    /// Movie-level timescale from `mvhd` (`0` if omitted).
    pub movie_timescale: u32,
    /// All video tracks (`vide`).
    pub video_tracks: Vec<Fmp4TrackInfo>,
    /// All audio tracks (`soun`).
    pub audio_tracks: Vec<Fmp4TrackInfo>,
    /// Total track count (including non-A/V tracks).
    pub total_tracks: usize,
}

/// Lightweight parsed ISO BMFF box header and payload slice.
struct BoxSlice<'a> {
    box_type: FourCc,
    box_offset: usize,
    header_size: usize,
    payload: &'a [u8],
    total_size: usize,
}

struct ParseBudget {
    boxes_seen: usize,
    max_boxes: usize,
    max_depth: usize,
}

impl ParseBudget {
    const fn new(limits: &Fmp4Limits) -> Self {
        Self {
            boxes_seen: 0,
            max_boxes: limits.max_boxes_per_segment,
            max_depth: limits.max_box_depth,
        }
    }

    fn enter_depth(&self, depth: usize) -> Result<(), MediaError> {
        if depth > self.max_depth {
            return Err(MediaError::LimitExceeded {
                resource: "fmp4_box_depth",
                actual: depth,
                limit: self.max_depth,
            });
        }
        Ok(())
    }

    fn count_box(&mut self) -> Result<(), MediaError> {
        self.boxes_seen = self.boxes_seen.checked_add(1).ok_or(MediaError::LimitExceeded {
            resource: "fmp4_box_count",
            actual: usize::MAX,
            limit: self.max_boxes,
        })?;
        if self.boxes_seen > self.max_boxes {
            return Err(MediaError::LimitExceeded {
                resource: "fmp4_box_count",
                actual: self.boxes_seen,
                limit: self.max_boxes,
            });
        }
        Ok(())
    }
}

fn read_u16_be(bytes: &[u8], offset: usize) -> Result<u16, MediaError> {
    let end = offset
        .checked_add(2)
        .ok_or_else(|| MediaError::InvalidMessage(String::from("fMP4 offset overflow")))?;
    let slice = bytes
        .get(offset..end)
        .ok_or_else(|| MediaError::InvalidMessage(String::from("truncated fMP4 u16")))?;
    let arr: [u8; 2] = slice
        .try_into()
        .map_err(|_| MediaError::InvalidMessage(String::from("truncated fMP4 u16")))?;
    Ok(u16::from_be_bytes(arr))
}

fn read_u32_be(bytes: &[u8], offset: usize) -> Result<u32, MediaError> {
    let end = offset
        .checked_add(4)
        .ok_or_else(|| MediaError::InvalidMessage(String::from("fMP4 offset overflow")))?;
    let slice = bytes
        .get(offset..end)
        .ok_or_else(|| MediaError::InvalidMessage(String::from("truncated fMP4 u32")))?;
    let arr: [u8; 4] = slice
        .try_into()
        .map_err(|_| MediaError::InvalidMessage(String::from("truncated fMP4 u32")))?;
    Ok(u32::from_be_bytes(arr))
}

fn read_i32_be(bytes: &[u8], offset: usize) -> Result<i32, MediaError> {
    Ok(i32::from_be_bytes(read_u32_be(bytes, offset)?.to_be_bytes()))
}

fn read_u64_be(bytes: &[u8], offset: usize) -> Result<u64, MediaError> {
    let end = offset
        .checked_add(8)
        .ok_or_else(|| MediaError::InvalidMessage(String::from("fMP4 offset overflow")))?;
    let slice = bytes
        .get(offset..end)
        .ok_or_else(|| MediaError::InvalidMessage(String::from("truncated fMP4 u64")))?;
    let arr: [u8; 8] = slice
        .try_into()
        .map_err(|_| MediaError::InvalidMessage(String::from("truncated fMP4 u64")))?;
    Ok(u64::from_be_bytes(arr))
}

fn read_fourcc(bytes: &[u8], offset: usize) -> Result<FourCc, MediaError> {
    let end = offset
        .checked_add(4)
        .ok_or_else(|| MediaError::InvalidMessage(String::from("fMP4 offset overflow")))?;
    let slice = bytes
        .get(offset..end)
        .ok_or_else(|| MediaError::InvalidMessage(String::from("truncated fMP4 FourCC")))?;
    let arr: [u8; 4] = slice
        .try_into()
        .map_err(|_| MediaError::InvalidMessage(String::from("truncated fMP4 FourCC")))?;
    Ok(FourCc(arr))
}

fn read_fullbox_header(payload: &[u8]) -> Result<(u8, u32, &[u8]), MediaError> {
    let vf = read_u32_be(payload, 0)?;
    let version = (vf >> 24) as u8;
    let flags = vf & 0x00FF_FFFF;
    let body = payload
        .get(4..)
        .ok_or_else(|| MediaError::InvalidMessage(String::from("truncated fMP4 FullBox header")))?;
    Ok((version, flags, body))
}

/// Reads the next box header inside `container` starting at `cursor`.
///
/// Guarantees `box_slice.total_size >= box_slice.header_size >= 8` so iteration strictly
/// advances and can never loop infinitely on zero-size or crafted headers.
fn next_box<'a>(
    container: &'a [u8],
    cursor: usize,
    base_offset: usize,
    budget: &mut ParseBudget,
) -> Result<BoxSlice<'a>, MediaError> {
    budget.count_box()?;
    let rem = container.len().checked_sub(cursor).ok_or_else(|| {
        MediaError::InvalidMessage(String::from("fMP4 cursor exceeded container length"))
    })?;
    if rem < 8 {
        return Err(MediaError::InvalidMessage(String::from(
            "truncated fMP4 box header",
        )));
    }
    let size32 = read_u32_be(container, cursor)?;
    let box_type = read_fourcc(container, cursor + 4)?;
    let (header_size, total_size) = match size32 {
        0 => (8_usize, rem),
        1 => {
            if rem < 16 {
                return Err(MediaError::InvalidMessage(String::from(
                    "truncated fMP4 extended largesize header",
                )));
            }
            let large = read_u64_be(container, cursor + 8)?;
            if large < 16 {
                return Err(MediaError::InvalidMessage(String::from(
                    "invalid fMP4 extended largesize < 16",
                )));
            }
            let total = usize::try_from(large).map_err(|_| {
                MediaError::InvalidMessage(String::from("fMP4 extended box size overflows usize"))
            })?;
            (16_usize, total)
        }
        s if s < 8 => {
            return Err(MediaError::InvalidMessage(format!(
                "invalid fMP4 box size {s} for '{box_type}'"
            )));
        }
        s => (8_usize, s as usize),
    };
    if total_size < header_size {
        return Err(MediaError::InvalidMessage(String::from(
            "fMP4 box size smaller than header size",
        )));
    }
    let box_end = cursor
        .checked_add(total_size)
        .ok_or_else(|| MediaError::InvalidMessage(String::from("fMP4 box end overflow")))?;
    if box_end > container.len() {
        return Err(MediaError::InvalidMessage(format!(
            "truncated fMP4 box '{box_type}': needs {total_size} bytes, only {rem} available"
        )));
    }
    let payload_start = cursor
        .checked_add(header_size)
        .ok_or_else(|| MediaError::InvalidMessage(String::from("fMP4 payload offset overflow")))?;
    let payload = container
        .get(payload_start..box_end)
        .ok_or_else(|| MediaError::InvalidMessage(String::from("fMP4 payload slice invalid")))?;
    let box_offset = base_offset
        .checked_add(cursor)
        .ok_or_else(|| MediaError::InvalidMessage(String::from("fMP4 box offset overflow")))?;

    Ok(BoxSlice {
        box_type,
        box_offset,
        header_size,
        payload,
        total_size,
    })
}

fn check_segment_len(data: &[u8], limits: &Fmp4Limits) -> Result<(), MediaError> {
    if data.is_empty() {
        return Err(MediaError::InvalidMessage(String::from(
            "empty fMP4 segment",
        )));
    }
    if data.len() > limits.max_segment_bytes {
        return Err(MediaError::LimitExceeded {
            resource: "fmp4_segment_bytes",
            actual: data.len(),
            limit: limits.max_segment_bytes,
        });
    }
    Ok(())
}

fn parse_ftyp(payload: &[u8], limits: &Fmp4Limits) -> Result<Fmp4FileType, MediaError> {
    let major_brand = read_fourcc(payload, 0)?;
    let minor_version = read_u32_be(payload, 4)?;
    let rem = payload.len().saturating_sub(8);
    let brand_count = rem / 4;
    if brand_count > limits.max_compatible_brands {
        return Err(MediaError::LimitExceeded {
            resource: "fmp4_compatible_brands",
            actual: brand_count,
            limit: limits.max_compatible_brands,
        });
    }
    let mut compatible_brands = Vec::with_capacity(brand_count);
    for idx in 0..brand_count {
        let off = 8 + idx * 4;
        compatible_brands.push(read_fourcc(payload, off)?);
    }
    Ok(Fmp4FileType {
        major_brand,
        minor_version,
        compatible_brands,
    })
}

fn parse_mvhd(payload: &[u8]) -> Result<(u32, u64), MediaError> {
    let (version, _flags, body) = read_fullbox_header(payload)?;
    match version {
        0 => {
            let timescale = read_u32_be(body, 8)?;
            let duration = u64::from(read_u32_be(body, 12)?);
            Ok((timescale, duration))
        }
        1 => {
            let timescale = read_u32_be(body, 16)?;
            let duration = read_u64_be(body, 20)?;
            Ok((timescale, duration))
        }
        other => Err(MediaError::InvalidMessage(format!(
            "unsupported mvhd version {other}"
        ))),
    }
}

fn parse_tkhd(payload: &[u8]) -> Result<(u32, u32, u32), MediaError> {
    let (version, _flags, body) = read_fullbox_header(payload)?;
    let (track_id, matrix_end) = match version {
        0 => (read_u32_be(body, 8)?, 20_usize + 52),
        1 => (read_u32_be(body, 16)?, 32_usize + 52),
        other => {
            return Err(MediaError::InvalidMessage(format!(
                "unsupported tkhd version {other}"
            )));
        }
    };
    let width_fixed = read_u32_be(body, matrix_end)?;
    let height_fixed = read_u32_be(body, matrix_end + 4)?;
    Ok((track_id, width_fixed >> 16, height_fixed >> 16))
}

fn parse_mdhd(payload: &[u8]) -> Result<(u32, u64), MediaError> {
    let (version, _flags, body) = read_fullbox_header(payload)?;
    match version {
        0 => {
            let timescale = read_u32_be(body, 8)?;
            let duration = u64::from(read_u32_be(body, 12)?);
            Ok((timescale, duration))
        }
        1 => {
            let timescale = read_u32_be(body, 16)?;
            let duration = read_u64_be(body, 20)?;
            Ok((timescale, duration))
        }
        other => Err(MediaError::InvalidMessage(format!(
            "unsupported mdhd version {other}"
        ))),
    }
}

fn parse_hdlr(payload: &[u8]) -> Result<Fmp4TrackKind, MediaError> {
    let (_version, _flags, body) = read_fullbox_header(payload)?;
    let handler = read_fourcc(body, 4)?;
    Ok(match &handler.0 {
        b"vide" => Fmp4TrackKind::Video,
        b"soun" => Fmp4TrackKind::Audio,
        _ => Fmp4TrackKind::Other(handler),
    })
}

struct StsdEntryInfo {
    codec: Option<FourCc>,
    width: u32,
    height: u32,
    sample_rate: Option<u32>,
    channels: Option<u16>,
}

fn parse_stsd(
    payload: &[u8],
    kind: Fmp4TrackKind,
    budget: &mut ParseBudget,
) -> Result<StsdEntryInfo, MediaError> {
    let (_version, _flags, body) = read_fullbox_header(payload)?;
    let entry_count = read_u32_be(body, 0)?;
    if entry_count == 0 {
        return Ok(StsdEntryInfo {
            codec: None,
            width: 0,
            height: 0,
            sample_rate: None,
            channels: None,
        });
    }
    let entries = body
        .get(4..)
        .ok_or_else(|| MediaError::InvalidMessage(String::from("truncated stsd entries")))?;
    let entry = next_box(entries, 0, 0, budget)?;
    let mut info = StsdEntryInfo {
        codec: Some(entry.box_type),
        width: 0,
        height: 0,
        sample_rate: None,
        channels: None,
    };
    match kind {
        Fmp4TrackKind::Video => {
            // VisualSampleEntry: 6 reserved + 2 data_ref_idx + 16 pre_defined/reserved + 2 width + 2 height
            if entry.payload.len() >= 28 {
                info.width = u32::from(read_u16_be(entry.payload, 24)?);
                info.height = u32::from(read_u16_be(entry.payload, 26)?);
            }
        }
        Fmp4TrackKind::Audio => {
            // AudioSampleEntry: 6 reserved + 2 data_ref_idx + 8 reserved + 2 channels + 2 sample_size + 4 reserved + 4 sample_rate(16.16)
            if entry.payload.len() >= 28 {
                info.channels = Some(read_u16_be(entry.payload, 16)?);
                let rate_fixed = read_u32_be(entry.payload, 24)?;
                info.sample_rate = Some(rate_fixed >> 16);
            }
        }
        Fmp4TrackKind::Other(_) => {}
    }
    Ok(info)
}

fn parse_stbl(
    payload: &[u8],
    kind: Fmp4TrackKind,
    depth: usize,
    budget: &mut ParseBudget,
) -> Result<Option<StsdEntryInfo>, MediaError> {
    budget.enter_depth(depth)?;
    let mut cursor = 0_usize;
    let mut out = None;
    while cursor < payload.len() {
        let b = next_box(payload, cursor, 0, budget)?;
        if &b.box_type.0 == b"stsd" {
            out = Some(parse_stsd(b.payload, kind, budget)?);
        }
        cursor = cursor
            .checked_add(b.total_size)
            .ok_or_else(|| MediaError::InvalidMessage(String::from("fMP4 cursor overflow")))?;
    }
    Ok(out)
}

fn parse_minf(
    payload: &[u8],
    kind: Fmp4TrackKind,
    depth: usize,
    budget: &mut ParseBudget,
) -> Result<Option<StsdEntryInfo>, MediaError> {
    budget.enter_depth(depth)?;
    let mut cursor = 0_usize;
    let mut out = None;
    while cursor < payload.len() {
        let b = next_box(payload, cursor, 0, budget)?;
        if &b.box_type.0 == b"stbl" {
            out = parse_stbl(b.payload, kind, depth + 1, budget)?;
        }
        cursor = cursor
            .checked_add(b.total_size)
            .ok_or_else(|| MediaError::InvalidMessage(String::from("fMP4 cursor overflow")))?;
    }
    Ok(out)
}

struct MdiaInfo {
    timescale: u32,
    duration: u64,
    kind: Fmp4TrackKind,
    minf_bytes: Option<usize>,
    minf_len: usize,
}

fn parse_mdia(
    payload: &[u8],
    depth: usize,
    budget: &mut ParseBudget,
) -> Result<(MdiaInfo, Option<StsdEntryInfo>), MediaError> {
    budget.enter_depth(depth)?;
    let mut info = MdiaInfo {
        timescale: 0,
        duration: 0,
        kind: Fmp4TrackKind::Other(FourCc(*b"unkn")),
        minf_bytes: None,
        minf_len: 0,
    };
    let mut cursor = 0_usize;
    while cursor < payload.len() {
        let b = next_box(payload, cursor, 0, budget)?;
        match &b.box_type.0 {
            b"mdhd" => {
                let (ts, dur) = parse_mdhd(b.payload)?;
                info.timescale = ts;
                info.duration = dur;
            }
            b"hdlr" => {
                info.kind = parse_hdlr(b.payload)?;
            }
            b"minf" => {
                info.minf_bytes = Some(cursor + b.header_size);
                info.minf_len = b.payload.len();
            }
            _ => {}
        }
        cursor = cursor
            .checked_add(b.total_size)
            .ok_or_else(|| MediaError::InvalidMessage(String::from("fMP4 cursor overflow")))?;
    }
    let stsd = if let Some(minf_start) = info.minf_bytes {
        let minf_end = minf_start
            .checked_add(info.minf_len)
            .ok_or_else(|| MediaError::InvalidMessage(String::from("fMP4 minf end overflow")))?;
        if let Some(minf_slice) = payload.get(minf_start..minf_end) {
            parse_minf(minf_slice, info.kind, depth + 1, budget)?
        } else {
            None
        }
    } else {
        None
    };
    Ok((info, stsd))
}

fn parse_trak(
    payload: &[u8],
    depth: usize,
    limits: &Fmp4Limits,
    budget: &mut ParseBudget,
) -> Result<Fmp4TrackInfo, MediaError> {
    budget.enter_depth(depth)?;
    let mut track_id = 0_u32;
    let mut width = 0_u32;
    let mut height = 0_u32;
    let mut mdia_res = None;
    let mut cursor = 0_usize;
    while cursor < payload.len() {
        let b = next_box(payload, cursor, 0, budget)?;
        match &b.box_type.0 {
            b"tkhd" => {
                let (id, w, h) = parse_tkhd(b.payload)?;
                track_id = id;
                width = w;
                height = h;
            }
            b"mdia" => {
                mdia_res = Some(parse_mdia(b.payload, depth + 1, budget)?);
            }
            _ => {}
        }
        cursor = cursor
            .checked_add(b.total_size)
            .ok_or_else(|| MediaError::InvalidMessage(String::from("fMP4 cursor overflow")))?;
    }
    let (mdia, stsd) = mdia_res
        .ok_or_else(|| MediaError::InvalidMessage(String::from("fMP4 trak missing mdia box")))?;
    let (codec, stsd_w, stsd_h, sample_rate, channels) = if let Some(s) = stsd {
        (s.codec, s.width, s.height, s.sample_rate, s.channels)
    } else {
        (None, 0, 0, None, None)
    };
    let final_w = if width > 0 { width } else { stsd_w };
    let final_h = if height > 0 { height } else { stsd_h };
    if mdia.kind == Fmp4TrackKind::Video
        && (final_w > limits.max_video_width || final_h > limits.max_video_height)
    {
        return Err(MediaError::LimitExceeded {
            resource: if final_w > limits.max_video_width {
                "fmp4_video_width"
            } else {
                "fmp4_video_height"
            },
            actual: if final_w > limits.max_video_width {
                final_w as usize
            } else {
                final_h as usize
            },
            limit: if final_w > limits.max_video_width {
                limits.max_video_width as usize
            } else {
                limits.max_video_height as usize
            },
        });
    }
    Ok(Fmp4TrackInfo {
        track_id,
        kind: mdia.kind,
        timescale: mdia.timescale,
        duration: mdia.duration,
        width: final_w,
        height: final_h,
        codec,
        sample_rate,
        channels,
    })
}

fn validate_nested_boxes(
    payload: &[u8],
    depth: usize,
    budget: &mut ParseBudget,
) -> Result<(), MediaError> {
    budget.enter_depth(depth)?;
    let mut cursor = 0_usize;
    while cursor < payload.len() {
        let b = next_box(payload, cursor, 0, budget)?;
        if matches!(
            &b.box_type.0,
            b"moov" | b"trak" | b"mdia" | b"minf" | b"stbl" | b"mvex" | b"moof" | b"traf" | b"udta"
        ) {
            validate_nested_boxes(b.payload, depth + 1, budget)?;
        }
        cursor = cursor
            .checked_add(b.total_size)
            .ok_or_else(|| MediaError::InvalidMessage(String::from("fMP4 cursor overflow")))?;
    }
    Ok(())
}

/// Parses an ISO BMFF fMP4 initialization segment (`ftyp` + `moov`).
///
/// # Errors
///
/// Returns [`MediaError::LimitExceeded`] if segment size, box depth, box count, brand count,
/// track count, or video dimensions violate `limits`, or [`MediaError::InvalidMessage`] if
/// the input is empty, truncated, or missing a valid `moov` with at least one track.
pub fn parse_init_segment(data: &[u8], limits: &Fmp4Limits) -> Result<Fmp4InitSegment, MediaError> {
    check_segment_len(data, limits)?;
    let mut budget = ParseBudget::new(limits);
    budget.enter_depth(0)?;

    let mut ftyp = None;
    let mut movie_timescale = 0_u32;
    let mut movie_duration = 0_u64;
    let mut tracks = Vec::new();
    let mut saw_moov = false;

    let mut cursor = 0_usize;
    while cursor < data.len() {
        let b = next_box(data, cursor, 0, &mut budget)?;
        match &b.box_type.0 {
            b"ftyp" => {
                ftyp = Some(parse_ftyp(b.payload, limits)?);
            }
            b"moov" => {
                saw_moov = true;
                budget.enter_depth(1)?;
                let mut m_cursor = 0_usize;
                while m_cursor < b.payload.len() {
                    let mb = next_box(b.payload, m_cursor, b.box_offset + b.header_size, &mut budget)?;
                    match &mb.box_type.0 {
                        b"mvhd" => {
                            let (ts, dur) = parse_mvhd(mb.payload)?;
                            movie_timescale = ts;
                            movie_duration = dur;
                        }
                        b"trak" => {
                            if tracks.len() >= limits.max_tracks {
                                return Err(MediaError::LimitExceeded {
                                    resource: "fmp4_tracks",
                                    actual: tracks.len() + 1,
                                    limit: limits.max_tracks,
                                });
                            }
                            tracks.push(parse_trak(mb.payload, 2, limits, &mut budget)?);
                        }
                        b"mvex" | b"udta" => {
                            validate_nested_boxes(mb.payload, 2, &mut budget)?;
                        }
                        _ => {}
                    }
                    m_cursor = m_cursor.checked_add(mb.total_size).ok_or_else(|| {
                        MediaError::InvalidMessage(String::from("fMP4 moov cursor overflow"))
                    })?;
                }
            }
            _ => {}
        }
        cursor = cursor
            .checked_add(b.total_size)
            .ok_or_else(|| MediaError::InvalidMessage(String::from("fMP4 top cursor overflow")))?;
    }

    if !saw_moov {
        return Err(MediaError::InvalidMessage(String::from(
            "fMP4 init segment missing moov box",
        )));
    }
    if tracks.is_empty() {
        return Err(MediaError::InvalidMessage(String::from(
            "fMP4 init segment contains zero tracks",
        )));
    }
    Ok(Fmp4InitSegment {
        ftyp,
        movie_timescale,
        movie_duration,
        tracks,
    })
}

fn parse_mfhd(payload: &[u8]) -> Result<u32, MediaError> {
    let (_version, _flags, body) = read_fullbox_header(payload)?;
    read_u32_be(body, 0)
}

fn parse_tfhd(payload: &[u8]) -> Result<Fmp4TrackFragmentHeader, MediaError> {
    let (_version, flags, body) = read_fullbox_header(payload)?;
    let track_id = read_u32_be(body, 0)?;
    let mut off = 4_usize;
    let base_data_offset = if (flags & TFHD_FLAG_BASE_DATA_OFFSET_PRESENT) != 0 {
        let v = read_u64_be(body, off)?;
        off += 8;
        Some(v)
    } else {
        None
    };
    let sample_description_index = if (flags & TFHD_FLAG_SAMPLE_DESCRIPTION_INDEX_PRESENT) != 0 {
        let v = read_u32_be(body, off)?;
        off += 4;
        Some(v)
    } else {
        None
    };
    let default_sample_duration = if (flags & TFHD_FLAG_DEFAULT_SAMPLE_DURATION_PRESENT) != 0 {
        let v = read_u32_be(body, off)?;
        off += 4;
        Some(v)
    } else {
        None
    };
    let default_sample_size = if (flags & TFHD_FLAG_DEFAULT_SAMPLE_SIZE_PRESENT) != 0 {
        let v = read_u32_be(body, off)?;
        off += 4;
        Some(v)
    } else {
        None
    };
    let default_sample_flags = if (flags & TFHD_FLAG_DEFAULT_SAMPLE_FLAGS_PRESENT) != 0 {
        let v = read_u32_be(body, off)?;
        Some(v)
    } else {
        None
    };
    Ok(Fmp4TrackFragmentHeader {
        track_id,
        flags,
        base_data_offset,
        sample_description_index,
        default_sample_duration,
        default_sample_size,
        default_sample_flags,
        default_base_is_moof: (flags & TFHD_FLAG_DEFAULT_BASE_IS_MOOF) != 0,
    })
}

fn parse_tfdt(payload: &[u8]) -> Result<(u8, u64), MediaError> {
    let (version, _flags, body) = read_fullbox_header(payload)?;
    match version {
        0 => Ok((0, u64::from(read_u32_be(body, 0)?))),
        1 => Ok((1, read_u64_be(body, 0)?)),
        other => Err(MediaError::InvalidMessage(format!(
            "unsupported tfdt version {other}"
        ))),
    }
}

fn parse_trun(payload: &[u8], limits: &Fmp4Limits) -> Result<Fmp4TrackRun, MediaError> {
    let (version, flags, body) = read_fullbox_header(payload)?;
    let sample_count = read_u32_be(body, 0)?;
    if (sample_count as usize) > limits.max_samples_per_trun {
        return Err(MediaError::LimitExceeded {
            resource: "fmp4_trun_samples",
            actual: sample_count as usize,
            limit: limits.max_samples_per_trun,
        });
    }
    let mut off = 4_usize;
    let data_offset = if (flags & TRUN_FLAG_DATA_OFFSET_PRESENT) != 0 {
        let v = read_i32_be(body, off)?;
        off += 4;
        Some(v)
    } else {
        None
    };
    let first_sample_flags = if (flags & TRUN_FLAG_FIRST_SAMPLE_FLAGS_PRESENT) != 0 {
        let v = read_u32_be(body, off)?;
        off += 4;
        Some(v)
    } else {
        None
    };

    let has_dur = (flags & TRUN_FLAG_SAMPLE_DURATION_PRESENT) != 0;
    let has_size = (flags & TRUN_FLAG_SAMPLE_SIZE_PRESENT) != 0;
    let has_flags = (flags & TRUN_FLAG_SAMPLE_FLAGS_PRESENT) != 0;
    let has_cto = (flags & TRUN_FLAG_SAMPLE_CTO_PRESENT) != 0;

    let per_sample_bytes = usize::from(has_dur) * 4
        + usize::from(has_size) * 4
        + usize::from(has_flags) * 4
        + usize::from(has_cto) * 4;

    if per_sample_bytes == 0 {
        return Ok(Fmp4TrackRun {
            version,
            flags,
            sample_count,
            data_offset,
            first_sample_flags,
            samples: Vec::new(),
        });
    }

    let required = (sample_count as usize)
        .checked_mul(per_sample_bytes)
        .and_then(|n| n.checked_add(off))
        .ok_or_else(|| MediaError::InvalidMessage(String::from("fMP4 trun size overflow")))?;
    if required > body.len() {
        return Err(MediaError::InvalidMessage(format!(
            "truncated fMP4 trun: need {required} bytes, have {}",
            body.len()
        )));
    }

    let mut samples = Vec::with_capacity(sample_count as usize);
    for _ in 0..sample_count {
        let duration = if has_dur {
            let v = read_u32_be(body, off)?;
            off += 4;
            Some(v)
        } else {
            None
        };
        let size = if has_size {
            let v = read_u32_be(body, off)?;
            off += 4;
            Some(v)
        } else {
            None
        };
        let sample_flags = if has_flags {
            let v = read_u32_be(body, off)?;
            off += 4;
            Some(v)
        } else {
            None
        };
        let composition_time_offset = if has_cto {
            let v = if version == 0 {
                i64::from(read_u32_be(body, off)?)
            } else {
                i64::from(read_i32_be(body, off)?)
            };
            off += 4;
            Some(v)
        } else {
            None
        };
        samples.push(Fmp4TrunSample {
            duration,
            size,
            flags: sample_flags,
            composition_time_offset,
        });
    }

    Ok(Fmp4TrackRun {
        version,
        flags,
        sample_count,
        data_offset,
        first_sample_flags,
        samples,
    })
}

fn parse_traf(
    payload: &[u8],
    depth: usize,
    limits: &Fmp4Limits,
    budget: &mut ParseBudget,
) -> Result<Fmp4TrackFragment, MediaError> {
    budget.enter_depth(depth)?;
    let mut tfhd = None;
    let mut base_media_decode_time = None;
    let mut tfdt_version = None;
    let mut truns = Vec::new();
    let mut cursor = 0_usize;
    while cursor < payload.len() {
        let b = next_box(payload, cursor, 0, budget)?;
        match &b.box_type.0 {
            b"tfhd" => {
                tfhd = Some(parse_tfhd(b.payload)?);
            }
            b"tfdt" => {
                let (ver, bmdt) = parse_tfdt(b.payload)?;
                tfdt_version = Some(ver);
                base_media_decode_time = Some(bmdt);
            }
            b"trun" => {
                truns.push(parse_trun(b.payload, limits)?);
            }
            _ => {}
        }
        cursor = cursor
            .checked_add(b.total_size)
            .ok_or_else(|| MediaError::InvalidMessage(String::from("fMP4 traf cursor overflow")))?;
    }
    let tfhd = tfhd
        .ok_or_else(|| MediaError::InvalidMessage(String::from("fMP4 traf missing tfhd box")))?;
    Ok(Fmp4TrackFragment {
        tfhd,
        base_media_decode_time,
        tfdt_version,
        truns,
    })
}

/// Parses an ISO BMFF fMP4 media segment (`moof` + `mdat` boxes).
///
/// # Errors
///
/// Returns [`MediaError::LimitExceeded`] if segment size, box depth, box count, or `trun`
/// sample count violate `limits`, or [`MediaError::InvalidMessage`] if the input is empty,
/// truncated, or missing a valid `moof`/`mfhd`/`tfhd`.
pub fn parse_media_segment(
    data: &[u8],
    limits: &Fmp4Limits,
) -> Result<Fmp4MediaSegment, MediaError> {
    check_segment_len(data, limits)?;
    let mut budget = ParseBudget::new(limits);
    budget.enter_depth(0)?;

    let mut fragments = Vec::new();
    let mut mdats = Vec::new();
    let mut cursor = 0_usize;

    while cursor < data.len() {
        let b = next_box(data, cursor, 0, &mut budget)?;
        match &b.box_type.0 {
            b"moof" => {
                budget.enter_depth(1)?;
                let mut sequence_number = 0_u32;
                let mut saw_mfhd = false;
                let mut tracks = Vec::new();
                let mut m_cursor = 0_usize;
                while m_cursor < b.payload.len() {
                    let mb =
                        next_box(b.payload, m_cursor, b.box_offset + b.header_size, &mut budget)?;
                    match &mb.box_type.0 {
                        b"mfhd" => {
                            sequence_number = parse_mfhd(mb.payload)?;
                            saw_mfhd = true;
                        }
                        b"traf" => {
                            tracks.push(parse_traf(mb.payload, 2, limits, &mut budget)?);
                        }
                        _ => {}
                    }
                    m_cursor = m_cursor.checked_add(mb.total_size).ok_or_else(|| {
                        MediaError::InvalidMessage(String::from("fMP4 moof cursor overflow"))
                    })?;
                }
                if !saw_mfhd {
                    return Err(MediaError::InvalidMessage(String::from(
                        "fMP4 moof missing mfhd box",
                    )));
                }
                fragments.push(Fmp4MovieFragment {
                    moof_offset: b.box_offset,
                    sequence_number,
                    tracks,
                });
            }
            b"mdat" => {
                let payload_offset = b.box_offset.checked_add(b.header_size).ok_or_else(|| {
                    MediaError::InvalidMessage(String::from("fMP4 mdat offset overflow"))
                })?;
                mdats.push(Fmp4MdatRange {
                    box_offset: b.box_offset,
                    payload_offset,
                    payload_len: b.payload.len(),
                });
            }
            _ => {}
        }
        cursor = cursor
            .checked_add(b.total_size)
            .ok_or_else(|| MediaError::InvalidMessage(String::from("fMP4 top cursor overflow")))?;
    }

    if fragments.is_empty() {
        return Err(MediaError::InvalidMessage(String::from(
            "fMP4 media segment missing moof box",
        )));
    }
    Ok(Fmp4MediaSegment { fragments, mdats })
}

/// Bounded append-only segment buffer for ISO BMFF fragmented MP4 streams.
pub struct Fmp4SegmentBuffer {
    limits: Fmp4Limits,
    init: Option<Fmp4InitSegment>,
    init_bytes: Option<Vec<u8>>,
    segments: VecDeque<Vec<u8>>,
    buffered_bytes: usize,
    ranges: Vec<Fmp4BufferedRange>,
}

impl Fmp4SegmentBuffer {
    /// Creates an empty buffer enforcing `limits`.
    pub fn new(limits: Fmp4Limits) -> Self {
        Self {
            limits,
            init: None,
            init_bytes: None,
            segments: VecDeque::new(),
            buffered_bytes: 0,
            ranges: Vec::new(),
        }
    }

    /// Creates an empty buffer deriving bounds from [`MediaLimits`].
    pub fn with_media_limits(limits: &MediaLimits) -> Self {
        Self::new(Fmp4Limits::from_media_limits(limits))
    }

    /// Active resource bounds enforced by this buffer.
    pub const fn limits(&self) -> &Fmp4Limits {
        &self.limits
    }

    /// Validates, parses, and stores an initialization segment (`ftyp` + `moov`).
    ///
    /// Replaces any prior init segment and clears previously buffered media segments so tracks
    /// and byte budgets remain consistent.
    ///
    /// # Errors
    ///
    /// Returns [`MediaError`] if parsing fails or the segment exceeds buffer limits.
    pub fn append_init(&mut self, data: &[u8]) -> Result<Fmp4InitSegment, MediaError> {
        let parsed = parse_init_segment(data, &self.limits)?;
        if data.len() > self.limits.max_buffer_bytes {
            return Err(MediaError::LimitExceeded {
                resource: "fmp4_buffer_bytes",
                actual: data.len(),
                limit: self.limits.max_buffer_bytes,
            });
        }
        self.segments.clear();
        self.ranges.clear();
        self.init_bytes = Some(data.to_vec());
        self.buffered_bytes = data.len();
        self.init = Some(parsed.clone());
        Ok(parsed)
    }

    /// Validates, parses, and appends a media segment (`moof` + `mdat`) to the bounded FIFO queue.
    ///
    /// # Errors
    ///
    /// Returns [`MediaError`] if uninitialized, segment count or byte budget is exceeded, or
    /// the media segment fails validation.
    pub fn append_segment(&mut self, data: &[u8]) -> Result<Fmp4MediaSegment, MediaError> {
        let Some(ref init) = self.init else {
            return Err(MediaError::InvalidMessage(String::from(
                "cannot append fMP4 media segment before init segment",
            )));
        };
        if self.segments.len() >= self.limits.max_queued_segments {
            return Err(MediaError::LimitExceeded {
                resource: "fmp4_queued_segments",
                actual: self.segments.len() + 1,
                limit: self.limits.max_queued_segments,
            });
        }
        let next_bytes = self
            .buffered_bytes
            .checked_add(data.len())
            .ok_or(MediaError::LimitExceeded {
                resource: "fmp4_buffer_bytes",
                actual: usize::MAX,
                limit: self.limits.max_buffer_bytes,
            })?;
        if next_bytes > self.limits.max_buffer_bytes {
            return Err(MediaError::LimitExceeded {
                resource: "fmp4_buffer_bytes",
                actual: next_bytes,
                limit: self.limits.max_buffer_bytes,
            });
        }

        let parsed = parse_media_segment(data, &self.limits)?;

        for frag in &parsed.fragments {
            for traf in &frag.tracks {
                let Some(start_ticks) = traf.base_media_decode_time else {
                    continue;
                };
                let timescale = init
                    .tracks
                    .iter()
                    .find(|t| t.track_id == traf.tfhd.track_id)
                    .map(|t| t.timescale)
                    .filter(|&ts| ts > 0)
                    .unwrap_or(init.movie_timescale);
                if timescale == 0 {
                    continue;
                }
                let start_secs = (start_ticks as f64) / f64::from(timescale);
                let dur_ticks = traf.total_duration_ticks();
                let end_secs = start_secs + (dur_ticks as f64) / f64::from(timescale);
                if start_secs.is_finite() && end_secs.is_finite() && end_secs >= start_secs {
                    merge_range(&mut self.ranges, Fmp4BufferedRange { start_secs, end_secs });
                }
            }
        }

        self.segments.push_back(data.to_vec());
        self.buffered_bytes = next_bytes;
        Ok(parsed)
    }

    /// Returns a compact summary of the initialized tracks, or `None` if uninitialized.
    pub fn track_summary(&self) -> Option<Fmp4TrackSummary> {
        let init = self.init.as_ref()?;
        let mut video_tracks = Vec::new();
        let mut audio_tracks = Vec::new();
        for t in &init.tracks {
            match t.kind {
                Fmp4TrackKind::Video => video_tracks.push(t.clone()),
                Fmp4TrackKind::Audio => audio_tracks.push(t.clone()),
                Fmp4TrackKind::Other(_) => {}
            }
        }
        Some(Fmp4TrackSummary {
            movie_timescale: init.movie_timescale,
            video_tracks,
            audio_tracks,
            total_tracks: init.tracks.len(),
        })
    }

    /// Returns `true` if a valid initialization segment has been appended.
    pub const fn has_init(&self) -> bool {
        self.init.is_some()
    }

    /// Returns the raw initialization segment bytes, if initialized.
    pub fn init_bytes(&self) -> Option<&[u8]> {
        self.init_bytes.as_deref()
    }

    /// Returns merged contiguous buffered time ranges in seconds.
    pub fn buffered_ranges(&self) -> Vec<Fmp4BufferedRange> {
        self.ranges.clone()
    }

    /// Total bytes retained (init segment + queued media segments).
    pub const fn buffered_bytes(&self) -> usize {
        self.buffered_bytes
    }

    /// Number of media segments currently queued awaiting consumption.
    pub fn queued_segment_count(&self) -> usize {
        self.segments.len()
    }

    /// Pops and returns the oldest queued media segment bytes (does not remove init segment).
    pub fn next_ready_bytes(&mut self) -> Option<Vec<u8>> {
        let seg = self.segments.pop_front()?;
        self.buffered_bytes = self.buffered_bytes.saturating_sub(seg.len());
        Some(seg)
    }

    /// Borrows the oldest queued media segment bytes without removing it.
    pub fn peek_ready_bytes(&self) -> Option<&[u8]> {
        self.segments.front().map(Vec::as_slice)
    }

    /// Drops all queued media segments and buffered time ranges while keeping the init segment.
    pub fn reset(&mut self) {
        self.segments.clear();
        self.ranges.clear();
        self.buffered_bytes = self.init_bytes.as_ref().map_or(0, Vec::len);
    }

    /// Releases the init segment, all queued media segments, and buffered time ranges.
    pub fn clear(&mut self) {
        self.init = None;
        self.init_bytes = None;
        self.segments.clear();
        self.ranges.clear();
        self.buffered_bytes = 0;
    }
}

fn merge_range(ranges: &mut Vec<Fmp4BufferedRange>, new_range: Fmp4BufferedRange) {
    ranges.push(new_range);
    ranges.sort_by(|a, b| a.start_secs.total_cmp(&b.start_secs));
    let mut merged: Vec<Fmp4BufferedRange> = Vec::with_capacity(ranges.len());
    for r in ranges.drain(..) {
        if let Some(last) = merged.last_mut() {
            if r.start_secs <= last.end_secs + RANGE_MERGE_EPSILON_SECS {
                if r.end_secs > last.end_secs {
                    last.end_secs = r.end_secs;
                }
                continue;
            }
        }
        merged.push(r);
    }
    *ranges = merged;
}

#[cfg(test)]
mod tests {
    use super::*;

    fn mk_box(tag: &[u8; 4], payload: &[u8]) -> Vec<u8> {
        let total = 8_u32
            .checked_add(u32::try_from(payload.len()).expect("test box fits u32"))
            .expect("test box size");
        let mut out = Vec::with_capacity(total as usize);
        out.extend_from_slice(&total.to_be_bytes());
        out.extend_from_slice(tag);
        out.extend_from_slice(payload);
        out
    }

    fn mk_fullbox(tag: &[u8; 4], version: u8, flags: u32, body: &[u8]) -> Vec<u8> {
        let vf = (u32::from(version) << 24) | (flags & 0x00FF_FFFF);
        let mut payload = Vec::with_capacity(4 + body.len());
        payload.extend_from_slice(&vf.to_be_bytes());
        payload.extend_from_slice(body);
        mk_box(tag, &payload)
    }

    fn mk_ftyp() -> Vec<u8> {
        let mut p = Vec::new();
        p.extend_from_slice(b"iso5");
        p.extend_from_slice(&512_u32.to_be_bytes());
        p.extend_from_slice(b"iso5");
        p.extend_from_slice(b"iso6");
        p.extend_from_slice(b"mp41");
        mk_box(b"ftyp", &p)
    }

    fn mk_mvhd_v0(timescale: u32, duration: u32) -> Vec<u8> {
        let mut b = vec![0_u8; 16];
        b[8..12].copy_from_slice(&timescale.to_be_bytes());
        b[12..16].copy_from_slice(&duration.to_be_bytes());
        mk_fullbox(b"mvhd", 0, 0, &b)
    }

    fn mk_tkhd_v0(track_id: u32, width: u32, height: u32) -> Vec<u8> {
        let mut b = vec![0_u8; 80];
        b[8..12].copy_from_slice(&track_id.to_be_bytes());
        b[72..76].copy_from_slice(&(width << 16).to_be_bytes());
        b[76..80].copy_from_slice(&(height << 16).to_be_bytes());
        mk_fullbox(b"tkhd", 0, 3, &b)
    }

    fn mk_mdhd_v0(timescale: u32, duration: u32) -> Vec<u8> {
        let mut b = vec![0_u8; 16];
        b[8..12].copy_from_slice(&timescale.to_be_bytes());
        b[12..16].copy_from_slice(&duration.to_be_bytes());
        mk_fullbox(b"mdhd", 0, 0, &b)
    }

    fn mk_hdlr(handler: &[u8; 4]) -> Vec<u8> {
        let mut b = vec![0_u8; 12];
        b[4..8].copy_from_slice(handler);
        mk_fullbox(b"hdlr", 0, 0, &b)
    }

    fn mk_video_stsd(codec: &[u8; 4], width: u16, height: u16) -> Vec<u8> {
        let mut entry_payload = vec![0_u8; 32];
        entry_payload[24..26].copy_from_slice(&width.to_be_bytes());
        entry_payload[26..28].copy_from_slice(&height.to_be_bytes());
        let entry = mk_box(codec, &entry_payload);
        let mut body = Vec::with_capacity(4 + entry.len());
        body.extend_from_slice(&1_u32.to_be_bytes());
        body.extend_from_slice(&entry);
        mk_fullbox(b"stsd", 0, 0, &body)
    }

    fn mk_audio_stsd(codec: &[u8; 4], channels: u16, sample_rate: u32) -> Vec<u8> {
        let mut entry_payload = vec![0_u8; 28];
        entry_payload[16..18].copy_from_slice(&channels.to_be_bytes());
        entry_payload[24..28].copy_from_slice(&(sample_rate << 16).to_be_bytes());
        let entry = mk_box(codec, &entry_payload);
        let mut body = Vec::with_capacity(4 + entry.len());
        body.extend_from_slice(&1_u32.to_be_bytes());
        body.extend_from_slice(&entry);
        mk_fullbox(b"stsd", 0, 0, &body)
    }

    fn mk_init_segment(video_codec: &[u8; 4], audio_codec: &[u8; 4]) -> Vec<u8> {
        let v_stbl = mk_box(b"stbl", &mk_video_stsd(video_codec, 1280, 720));
        let v_minf = mk_box(b"minf", &v_stbl);
        let mut v_mdia_p = mk_mdhd_v0(90_000, 0);
        v_mdia_p.extend(mk_hdlr(b"vide"));
        v_mdia_p.extend(v_minf);
        let v_mdia = mk_box(b"mdia", &v_mdia_p);
        let mut v_trak_p = mk_tkhd_v0(1, 1280, 720);
        v_trak_p.extend(v_mdia);
        let v_trak = mk_box(b"trak", &v_trak_p);

        let a_stbl = mk_box(b"stbl", &mk_audio_stsd(audio_codec, 2, 48_000));
        let a_minf = mk_box(b"minf", &a_stbl);
        let mut a_mdia_p = mk_mdhd_v0(48_000, 0);
        a_mdia_p.extend(mk_hdlr(b"soun"));
        a_mdia_p.extend(a_minf);
        let a_mdia = mk_box(b"mdia", &a_mdia_p);
        let mut a_trak_p = mk_tkhd_v0(2, 0, 0);
        a_trak_p.extend(a_mdia);
        let a_trak = mk_box(b"trak", &a_trak_p);

        let mut moov_p = mk_mvhd_v0(1000, 0);
        moov_p.extend(v_trak);
        moov_p.extend(a_trak);
        let moov = mk_box(b"moov", &moov_p);

        let mut init = mk_ftyp();
        init.extend(moov);
        init
    }

    fn mk_media_segment(
        seq: u32,
        track_id: u32,
        tfdt_v1: bool,
        bmdt: u64,
        samples: &[(u32, u32, u32, i32)],
        mdat_payload: &[u8],
    ) -> Vec<u8> {
        let mfhd = mk_fullbox(b"mfhd", 0, 0, &seq.to_be_bytes());
        let tfhd = mk_fullbox(
            b"tfhd",
            0,
            TFHD_FLAG_DEFAULT_BASE_IS_MOOF,
            &track_id.to_be_bytes(),
        );
        let tfdt = if tfdt_v1 {
            mk_fullbox(b"tfdt", 1, 0, &bmdt.to_be_bytes())
        } else {
            mk_fullbox(b"tfdt", 0, 0, &(bmdt as u32).to_be_bytes())
        };
        let trun_flags = TRUN_FLAG_DATA_OFFSET_PRESENT
            | TRUN_FLAG_SAMPLE_DURATION_PRESENT
            | TRUN_FLAG_SAMPLE_SIZE_PRESENT
            | TRUN_FLAG_SAMPLE_FLAGS_PRESENT
            | TRUN_FLAG_SAMPLE_CTO_PRESENT;
        let mut trun_body = Vec::new();
        trun_body.extend_from_slice(&(samples.len() as u32).to_be_bytes());
        trun_body.extend_from_slice(&0_i32.to_be_bytes()); // data_offset placeholder
        for &(dur, sz, fl, cto) in samples {
            trun_body.extend_from_slice(&dur.to_be_bytes());
            trun_body.extend_from_slice(&sz.to_be_bytes());
            trun_body.extend_from_slice(&fl.to_be_bytes());
            trun_body.extend_from_slice(&cto.to_be_bytes());
        }
        let trun = mk_fullbox(b"trun", if tfdt_v1 { 1 } else { 0 }, trun_flags, &trun_body);

        let mut traf_p = tfhd;
        traf_p.extend(tfdt);
        traf_p.extend(trun);
        let traf = mk_box(b"traf", &traf_p);

        let mut moof_p = mfhd;
        moof_p.extend(traf);
        let moof = mk_box(b"moof", &moof_p);
        let mdat = mk_box(b"mdat", mdat_payload);

        let mut seg = moof;
        seg.extend(mdat);
        seg
    }

    #[test]
    fn parses_valid_init_segment_with_video_and_audio_codecs() {
        for (vc, ac) in [(b"avc1", b"mp4a"), (b"avc3", b"opus"), (b"hev1", b"mp4a")] {
            let init = mk_init_segment(vc, ac);
            let parsed = parse_init_segment(&init, &Fmp4Limits::default()).expect("valid init");
            assert_eq!(parsed.movie_timescale, 1000);
            assert_eq!(
                parsed.ftyp.as_ref().map(|f| f.major_brand),
                Some(FourCc(*b"iso5"))
            );
            assert_eq!(parsed.tracks.len(), 2);

            let v = &parsed.tracks[0];
            assert_eq!(v.track_id, 1);
            assert_eq!(v.kind, Fmp4TrackKind::Video);
            assert_eq!(v.timescale, 90_000);
            assert_eq!(v.width, 1280);
            assert_eq!(v.height, 720);
            assert_eq!(v.codec, Some(FourCc(*vc)));

            let a = &parsed.tracks[1];
            assert_eq!(a.track_id, 2);
            assert_eq!(a.kind, Fmp4TrackKind::Audio);
            assert_eq!(a.timescale, 48_000);
            assert_eq!(a.codec, Some(FourCc(*ac)));
            assert_eq!(a.channels, Some(2));
            assert_eq!(a.sample_rate, Some(48_000));
        }
    }

    #[test]
    fn parses_media_segment_tfdt_v0_and_v1_and_trun_entries() {
        let limits = Fmp4Limits::default();
        let samples = [(3000, 120, 0x0200_0000, 0), (3000, 40, 0x0101_0000, -3000)];

        let seg_v0 = mk_media_segment(1, 1, false, 90_000, &samples, &[0xAA; 160]);
        let p0 = parse_media_segment(&seg_v0, &limits).expect("valid v0 segment");
        assert_eq!(p0.fragments.len(), 1);
        assert_eq!(p0.fragments[0].sequence_number, 1);
        assert_eq!(p0.fragments[0].tracks[0].tfdt_version, Some(0));
        assert_eq!(
            p0.fragments[0].tracks[0].base_media_decode_time,
            Some(90_000)
        );
        assert_eq!(p0.fragments[0].tracks[0].total_samples(), 2);
        assert_eq!(p0.fragments[0].tracks[0].total_duration_ticks(), 6000);
        assert_eq!(p0.fragments[0].tracks[0].total_byte_size(), 160);
        assert_eq!(p0.mdats.len(), 1);
        assert_eq!(p0.mdats[0].payload_len, 160);

        let big_bmdt: u64 = (1_u64 << 35) + 45_000;
        let seg_v1 = mk_media_segment(2, 1, true, big_bmdt, &samples, &[0xBB; 160]);
        let p1 = parse_media_segment(&seg_v1, &limits).expect("valid v1 segment");
        assert_eq!(p1.fragments[0].tracks[0].tfdt_version, Some(1));
        assert_eq!(
            p1.fragments[0].tracks[0].base_media_decode_time,
            Some(big_bmdt)
        );
        assert_eq!(
            p1.fragments[0].tracks[0].truns[0].samples[1].composition_time_offset,
            Some(-3000)
        );
    }

    #[test]
    fn segment_buffer_tracks_ranges_respects_budget_and_resets() {
        let init = mk_init_segment(b"avc1", b"mp4a");
        let seg1 = mk_media_segment(
            1,
            1,
            false,
            0,
            &[(45_000, 32, 0, 0), (45_000, 32, 0, 0)],
            &[0_u8; 64],
        );
        let seg2 = mk_media_segment(2, 1, false, 90_000, &[(90_000, 32, 0, 0)], &[1_u8; 32]);

        let limits = Fmp4Limits {
            max_buffer_bytes: init.len() + seg1.len() + seg2.len(),
            ..Fmp4Limits::default()
        };
        let mut buf = Fmp4SegmentBuffer::new(limits);

        // Appending media segment before init must fail.
        assert!(buf.append_segment(&seg1).is_err());

        buf.append_init(&init).expect("append init");
        assert!(buf.has_init());
        let summary = buf.track_summary().expect("track summary");
        assert_eq!(summary.video_tracks.len(), 1);
        assert_eq!(summary.audio_tracks.len(), 1);

        buf.append_segment(&seg1).expect("append seg1");
        buf.append_segment(&seg2).expect("append seg2");
        assert_eq!(buf.queued_segment_count(), 2);
        assert_eq!(buf.buffered_bytes(), init.len() + seg1.len() + seg2.len());

        let ranges = buf.buffered_ranges();
        assert_eq!(ranges.len(), 1);
        assert!((ranges[0].start_secs - 0.0).abs() < 1e-6);
        assert!((ranges[0].end_secs - 2.0).abs() < 1e-6);

        // Over-budget append must be rejected cleanly without mutating state.
        let err = buf
            .append_segment(&seg2)
            .expect_err("should exceed byte budget");
        assert!(matches!(err, MediaError::LimitExceeded { .. }));
        assert_eq!(buf.queued_segment_count(), 2);

        assert_eq!(buf.next_ready_bytes().as_deref(), Some(seg1.as_slice()));
        assert_eq!(buf.queued_segment_count(), 1);

        buf.reset();
        assert!(buf.has_init());
        assert_eq!(buf.queued_segment_count(), 0);
        assert!(buf.buffered_ranges().is_empty());
        assert_eq!(buf.buffered_bytes(), init.len());

        buf.clear();
        assert!(!buf.has_init());
        assert_eq!(buf.buffered_bytes(), 0);
    }

    #[test]
    fn rejects_oversized_deeply_nested_truncated_and_infinite_loop_boxes() {
        let limits = Fmp4Limits {
            max_box_depth: 4,
            max_segment_bytes: 1024,
            max_samples_per_trun: 8,
            ..Fmp4Limits::default()
        };

        // Oversized segment.
        let huge = vec![0_u8; 2048];
        assert!(matches!(
            parse_init_segment(&huge, &limits),
            Err(MediaError::LimitExceeded {
                resource: "fmp4_segment_bytes",
                ..
            })
        ));

        // Invalid box size < 8 (e.g., 4) must fail cleanly without looping.
        let tiny_size = [0, 0, 0, 4, b'f', b't', b'y', b'p'];
        assert!(parse_init_segment(&tiny_size, &limits).is_err());

        // Extended box size == 1 with largesize < 16.
        let mut bad_large = Vec::new();
        bad_large.extend_from_slice(&1_u32.to_be_bytes());
        bad_large.extend_from_slice(b"moov");
        bad_large.extend_from_slice(&12_u64.to_be_bytes());
        assert!(parse_init_segment(&bad_large, &limits).is_err());

        // Truncated box declaring 100 bytes with only 12 present.
        let mut truncated = Vec::new();
        truncated.extend_from_slice(&100_u32.to_be_bytes());
        truncated.extend_from_slice(b"moov");
        truncated.extend_from_slice(&[0, 1, 2, 3]);
        assert!(parse_init_segment(&truncated, &limits).is_err());

        // Deeply nested containers exceeding max_box_depth.
        let mut nested = mk_box(b"free", &[]);
        for _ in 0..8 {
            nested = mk_box(b"udta", &nested);
        }
        let moov = mk_box(b"moov", &nested);
        assert!(matches!(
            parse_init_segment(&moov, &limits),
            Err(MediaError::LimitExceeded {
                resource: "fmp4_box_depth",
                ..
            })
        ));

        // Craft trun claiming 10_000 samples (exceeds max_samples_per_trun & tiny payload).
        let mut trun_body = Vec::new();
        trun_body.extend_from_slice(&10_000_u32.to_be_bytes());
        let trun = mk_fullbox(b"trun", 0, TRUN_FLAG_SAMPLE_SIZE_PRESENT, &trun_body);
        let tfhd = mk_fullbox(b"tfhd", 0, 0, &1_u32.to_be_bytes());
        let mut traf_p = tfhd;
        traf_p.extend(trun);
        let traf = mk_box(b"traf", &traf_p);
        let mut moof_p = mk_fullbox(b"mfhd", 0, 0, &1_u32.to_be_bytes());
        moof_p.extend(traf);
        let moof = mk_box(b"moof", &moof_p);
        assert!(matches!(
            parse_media_segment(&moof, &limits),
            Err(MediaError::LimitExceeded {
                resource: "fmp4_trun_samples",
                ..
            })
        ));
    }

    #[test]
    fn deterministic_malformed_fuzz_500_inputs_never_panics() {
        let limits = Fmp4Limits::default();
        let mut state: u64 = 0x9E37_79B9_7F4A_7C15;
        let tags: [&[u8; 4]; 10] = [
            b"ftyp", b"moov", b"mvhd", b"trak", b"tkhd", b"mdia", b"moof", b"mfhd", b"traf", b"trun",
        ];

        for i in 0..500_usize {
            state = state.wrapping_mul(6_364_136_223_846_793_005).wrapping_add(1_442_695_040_888_963_407);
            let len = (state as usize) % 256;
            let mut buf = Vec::with_capacity(len);
            if i % 3 == 0 && len >= 8 {
                let sz = if i % 6 == 0 {
                    0_u32
                } else {
                    ((state >> 16) as u32) % 300
                };
                let tag = tags[i % tags.len()];
                buf.extend_from_slice(&sz.to_be_bytes());
                buf.extend_from_slice(tag);
            }
            while buf.len() < len {
                state = state.wrapping_mul(6_364_136_223_846_793_005).wrapping_add(1_442_695_040_888_963_407);
                buf.push((state >> 32) as u8);
            }
            let _ = parse_init_segment(&buf, &limits);
            let _ = parse_media_segment(&buf, &limits);
        }
    }
}
