//! Minimal ISO-BMFF (fragmented MP4) muxer for offline DASH downloads.
//!
//! The desktop app hands DASH downloads to `yt-dlp` + `ffmpeg`, which an Android app cannot
//! ship. MovieBox DASH streams are separate video and audio representations, each an init
//! segment (`ftyp` + `moov`) followed by `moof`/`mdat` fragments. This module combines one
//! video and one audio track file into a single fragmented MP4:
//!
//! - `ftyp` from the video track, a merged `moov` (both `trak`s, both `trex`es, `mehd`),
//! - a `sidx` so players (ExoPlayer in particular) can seek,
//! - every fragment copied verbatim and interleaved by decode time. Only fixed-size fields are
//!   patched in place (track ids, `mfhd` sequence numbers, explicit `tfhd` base offsets), so
//!   every `trun` data offset stays valid.
//!
//! Inputs are read one fragment at a time; memory use is bounded by the largest fragment.
use std::fs::File;
use std::io::{BufReader, BufWriter, Read, Seek, SeekFrom, Write};
use std::path::Path;

#[derive(Debug, thiserror::Error)]
pub(crate) enum MuxError {
    #[error("i/o error: {0}")]
    Io(#[from] std::io::Error),
    #[error("invalid MP4 data: {0}")]
    Invalid(String),
}

fn invalid(msg: impl Into<String>) -> MuxError {
    MuxError::Invalid(msg.into())
}

/// A box read into memory: its 4-character type and payload (header excluded).
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct Mp4Box {
    pub kind: [u8; 4],
    pub payload: Vec<u8>,
}

impl Mp4Box {
    fn new(kind: &[u8; 4], payload: Vec<u8>) -> Self {
        Mp4Box {
            kind: *kind,
            payload,
        }
    }

    fn encoded_len(&self) -> u64 {
        let len = self.payload.len() as u64 + 8;
        if len > u64::from(u32::MAX) {
            len + 8
        } else {
            len
        }
    }

    fn write_to(&self, out: &mut impl Write) -> std::io::Result<()> {
        let len = self.encoded_len();
        if len > u64::from(u32::MAX) {
            out.write_all(&1u32.to_be_bytes())?;
            out.write_all(&self.kind)?;
            out.write_all(&len.to_be_bytes())?;
        } else {
            out.write_all(&(len as u32).to_be_bytes())?;
            out.write_all(&self.kind)?;
        }
        out.write_all(&self.payload)
    }

    fn children(&self) -> Result<Vec<Mp4Box>, MuxError> {
        parse_boxes(&self.payload)
    }
}

/// Parses a sequence of boxes from an in-memory buffer.
pub(crate) fn parse_boxes(mut data: &[u8]) -> Result<Vec<Mp4Box>, MuxError> {
    let mut boxes = Vec::new();
    while !data.is_empty() {
        if data.len() < 8 {
            return Err(invalid("truncated box header"));
        }
        let size32 = u32::from_be_bytes([data[0], data[1], data[2], data[3]]) as u64;
        let kind = [data[4], data[5], data[6], data[7]];
        let (header, size) = match size32 {
            0 => (8u64, data.len() as u64),
            1 => {
                if data.len() < 16 {
                    return Err(invalid("truncated large box header"));
                }
                let mut large = [0u8; 8];
                large.copy_from_slice(&data[8..16]);
                (16, u64::from_be_bytes(large))
            }
            n => (8, n),
        };
        if size < header || size > data.len() as u64 {
            return Err(invalid(format!(
                "box {} has invalid size",
                String::from_utf8_lossy(&kind)
            )));
        }
        boxes.push(Mp4Box::new(
            &kind,
            data[header as usize..size as usize].to_vec(),
        ));
        data = &data[size as usize..];
    }
    Ok(boxes)
}

fn container(kind: &[u8; 4], children: &[Mp4Box]) -> Mp4Box {
    let mut payload = Vec::new();
    for child in children {
        let _ = child.write_to(&mut payload);
    }
    Mp4Box::new(kind, payload)
}

fn find<'a>(boxes: &'a [Mp4Box], kind: &[u8; 4]) -> Option<&'a Mp4Box> {
    boxes.iter().find(|b| &b.kind == kind)
}

fn read_u32(data: &[u8], at: usize) -> Result<u32, MuxError> {
    data.get(at..at + 4)
        .map(|b| u32::from_be_bytes([b[0], b[1], b[2], b[3]]))
        .ok_or_else(|| invalid("field out of range"))
}

fn read_u64(data: &[u8], at: usize) -> Result<u64, MuxError> {
    data.get(at..at + 8)
        .map(|b| {
            let mut a = [0u8; 8];
            a.copy_from_slice(b);
            u64::from_be_bytes(a)
        })
        .ok_or_else(|| invalid("field out of range"))
}

fn write_u32(data: &mut [u8], at: usize, value: u32) -> Result<(), MuxError> {
    data.get_mut(at..at + 4)
        .ok_or_else(|| invalid("field out of range"))?
        .copy_from_slice(&value.to_be_bytes());
    Ok(())
}

fn write_u64(data: &mut [u8], at: usize, value: u64) -> Result<(), MuxError> {
    data.get_mut(at..at + 8)
        .ok_or_else(|| invalid("field out of range"))?
        .copy_from_slice(&value.to_be_bytes());
    Ok(())
}

/// Everything needed from one track's init segment.
#[derive(Debug, Clone)]
pub(crate) struct TrackInit {
    pub ftyp: Option<Mp4Box>,
    pub mvhd: Mp4Box,
    pub trak: Mp4Box,
    pub trex: Mp4Box,
    pub timescale: u32,
    pub track_id: u32,
    pub default_sample_duration: u32,
}

fn parse_init(boxes: &[Mp4Box]) -> Result<TrackInit, MuxError> {
    let moov = find(boxes, b"moov").ok_or_else(|| invalid("missing moov"))?;
    let moov_children = moov.children()?;
    let mvhd = find(&moov_children, b"mvhd")
        .cloned()
        .ok_or_else(|| invalid("missing mvhd"))?;
    let traks: Vec<&Mp4Box> = moov_children
        .iter()
        .filter(|b| &b.kind == b"trak")
        .collect();
    if traks.len() != 1 {
        return Err(invalid(
            "expected exactly one track per DASH representation",
        ));
    }
    let trak = traks[0].clone();
    let mvex = find(&moov_children, b"mvex").ok_or_else(|| invalid("missing mvex"))?;
    let trex = find(&mvex.children()?, b"trex")
        .cloned()
        .ok_or_else(|| invalid("missing trex"))?;

    let trak_children = trak.children()?;
    let tkhd = find(&trak_children, b"tkhd").ok_or_else(|| invalid("missing tkhd"))?;
    let track_id = read_u32(&tkhd.payload, tkhd_track_id_offset(&tkhd.payload))?;
    let mdia = find(&trak_children, b"mdia").ok_or_else(|| invalid("missing mdia"))?;
    let mdhd = find(&mdia.children()?, b"mdhd")
        .cloned()
        .ok_or_else(|| invalid("missing mdhd"))?;
    let timescale = read_u32(
        &mdhd.payload,
        if mdhd.payload.first() == Some(&1) {
            20
        } else {
            12
        },
    )?;
    if timescale == 0 {
        return Err(invalid("track timescale is zero"));
    }
    Ok(TrackInit {
        ftyp: find(boxes, b"ftyp").cloned(),
        mvhd,
        default_sample_duration: read_u32(&trex.payload, 12)?,
        trak,
        trex,
        timescale,
        track_id,
    })
}

fn tkhd_track_id_offset(payload: &[u8]) -> usize {
    if payload.first() == Some(&1) { 20 } else { 12 }
}

fn set_tkhd_track_id(trak: &Mp4Box, id: u32) -> Result<Mp4Box, MuxError> {
    let mut children = trak.children()?;
    let tkhd = children
        .iter_mut()
        .find(|b| &b.kind == b"tkhd")
        .ok_or_else(|| invalid("missing tkhd"))?;
    let at = tkhd_track_id_offset(&tkhd.payload);
    write_u32(&mut tkhd.payload, at, id)?;
    Ok(container(b"trak", &children))
}

/// Byte location and timing of one `moof` (+ following `mdat`) in a track file.
#[derive(Debug, Clone)]
pub(crate) struct Fragment {
    pub offset: u64,
    pub size: u64,
    pub moof_offset_in_block: u64,
    pub start: u64,
    pub duration: u64,
}

/// Reads a track file: the init boxes plus an index of its fragments.
pub(crate) fn scan_track(path: &Path) -> Result<(TrackInit, Vec<Fragment>), MuxError> {
    let mut reader = BufReader::with_capacity(1 << 20, File::open(path)?);
    let file_len = reader.get_ref().metadata()?.len();
    let mut init_boxes = Vec::new();
    let mut init: Option<TrackInit> = None;
    let mut fragments = Vec::new();
    let mut pos = 0u64;
    // A fragment block runs from the first box after the previous mdat (styp/sidx/prft
    // included) to the end of its mdat.
    let mut block_start: Option<u64> = None;
    let mut pending_moof: Option<(u64, Mp4Box)> = None;

    while pos < file_len {
        let (kind, header, size) = read_box_header(&mut reader, pos, file_len)?;
        let is_init_box = init.is_none() && (&kind == b"ftyp" || &kind == b"moov");
        if is_init_box {
            let payload = read_payload(&mut reader, pos + header, size - header)?;
            init_boxes.push(Mp4Box::new(&kind, payload));
            if &kind == b"moov" {
                init = Some(parse_init(&init_boxes)?);
            }
        } else if &kind == b"moof" {
            let tinit = init
                .as_ref()
                .ok_or_else(|| invalid("fragment before init segment"))?;
            let payload = read_payload(&mut reader, pos + header, size - header)?;
            block_start.get_or_insert(pos);
            let _ = tinit; // fragments are only valid after the init segment
            pending_moof = Some((pos, Mp4Box::new(b"moof", payload)));
        } else if &kind == b"mdat" {
            let (moof_pos, moof) = pending_moof
                .take()
                .ok_or_else(|| invalid("mdat without moof"))?;
            let tinit = init
                .as_ref()
                .ok_or_else(|| invalid("fragment before init segment"))?;
            let (start, duration) = fragment_timing(&moof, tinit)?;
            let block = block_start.take().unwrap_or(moof_pos);
            fragments.push(Fragment {
                offset: block,
                size: pos + size - block,
                moof_offset_in_block: moof_pos - block,
                start,
                duration,
            });
            reader.seek(SeekFrom::Start(pos + size))?;
        } else {
            if init.is_some() {
                block_start.get_or_insert(pos);
            }
            reader.seek(SeekFrom::Start(pos + size))?;
        }
        pos += size;
    }
    let init = init.ok_or_else(|| invalid("missing init segment"))?;
    Ok((init, fragments))
}

fn read_box_header(
    reader: &mut BufReader<File>,
    pos: u64,
    file_len: u64,
) -> Result<([u8; 4], u64, u64), MuxError> {
    reader.seek(SeekFrom::Start(pos))?;
    let mut head = [0u8; 8];
    reader.read_exact(&mut head)?;
    let kind = [head[4], head[5], head[6], head[7]];
    let size32 = u32::from_be_bytes([head[0], head[1], head[2], head[3]]) as u64;
    let (header, size) = match size32 {
        0 => (8, file_len - pos),
        1 => {
            let mut large = [0u8; 8];
            reader.read_exact(&mut large)?;
            (16, u64::from_be_bytes(large))
        }
        n => (8, n),
    };
    if size < header || pos + size > file_len {
        return Err(invalid(format!(
            "box {} at {pos} overruns the file",
            String::from_utf8_lossy(&kind)
        )));
    }
    Ok((kind, header, size))
}

fn read_payload(reader: &mut BufReader<File>, at: u64, len: u64) -> Result<Vec<u8>, MuxError> {
    if len > 256 * 1024 * 1024 {
        return Err(invalid("box too large"));
    }
    reader.seek(SeekFrom::Start(at))?;
    let mut payload = vec![0u8; len as usize];
    reader.read_exact(&mut payload)?;
    Ok(payload)
}

/// Decode start time (`tfdt`) and total sample duration of a fragment, in track timescale.
fn fragment_timing(moof: &Mp4Box, init: &TrackInit) -> Result<(u64, u64), MuxError> {
    let mut start = None;
    let mut duration = 0u64;
    for traf in moof.children()?.iter().filter(|b| &b.kind == b"traf") {
        let children = traf.children()?;
        let tfhd = find(&children, b"tfhd").ok_or_else(|| invalid("missing tfhd"))?;
        let tfhd_flags = read_u32(&tfhd.payload, 0)? & 0x00FF_FFFF;
        let mut at = 8;
        if tfhd_flags & 0x01 != 0 {
            at += 8;
        }
        if tfhd_flags & 0x02 != 0 {
            at += 4;
        }
        let default_duration = if tfhd_flags & 0x08 != 0 {
            read_u32(&tfhd.payload, at)?
        } else {
            init.default_sample_duration
        };
        if let Some(tfdt) = find(&children, b"tfdt") {
            let value = if tfdt.payload.first() == Some(&1) {
                read_u64(&tfdt.payload, 4)?
            } else {
                u64::from(read_u32(&tfdt.payload, 4)?)
            };
            start.get_or_insert(value);
        }
        for trun in children.iter().filter(|b| &b.kind == b"trun") {
            duration += trun_duration(&trun.payload, default_duration)?;
        }
    }
    Ok((start.unwrap_or(0), duration))
}

fn trun_duration(payload: &[u8], default_duration: u32) -> Result<u64, MuxError> {
    let flags = read_u32(payload, 0)? & 0x00FF_FFFF;
    let count = read_u32(payload, 4)? as usize;
    let mut at = 8;
    if flags & 0x001 != 0 {
        at += 4;
    }
    if flags & 0x004 != 0 {
        at += 4;
    }
    let has_duration = flags & 0x100 != 0;
    if !has_duration {
        return Ok(count as u64 * u64::from(default_duration));
    }
    let entry_len = [0x100u32, 0x200, 0x400, 0x800]
        .iter()
        .filter(|bit| flags & **bit != 0)
        .count()
        * 4;
    let mut total = 0u64;
    for i in 0..count {
        total += u64::from(read_u32(payload, at + i * entry_len)?);
    }
    Ok(total)
}

/// Patches a fragment in place. `block` starts at the `moof`. Rewrites the track id in
/// every `tfhd`, the `mfhd` sequence number, and — only when a `tfhd` carries an explicit
/// base data offset (MovieBox uses default-base-is-moof instead) — that offset, keeping
/// its distance from the `moof`: `new_base = new_moof_pos + (old_base - moof_in_segment)`.
fn patch_fragment(
    block: &mut [u8],
    new_track_id: u32,
    sequence: u32,
    new_moof_pos: u64,
    moof_in_segment: u64,
) -> Result<(), MuxError> {
    let moof_size = read_u32(block, 0)? as usize;
    if moof_size < 8 || moof_size > block.len() || &block[4..8] != b"moof" {
        return Err(invalid("fragment does not start with a moof"));
    }
    let mut at = 8;
    while at + 8 <= moof_size {
        let size = read_u32(block, at)? as usize;
        if size < 8 || at + size > moof_size {
            return Err(invalid("malformed moof child"));
        }
        match &block[at + 4..at + 8] {
            b"mfhd" => write_u32(block, at + 12, sequence)?,
            b"traf" => {
                let traf_end = at + size;
                let mut inner = at + 8;
                while inner + 8 <= traf_end {
                    let inner_size = read_u32(block, inner)? as usize;
                    if inner_size < 8 || inner + inner_size > traf_end {
                        return Err(invalid("malformed traf child"));
                    }
                    if &block[inner + 4..inner + 8] == b"tfhd" {
                        let flags = read_u32(block, inner + 8)? & 0x00FF_FFFF;
                        write_u32(block, inner + 12, new_track_id)?;
                        if flags & 0x01 != 0 {
                            let old_base = read_u64(block, inner + 16)? as i128;
                            let new_base =
                                new_moof_pos as i128 + (old_base - moof_in_segment as i128);
                            let new_base = u64::try_from(new_base)
                                .map_err(|_| invalid("base data offset out of range"))?;
                            write_u64(block, inner + 16, new_base)?;
                        }
                    }
                    inner += inner_size;
                }
            }
            _ => {}
        }
        at += size;
    }
    Ok(())
}

fn build_moov(
    video: &TrackInit,
    audio: Option<&TrackInit>,
    total_duration_mvhd: u64,
) -> Result<Mp4Box, MuxError> {
    let mut mvhd = video.mvhd.clone();
    let len = mvhd.payload.len();
    if len < 4 {
        return Err(invalid("short mvhd"));
    }
    // next_track_ID is the final field of mvhd.
    write_u32(
        &mut mvhd.payload,
        len - 4,
        if audio.is_some() { 3 } else { 2 },
    )?;
    if mvhd.payload.first() == Some(&1) {
        write_u64(&mut mvhd.payload, 24, total_duration_mvhd)?;
    } else {
        write_u32(
            &mut mvhd.payload,
            16,
            u32::try_from(total_duration_mvhd).unwrap_or(u32::MAX),
        )?;
    }

    let mut traks = vec![set_tkhd_track_id(&video.trak, 1)?];
    let mut video_trex = video.trex.clone();
    write_u32(&mut video_trex.payload, 4, 1)?;
    let mut mehd = vec![1u8, 0, 0, 0];
    mehd.extend_from_slice(&total_duration_mvhd.to_be_bytes());
    let mut mvex_children = vec![Mp4Box::new(b"mehd", mehd), video_trex];
    if let Some(audio) = audio {
        traks.push(set_tkhd_track_id(&audio.trak, 2)?);
        let mut audio_trex = audio.trex.clone();
        write_u32(&mut audio_trex.payload, 4, 2)?;
        mvex_children.push(audio_trex);
    }
    let mut moov_children = vec![mvhd];
    moov_children.extend(traks);
    moov_children.push(container(b"mvex", &mvex_children));
    Ok(container(b"moov", &moov_children))
}

fn mvhd_timescale(mvhd: &Mp4Box) -> Result<u32, MuxError> {
    read_u32(
        &mvhd.payload,
        if mvhd.payload.first() == Some(&1) {
            20
        } else {
            12
        },
    )
}

struct Planned {
    is_video: bool,
    fragment: Fragment,
}

/// Muxes a video track file and an optional audio track file into `output` (fragmented MP4
/// with a `sidx`). Returns the number of bytes written.
pub(crate) fn mux_tracks(
    video_path: &Path,
    audio_path: Option<&Path>,
    output: &Path,
) -> Result<u64, MuxError> {
    let (video, video_frags) = scan_track(video_path)?;
    let (audio, audio_frags) = match audio_path {
        Some(path) => {
            let (init, frags) = scan_track(path)?;
            (Some(init), frags)
        }
        None => (None, Vec::new()),
    };
    if video_frags.is_empty() {
        return Err(invalid("video track has no fragments"));
    }
    let audio_timescale = audio.as_ref().map(|a| a.timescale).unwrap_or(1);
    log::debug!(
        "muxing video track {} ({} fragments) with audio track {:?} ({} fragments)",
        video.track_id,
        video_frags.len(),
        audio.as_ref().map(|a| a.track_id),
        audio_frags.len()
    );

    // Interleave by decode time (compared in seconds across the two timescales).
    let mut plan = Vec::with_capacity(video_frags.len() + audio_frags.len());
    let (mut vi, mut ai) = (0usize, 0usize);
    while vi < video_frags.len() || ai < audio_frags.len() {
        let take_video = match (video_frags.get(vi), audio_frags.get(ai)) {
            (Some(v), Some(a)) => {
                (v.start as u128) * (audio_timescale as u128)
                    <= (a.start as u128) * (video.timescale as u128)
            }
            (Some(_), None) => true,
            _ => false,
        };
        if take_video {
            plan.push(Planned {
                is_video: true,
                fragment: video_frags[vi].clone(),
            });
            vi += 1;
        } else {
            plan.push(Planned {
                is_video: false,
                fragment: audio_frags[ai].clone(),
            });
            ai += 1;
        }
    }

    // Subsegments for the sidx: each starts at a video fragment and runs to the next one.
    let mut subsegments: Vec<(u64, u64)> = Vec::new(); // (byte size, duration in video timescale)
    for planned in &plan {
        // Only moof+mdat are written; any styp/sidx prefix of the source block is dropped.
        let size = planned.fragment.size - planned.fragment.moof_offset_in_block;
        if planned.is_video || subsegments.is_empty() {
            let duration = if planned.is_video {
                planned.fragment.duration
            } else {
                0
            };
            subsegments.push((size, duration));
        } else if let Some(last) = subsegments.last_mut() {
            last.0 += size;
        }
    }

    let video_duration: u64 = video_frags.iter().map(|f| f.duration).sum();
    let mvhd_scale = mvhd_timescale(&video.mvhd)?.max(1);
    let total_mvhd = (video_duration as u128 * mvhd_scale as u128 / video.timescale as u128) as u64;
    let moov = build_moov(&video, audio.as_ref(), total_mvhd)?;
    let earliest = video_frags.first().map(|f| f.start).unwrap_or(0);

    let mut sidx = Vec::new();
    sidx.extend_from_slice(&[1, 0, 0, 0]); // version 1, flags 0
    sidx.extend_from_slice(&1u32.to_be_bytes()); // reference_ID = video track
    sidx.extend_from_slice(&video.timescale.to_be_bytes());
    sidx.extend_from_slice(&earliest.to_be_bytes()); // earliest_presentation_time
    sidx.extend_from_slice(&0u64.to_be_bytes()); // first_offset: media follows the sidx
    sidx.extend_from_slice(&0u16.to_be_bytes()); // reserved
    let count =
        u16::try_from(subsegments.len()).map_err(|_| invalid("too many fragments for one sidx"))?;
    sidx.extend_from_slice(&count.to_be_bytes());
    for (size, duration) in &subsegments {
        let size = u32::try_from(*size).map_err(|_| invalid("fragment larger than 2 GiB"))?;
        if size & 0x8000_0000 != 0 {
            return Err(invalid("fragment larger than 2 GiB"));
        }
        sidx.extend_from_slice(&size.to_be_bytes()); // reference_type 0 (media) + size
        sidx.extend_from_slice(&u32::try_from(*duration).unwrap_or(u32::MAX).to_be_bytes());
        sidx.extend_from_slice(&0x9000_0000u32.to_be_bytes()); // starts_with_SAP, SAP type 1
    }
    let sidx = Mp4Box::new(b"sidx", sidx);

    let tmp = output.with_extension("mux.part");
    let mut writer = BufWriter::with_capacity(1 << 20, File::create(&tmp)?);
    let mut written = 0u64;
    let ftyp = video
        .ftyp
        .clone()
        .unwrap_or_else(|| Mp4Box::new(b"ftyp", b"iso6\0\0\0\0iso6mp41".to_vec()));
    for header_box in [&ftyp, &moov, &sidx] {
        header_box.write_to(&mut writer)?;
        written += header_box.encoded_len();
    }

    let mut video_reader = BufReader::with_capacity(1 << 20, File::open(video_path)?);
    let mut audio_reader = match audio_path {
        Some(path) => Some(BufReader::with_capacity(1 << 20, File::open(path)?)),
        None => None,
    };
    let mut sequence = 1u32;
    for planned in &plan {
        let reader = if planned.is_video {
            &mut video_reader
        } else {
            audio_reader
                .as_mut()
                .ok_or_else(|| invalid("audio fragment without audio track"))?
        };
        let fragment = &planned.fragment;
        if fragment.size > 512 * 1024 * 1024 {
            return Err(invalid("fragment too large"));
        }
        reader.seek(SeekFrom::Start(fragment.offset))?;
        let mut block = vec![0u8; fragment.size as usize];
        reader.read_exact(&mut block)?;
        // Drop per-segment styp/sidx/prft that precede the moof: only moof+mdat are kept.
        let moof_at = fragment.moof_offset_in_block as usize;
        let block = &mut block[moof_at..];
        let track_id = if planned.is_video { 1 } else { 2 };
        patch_fragment(
            block,
            track_id,
            sequence,
            written,
            fragment.moof_offset_in_block,
        )?;
        writer.write_all(block)?;
        written += block.len() as u64;
        sequence = sequence.wrapping_add(1);
    }
    writer.flush()?;
    drop(writer);
    std::fs::rename(&tmp, output)?;
    Ok(written)
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;

    fn full_box(kind: &[u8; 4], version: u8, flags: u32, body: &[u8]) -> Mp4Box {
        let mut payload = vec![version];
        payload.extend_from_slice(&flags.to_be_bytes()[1..]);
        payload.extend_from_slice(body);
        Mp4Box::new(kind, payload)
    }

    fn encode(boxes: &[Mp4Box]) -> Vec<u8> {
        let mut out = Vec::new();
        for b in boxes {
            b.write_to(&mut out).unwrap();
        }
        out
    }

    /// Builds a synthetic single-track fMP4 file: init + `fragments` fragments of
    /// `samples` samples each, with per-sample durations, default-base-is-moof offsets and
    /// a leading `styp` + `sidx` per segment like ffmpeg's DASH muxer writes.
    pub(crate) fn synthetic_track(
        timescale: u32,
        sample_duration: u32,
        fragments: u32,
        samples: u32,
        marker: u8,
    ) -> Vec<u8> {
        let mut mvhd_body = vec![0u8; 8];
        mvhd_body.extend_from_slice(&1000u32.to_be_bytes()); // timescale
        mvhd_body.extend_from_slice(&0u32.to_be_bytes()); // duration
        mvhd_body.extend_from_slice(&[0u8; 76]);
        mvhd_body.extend_from_slice(&2u32.to_be_bytes()); // next_track_ID
        let mvhd = full_box(b"mvhd", 0, 0, &mvhd_body);

        let mut tkhd_body = vec![0u8; 8];
        tkhd_body.extend_from_slice(&1u32.to_be_bytes()); // track_ID
        tkhd_body.extend_from_slice(&[0u8; 68]);
        let tkhd = full_box(b"tkhd", 0, 3, &tkhd_body);
        let mut mdhd_body = vec![0u8; 8];
        mdhd_body.extend_from_slice(&timescale.to_be_bytes());
        mdhd_body.extend_from_slice(&[0u8; 8]);
        let mdhd = full_box(b"mdhd", 0, 0, &mdhd_body);
        let mdia = container(b"mdia", &[mdhd]);
        let trak = container(b"trak", &[tkhd, mdia]);
        let mut trex_body = 1u32.to_be_bytes().to_vec(); // track_ID
        trex_body.extend_from_slice(&1u32.to_be_bytes()); // default_sample_description_index
        trex_body.extend_from_slice(&0u32.to_be_bytes()); // default_sample_duration
        trex_body.extend_from_slice(&0u32.to_be_bytes()); // default_sample_size
        trex_body.extend_from_slice(&0u32.to_be_bytes()); // default_sample_flags
        let trex = full_box(b"trex", 0, 0, &trex_body);
        let mvex = container(b"mvex", &[trex]);
        let moov = container(b"moov", &[mvhd, trak, mvex]);
        let ftyp = Mp4Box::new(b"ftyp", b"iso5\0\0\0\0iso6mp41".to_vec());

        let mut out = encode(&[ftyp, moov]);
        for f in 0..fragments {
            let styp = Mp4Box::new(b"styp", b"msdh\0\0\0\0msdhmsix".to_vec());
            let seg_sidx = full_box(b"sidx", 0, 0, &[0u8; 24]);
            out.extend(encode(&[styp, seg_sidx]));

            let sample_size = 4u32;
            let mfhd = full_box(b"mfhd", 0, 0, &(f + 1).to_be_bytes());
            let tfhd = full_box(b"tfhd", 0, 0x020000, &1u32.to_be_bytes());
            let tfdt = full_box(
                b"tfdt",
                1,
                0,
                &(u64::from(f * samples * sample_duration)).to_be_bytes(),
            );
            let mut trun_body = samples.to_be_bytes().to_vec();
            trun_body.extend_from_slice(&0i32.to_be_bytes()); // data_offset placeholder
            for _ in 0..samples {
                trun_body.extend_from_slice(&sample_duration.to_be_bytes());
                trun_body.extend_from_slice(&sample_size.to_be_bytes());
            }
            let trun = full_box(b"trun", 0, 0x000001 | 0x000100 | 0x000200, &trun_body);
            let traf = container(b"traf", &[tfhd, tfdt, trun]);
            let mut moof = container(b"moof", &[mfhd, traf]);
            // trun data_offset (default-base-is-moof): first sample right after mdat header.
            // Position inside the moof payload: mfhd(16) + traf header(8) + tfhd(16)
            // + tfdt(20) + trun header(8) + version/flags(4) + sample_count(4).
            let data_offset_at = 16 + 8 + 16 + 20 + 8 + 4 + 4;
            let moof_len = moof.encoded_len() as u32;
            moof.payload[data_offset_at..data_offset_at + 4]
                .copy_from_slice(&(moof_len + 8).to_be_bytes());
            let mdat = Mp4Box::new(b"mdat", vec![marker; (samples * sample_size) as usize]);
            out.extend(encode(&[moof, mdat]));
        }
        out
    }

    #[test]
    fn scans_fragments_and_timing() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("video.mp4");
        std::fs::write(&path, synthetic_track(90_000, 3_000, 3, 4, 0xAA)).unwrap();
        let (init, frags) = scan_track(&path).unwrap();
        assert_eq!(init.timescale, 90_000);
        assert_eq!(init.track_id, 1);
        assert_eq!(frags.len(), 3);
        assert_eq!(frags[1].start, 12_000);
        assert_eq!(frags[1].duration, 12_000);
        assert!(
            frags[0].moof_offset_in_block > 0,
            "styp/sidx precede the moof"
        );
    }

    #[test]
    fn muxes_two_tracks_with_distinct_ids_sequence_and_sidx() {
        let dir = tempfile::tempdir().unwrap();
        let video = dir.path().join("v.mp4");
        let audio = dir.path().join("a.mp4");
        let output = dir.path().join("out.mp4");
        std::fs::write(&video, synthetic_track(90_000, 3_000, 3, 4, 0xAA)).unwrap();
        std::fs::write(&audio, synthetic_track(48_000, 1_024, 4, 6, 0xBB)).unwrap();

        let written = mux_tracks(&video, Some(&audio), &output).unwrap();
        let bytes = std::fs::read(&output).unwrap();
        assert_eq!(bytes.len() as u64, written);

        let top = parse_boxes(&bytes).unwrap();
        let kinds: Vec<String> = top
            .iter()
            .map(|b| String::from_utf8_lossy(&b.kind).into_owned())
            .collect();
        assert_eq!(&kinds[..3], &["ftyp", "moov", "sidx"]);
        assert_eq!(kinds.iter().filter(|k| *k == "moof").count(), 7);
        assert!(
            !kinds.iter().any(|k| k == "styp"),
            "per-segment styp boxes are dropped"
        );

        let moov_children = find(&top, b"moov").unwrap().children().unwrap();
        let track_ids: Vec<u32> = moov_children
            .iter()
            .filter(|b| &b.kind == b"trak")
            .map(|t| {
                let tkhd = find(&t.children().unwrap(), b"tkhd").cloned().unwrap();
                read_u32(&tkhd.payload, 12).unwrap()
            })
            .collect();
        assert_eq!(track_ids, vec![1, 2]);

        let mut sequences = Vec::new();
        let mut traf_ids = Vec::new();
        for moof in top.iter().filter(|b| &b.kind == b"moof") {
            let children = moof.children().unwrap();
            sequences.push(read_u32(&find(&children, b"mfhd").unwrap().payload, 4).unwrap());
            let traf = find(&children, b"traf").unwrap().children().unwrap();
            traf_ids.push(read_u32(&find(&traf, b"tfhd").unwrap().payload, 4).unwrap());
        }
        assert_eq!(sequences, (1..=7).collect::<Vec<u32>>());
        assert_eq!(traf_ids.iter().filter(|id| **id == 1).count(), 3);
        assert_eq!(traf_ids.iter().filter(|id| **id == 2).count(), 4);

        // sidx: one subsegment per video fragment, sizes add up to the media after it.
        let sidx = find(&top, b"sidx").unwrap();
        let count = u16::from_be_bytes([sidx.payload[30], sidx.payload[31]]) as usize;
        assert_eq!(count, 3);
        let mut total = 0u64;
        for i in 0..count {
            let at = 32 + i * 12;
            total += u64::from(read_u32(&sidx.payload, at).unwrap() & 0x7FFF_FFFF);
            assert_eq!(read_u32(&sidx.payload, at + 4).unwrap(), 12_000);
        }
        let header_len: u64 = top[..3].iter().map(|b| b.encoded_len()).sum();
        assert_eq!(header_len + total, written);

        // Every trun data offset still lands inside the following mdat.
        let mut pos = 0usize;
        for b in &top {
            let len = b.encoded_len() as usize;
            if &b.kind == b"moof" {
                let traf = find(&b.children().unwrap(), b"traf")
                    .unwrap()
                    .children()
                    .unwrap();
                let trun = find(&traf, b"trun").unwrap();
                let data_offset = read_u32(&trun.payload, 8).unwrap() as usize;
                let marker = bytes[pos + data_offset];
                assert!(marker == 0xAA || marker == 0xBB);
            }
            pos += len;
        }
    }

    #[test]
    fn video_only_streams_mux_into_a_single_track_file() {
        let dir = tempfile::tempdir().unwrap();
        let video = dir.path().join("v.mp4");
        let output = dir.path().join("out.mp4");
        std::fs::write(&video, synthetic_track(90_000, 3_000, 2, 4, 0xAA)).unwrap();
        mux_tracks(&video, None, &output).unwrap();
        let top = parse_boxes(&std::fs::read(&output).unwrap()).unwrap();
        let moov = find(&top, b"moov").unwrap().children().unwrap();
        assert_eq!(moov.iter().filter(|b| &b.kind == b"trak").count(), 1);
        assert_eq!(top.iter().filter(|b| &b.kind == b"moof").count(), 2);
    }

    #[test]
    fn explicit_base_offsets_keep_their_distance_from_the_moof() {
        let tfhd = full_box(b"tfhd", 0, 0x000001, &{
            let mut body = 7u32.to_be_bytes().to_vec();
            body.extend_from_slice(&120u64.to_be_bytes()); // base = moof (at 100) + 20
            body
        });
        let mfhd = full_box(b"mfhd", 0, 0, &9u32.to_be_bytes());
        let moof = container(b"moof", &[mfhd, container(b"traf", &[tfhd])]);
        let mut block = encode(&[moof]);
        patch_fragment(&mut block, 2, 42, 5_000, 100).unwrap();
        let top = parse_boxes(&block).unwrap();
        let children = top[0].children().unwrap();
        assert_eq!(
            read_u32(&find(&children, b"mfhd").unwrap().payload, 4).unwrap(),
            42
        );
        let traf = find(&children, b"traf").unwrap().children().unwrap();
        let tfhd = find(&traf, b"tfhd").unwrap();
        assert_eq!(read_u32(&tfhd.payload, 4).unwrap(), 2);
        assert_eq!(read_u64(&tfhd.payload, 8).unwrap(), 5_020);
    }

    #[test]
    fn rejects_garbage() {
        assert!(parse_boxes(&[0, 0, 0, 4, b'f', b'r']).is_err());
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("junk.mp4");
        std::fs::write(&path, b"definitely not an mp4 file").unwrap();
        assert!(scan_track(&path).is_err());
    }
}
