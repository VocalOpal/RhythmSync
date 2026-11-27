//! Practice section clipper (`.qp` pack builder with lossless MP3/WAV audio slicing)
//! and direct Quaver launcher (`Quaver.exe <pack.qp>` / `quaver://map/<id>`).

use rhythm_core::quaver::{clip_qua_yaml, ClipOptions};
use serde::Serialize;
use std::path::{Path, PathBuf};
use std::process::Command;

#[derive(Debug, Clone, Serialize)]
pub struct PracticePackResult {
    pub pack_path: String,
    pub title: String,
    pub difficulty_name: String,
    pub note_count: usize,
    pub audio_sliced: bool,
    pub audio_note: String,
    pub launched: bool,
}

// ---------------------------------------------------------------------------
// Lossless MP3 frame-level slicer
// ---------------------------------------------------------------------------

const MPEG1_L3_BITRATES: [u32; 16] = [0, 32, 40, 48, 56, 64, 80, 96, 112, 128, 160, 192, 224, 256, 320, 0];
const MPEG2_L3_BITRATES: [u32; 16] = [0, 8, 16, 24, 32, 40, 48, 56, 64, 80, 96, 112, 128, 144, 160, 0];
const MPEG1_SR: [u32; 4] = [44100, 48000, 32000, 0];
const MPEG2_SR: [u32; 4] = [22050, 24000, 16000, 0];
const MPEG25_SR: [u32; 4] = [11025, 12000, 8000, 0];

struct Mp3Frame {
    offset: usize,
    len: usize,
    sr: u32,
    dur_ms: f64,
    is_meta: bool,
    /// LAME encoder delay (samples) if parsed from a Xing/Info + LAME header frame.
    lame_delay_samples: Option<u32>,
}

/// Extract LAME 12-bit encoder delay from a Xing/Info frame if a LAME tag is present.
fn parse_lame_delay(frame: &[u8]) -> Option<u32> {
    let tag_pos = frame.windows(4).position(|w| w == b"Xing" || w == b"Info")?;
    // LAME tag starts 120 bytes after "Xing"/"Info"; encoder delay (12 bits) is at +21 bytes into LAME tag (offset +141).
    let lame_pos = tag_pos + 120;
    if lame_pos + 24 > frame.len() {
        return None;
    }
    let id = &frame[lame_pos..lame_pos + 4];
    if id != b"LAME" && id != b"Lavf" && id != b"Lavc" {
        return None;
    }
    let b0 = frame[lame_pos + 21] as u32;
    let b1 = frame[lame_pos + 22] as u32;
    let delay = (b0 << 4) | (b1 >> 4);
    (delay <= 4095).then_some(delay)
}

fn parse_mp3_frame_at(b: &[u8], pos: usize) -> Option<(usize, u32, f64, bool, Option<u32>)> {
    if pos + 4 > b.len() {
        return None;
    }
    let h0 = b[pos];
    let h1 = b[pos + 1];
    let h2 = b[pos + 2];
    if h0 != 0xFF || (h1 & 0xE0) != 0xE0 {
        return None;
    }
    let ver = (h1 >> 3) & 0x03; // 0=2.5, 1=reserved, 2=2, 3=1
    let layer = (h1 >> 1) & 0x03; // 1=Layer III
    if ver == 1 || layer != 1 {
        return None;
    }
    let br_idx = ((h2 >> 4) & 0x0F) as usize;
    let sr_idx = ((h2 >> 2) & 0x03) as usize;
    let pad = ((h2 >> 1) & 0x01) as usize;
    if br_idx == 0 || br_idx == 15 || sr_idx == 3 {
        return None;
    }
    let bitrate_kbps = if ver == 3 { MPEG1_L3_BITRATES[br_idx] } else { MPEG2_L3_BITRATES[br_idx] };
    let sr = match ver {
        3 => MPEG1_SR[sr_idx],
        2 => MPEG2_SR[sr_idx],
        0 => MPEG25_SR[sr_idx],
        _ => return None,
    };
    if bitrate_kbps == 0 || sr == 0 {
        return None;
    }
    let samples = if ver == 3 { 1152usize } else { 576usize };
    let frame_len = (samples / 8) * (bitrate_kbps as usize * 1000) / (sr as usize) + pad;
    if frame_len < 16 || pos + frame_len > b.len() {
        return None;
    }
    // Detect leading Xing / Info / VBRI VBR header frame (not real audio samples).
    let scan_end = (pos + frame_len).min(pos + 64);
    let slice = &b[pos + 4..scan_end];
    let is_meta = slice.windows(4).any(|w| w == b"Xing" || w == b"Info" || w == b"VBRI");
    let lame_delay = if is_meta { parse_lame_delay(&b[pos..pos + frame_len]) } else { None };
    let dur_ms = samples as f64 * 1000.0 / sr as f64;
    Some((frame_len, sr, dur_ms, is_meta, lame_delay))
}

fn skip_id3v2(b: &[u8]) -> usize {
    if b.len() >= 10 && &b[0..3] == b"ID3" {
        let flags = b[5];
        let size = ((b[6] as usize & 0x7F) << 21)
            | ((b[7] as usize & 0x7F) << 14)
            | ((b[8] as usize & 0x7F) << 7)
            | (b[9] as usize & 0x7F);
        let footer = if (flags & 0x10) != 0 { 10 } else { 0 };
        (10 + size + footer).min(b.len())
    } else {
        0
    }
}

/// Slice an MP3 byte stream to `[start_ms, end_ms]` on frame boundaries, compensating for
/// LAME/Xing encoder delay so BASS playback stays aligned with the original chart timing.
/// Returns `(sliced_bytes, effective_start_ms, actual_duration_ms)`.
pub fn slice_mp3(b: &[u8], start_ms: f64, end_ms: f64, loops: usize) -> Option<(Vec<u8>, f64, f64)> {
    let mut pos = skip_id3v2(b);
    let mut frames: Vec<Mp3Frame> = Vec::new();
    while pos + 4 <= b.len() {
        if let Some((len, sr, dur_ms, is_meta, lame_delay_samples)) = parse_mp3_frame_at(b, pos) {
            // Confirm next frame header (or EOF / ID3v1 TAG) when starting out.
            let next_ok = !frames.is_empty()
                || pos + len + 4 > b.len()
                || parse_mp3_frame_at(b, pos + len).is_some()
                || (pos + len + 3 <= b.len() && &b[pos + len..pos + len + 3] == b"TAG");
            if next_ok {
                frames.push(Mp3Frame { offset: pos, len, sr, dur_ms, is_meta, lame_delay_samples });
                pos += len;
                continue;
            }
        }
        pos += 1;
    }
    if frames.len() < 4 {
        return None;
    }

    // BASS trims (lame_encoder_delay + 529 decoder delay) samples when the original MP3 has a
    // LAME/Xing header, whereas the raw frame-sliced clip has no LAME header. Shift effective
    // start time by that gap so notes stay in sync with audio in Quaver.
    let mut lame_gap_ms = 0.0f64;
    if let Some(meta) = frames.iter().find(|f| f.is_meta) {
        let enc_delay = meta.lame_delay_samples.unwrap_or(576);
        lame_gap_ms = (enc_delay + 529) as f64 * 1000.0 / meta.sr.max(1) as f64;
    }

    let mut cur_ms = 0.0f64;
    let mut actual_start: Option<f64> = None;
    let mut clip_dur = 0.0f64;
    let mut one_pass: Vec<u8> = Vec::new();
    // Convert requested song-time window into raw frame-stream time.
    let want_start = (start_ms.max(0.0) + lame_gap_ms).max(0.0);
    let want_end = (end_ms.max(start_ms + 500.0) + lame_gap_ms).max(want_start + 500.0);

    for f in &frames {
        if f.is_meta {
            continue;
        }
        let next_ms = cur_ms + f.dur_ms;
        if next_ms > want_start && cur_ms < want_end {
            if actual_start.is_none() {
                actual_start = Some((cur_ms - lame_gap_ms).max(0.0));
            }
            one_pass.extend_from_slice(&b[f.offset..f.offset + f.len]);
            clip_dur += f.dur_ms;
        }
        cur_ms = next_ms;
        if cur_ms >= want_end {
            break;
        }
    }

    let actual_start_ms = actual_start?;
    if one_pass.is_empty() || clip_dur < 200.0 {
        return None;
    }
    let loops = loops.clamp(1, 3);
    let mut out = Vec::with_capacity(one_pass.len() * loops);
    for _ in 0..loops {
        out.extend_from_slice(&one_pass);
    }
    Some((out, actual_start_ms, clip_dur))
}

// ---------------------------------------------------------------------------
// Sample-exact PCM WAV slicer
// ---------------------------------------------------------------------------

pub fn slice_wav(b: &[u8], start_ms: f64, end_ms: f64, loops: usize) -> Option<(Vec<u8>, f64, f64)> {
    if b.len() < 44 || &b[0..4] != b"RIFF" || &b[8..12] != b"WAVE" {
        return None;
    }
    let mut pos = 12usize;
    let mut fmt_chunk: Option<&[u8]> = None;
    let mut data_chunk: Option<&[u8]> = None;
    while pos + 8 <= b.len() {
        let id = &b[pos..pos + 4];
        let sz = u32::from_le_bytes(b[pos + 4..pos + 8].try_into().ok()?) as usize;
        let end = (pos + 8 + sz).min(b.len());
        if id == b"fmt " && end - (pos + 8) >= 16 {
            fmt_chunk = Some(&b[pos + 8..end]);
        } else if id == b"data" {
            data_chunk = Some(&b[pos + 8..end]);
        }
        pos = end + (sz & 1);
    }
    let fmt = fmt_chunk?;
    let data = data_chunk?;
    // Only slice uncompressed PCM (1), IEEE float (3), or WAVE_FORMAT_EXTENSIBLE (0xFFFE) with PCM/float subformat.
    let audio_format = u16::from_le_bytes(fmt[0..2].try_into().ok()?);
    let supported_fmt = match audio_format {
        1 | 3 => true,
        0xFFFE if fmt.len() >= 40 => {
            let sub_tag = u16::from_le_bytes(fmt[24..26].try_into().ok()?);
            sub_tag == 1 || sub_tag == 3
        }
        _ => false,
    };
    if !supported_fmt {
        return None;
    }
    let sample_rate = u32::from_le_bytes(fmt[4..8].try_into().ok()?) as usize;
    let block_align = u16::from_le_bytes(fmt[12..14].try_into().ok()?) as usize;
    if sample_rate == 0 || block_align == 0 {
        return None;
    }
    let total_frames = data.len() / block_align;
    let start_frame = ((start_ms.max(0.0) / 1000.0) * sample_rate as f64).floor() as usize;
    let end_frame = (((end_ms.max(start_ms + 500.0) / 1000.0) * sample_rate as f64).ceil() as usize).min(total_frames);
    if start_frame >= end_frame {
        return None;
    }
    let slice = &data[start_frame * block_align..end_frame * block_align];
    let loops = loops.clamp(1, 3);
    let data_bytes_len = slice.len().checked_mul(loops)?;
    let data_len = u32::try_from(data_bytes_len).ok()?;
    let fmt_len = u32::try_from(fmt.len()).ok()?;
    let fmt_pad = (fmt.len() & 1) as u32;
    let data_pad = (data_bytes_len & 1) as u32;
    let riff_size = 4u32
        .checked_add(8 + fmt_len + fmt_pad)?
        .checked_add(8 + data_len + data_pad)?;

    let mut out = Vec::with_capacity(riff_size as usize + 8);
    out.extend_from_slice(b"RIFF");
    out.extend_from_slice(&riff_size.to_le_bytes());
    out.extend_from_slice(b"WAVE");
    out.extend_from_slice(b"fmt ");
    out.extend_from_slice(&fmt_len.to_le_bytes());
    out.extend_from_slice(fmt);
    if fmt_pad == 1 {
        out.push(0);
    }
    out.extend_from_slice(b"data");
    out.extend_from_slice(&data_len.to_le_bytes());
    for _ in 0..loops {
        out.extend_from_slice(slice);
    }
    if data_pad == 1 {
        out.push(0);
    }
    let actual_start_ms = start_frame as f64 * 1000.0 / sample_rate as f64;
    let clip_dur_ms = (end_frame - start_frame) as f64 * 1000.0 / sample_rate as f64;
    Some((out, actual_start_ms, clip_dur_ms))
}

// ---------------------------------------------------------------------------
// Zero-dependency RFC 3533 Ogg/Vorbis page-level slicer (with chained loops)
// ---------------------------------------------------------------------------

fn ogg_crc32(data: &[u8]) -> u32 {
    let mut crc = 0u32;
    for &b in data {
        crc ^= (b as u32) << 24;
        for _ in 0..8 {
            if (crc & 0x8000_0000) != 0 {
                crc = (crc << 1) ^ 0x04C1_1DB7;
            } else {
                crc <<= 1;
            }
        }
    }
    crc
}

struct OggPage<'a> {
    header_type: u8,
    granule: i64,
    serial: u32,
    lacing: &'a [u8],
    payload: &'a [u8],
}

fn parse_ogg_pages(b: &[u8]) -> Option<Vec<OggPage<'_>>> {
    let mut pages = Vec::new();
    let mut pos = 0usize;
    while pos + 27 <= b.len() {
        if &b[pos..pos + 4] != b"OggS" || b[pos + 4] != 0 {
            return None;
        }
        let header_type = b[pos + 5];
        let granule = i64::from_le_bytes(b[pos + 6..pos + 14].try_into().ok()?);
        let serial = u32::from_le_bytes(b[pos + 14..pos + 18].try_into().ok()?);
        let n_segs = b[pos + 26] as usize;
        if pos + 27 + n_segs > b.len() {
            return None;
        }
        let lacing = &b[pos + 27..pos + 27 + n_segs];
        let body_len: usize = lacing.iter().map(|&x| x as usize).sum();
        let body_start = pos + 27 + n_segs;
        if body_start + body_len > b.len() {
            return None;
        }
        let payload = &b[body_start..body_start + body_len];
        pages.push(OggPage { header_type, granule, serial, lacing, payload });
        pos = body_start + body_len;
    }
    (!pages.is_empty()).then_some(pages)
}

fn write_ogg_page(out: &mut Vec<u8>, header_type: u8, granule: i64, serial: u32, seq: u32, lacing: &[u8], payload: &[u8]) {
    let start = out.len();
    out.extend_from_slice(b"OggS");
    out.push(0); // version
    out.push(header_type);
    out.extend_from_slice(&granule.to_le_bytes());
    out.extend_from_slice(&serial.to_le_bytes());
    out.extend_from_slice(&seq.to_le_bytes());
    out.extend_from_slice(&0u32.to_le_bytes()); // CRC placeholder
    out.push(lacing.len() as u8);
    out.extend_from_slice(lacing);
    out.extend_from_slice(payload);
    let crc = ogg_crc32(&out[start..]);
    out[start + 22..start + 26].copy_from_slice(&crc.to_le_bytes());
}

/// Losslessly slice an Ogg/Vorbis stream to `[start_ms, end_ms]` on clean Ogg page boundaries,
/// preserving Vorbis setup headers, rebasing granule positions, recomputing RFC 3533 CRCs, and
/// emitting chained logical bitstreams when `loops > 1`.
pub fn slice_ogg(b: &[u8], start_ms: f64, end_ms: f64, loops: usize) -> Option<(Vec<u8>, f64, f64)> {
    let pages = parse_ogg_pages(b)?;
    // Confirm Vorbis identification header on BOS page.
    let first = pages.first()?;
    if (first.header_type & 0x02) == 0 || first.payload.len() < 16 || &first.payload[0..7] != b"\x01vorbis" {
        return None;
    }
    let sample_rate = u32::from_le_bytes(first.payload[12..16].try_into().ok()?) as f64;
    if sample_rate < 8000.0 || sample_rate > 192_000.0 {
        return None;
    }
    let serial0 = first.serial;
    // Keep only pages from the primary logical stream.
    let stream: Vec<&OggPage> = pages.iter().filter(|p| p.serial == serial0).collect();
    // Header pages have granule == 0 at the start of the stream.
    let header_end = stream.iter().position(|p| p.granule > 0)?;
    if header_end == 0 {
        return None;
    }
    let headers = &stream[..header_end];
    let audio = &stream[header_end..];
    if audio.len() < 2 {
        return None;
    }

    let start_sample = ((start_ms.max(0.0) / 1000.0) * sample_rate).floor() as i64;
    let end_sample = ((end_ms.max(start_ms + 500.0) / 1000.0) * sample_rate).ceil() as i64;

    // Pick first audio page overlapping start_sample, backing up to a non-continuation boundary.
    let mut first_idx = audio.iter().position(|p| p.granule > start_sample).unwrap_or(0);
    while first_idx > 0 && (audio[first_idx].header_type & 0x01) != 0 {
        first_idx -= 1;
    }
    let base_granule = if first_idx > 0 { audio[first_idx - 1].granule.max(0) } else { 0 };

    // Pick last audio page covering end_sample, extending through any trailing continuation pages.
    let mut last_idx = audio[first_idx..]
        .iter()
        .position(|p| p.granule >= end_sample)
        .map(|rel| first_idx + rel)
        .unwrap_or(audio.len() - 1);
    while last_idx + 1 < audio.len() && (audio[last_idx + 1].header_type & 0x01) != 0 {
        last_idx += 1;
    }
    let kept = &audio[first_idx..=last_idx];
    let last_granule = kept.last()?.granule;
    if last_granule <= base_granule {
        return None;
    }
    let actual_start_ms = base_granule as f64 * 1000.0 / sample_rate;
    let clip_dur_ms = (last_granule - base_granule) as f64 * 1000.0 / sample_rate;
    if clip_dur_ms < 200.0 {
        return None;
    }

    let loops = loops.clamp(1, 3);
    let mut out = Vec::new();
    for pass in 0..loops {
        let serial = serial0.wrapping_add(pass as u32);
        let mut seq = 0u32;
        for (hi, hp) in headers.iter().enumerate() {
            let ht = if hi == 0 { 0x02 } else { hp.header_type & !0x06 };
            write_ogg_page(&mut out, ht, 0, serial, seq, hp.lacing, hp.payload);
            seq += 1;
        }
        for (ai, ap) in kept.iter().enumerate() {
            let mut ht = ap.header_type & !0x06; // clear BOS/EOS
            if ai == 0 {
                ht &= !0x01; // first kept page starts clean
            }
            if ai + 1 == kept.len() {
                ht |= 0x04; // EOS on final page of logical stream
            }
            let gran = if ap.granule < 0 { -1 } else { (ap.granule - base_granule).max(0) };
            write_ogg_page(&mut out, ht, gran, serial, seq, ap.lacing, ap.payload);
            seq += 1;
        }
    }
    Some((out, actual_start_ms, clip_dur_ms))
}

// ---------------------------------------------------------------------------
// Zero-dependency PKZIP (stored) writer for `.qp` Quaver packages
// ---------------------------------------------------------------------------

fn crc32_ieee(data: &[u8]) -> u32 {
    let mut crc = 0xFFFF_FFFFu32;
    for &byte in data {
        crc ^= byte as u32;
        for _ in 0..8 {
            let mask = (crc & 1).wrapping_neg();
            crc = (crc >> 1) ^ (0xEDB8_8320 & mask);
        }
    }
    !crc
}

pub fn write_stored_zip(entries: &[(&str, &[u8])]) -> Result<Vec<u8>, String> {
    let mut out = Vec::new();
    let mut central = Vec::new();
    for (name, data) in entries {
        if name.is_empty() || name.contains("..") || name.contains('/') || name.contains('\\') || name.contains(':') {
            return Err(format!("Unsafe ZIP entry filename rejected: {name}"));
        }
        let name_b = name.as_bytes();
        let name_len = u16::try_from(name_b.len()).map_err(|_| "ZIP entry filename too long")?;
        let offset = u32::try_from(out.len()).map_err(|_| "Practice pack exceeds 4 GiB ZIP limit")?;
        let crc = crc32_ieee(data);
        let size = u32::try_from(data.len()).map_err(|_| "Practice pack entry exceeds 4 GiB ZIP limit")?;

        // Local file header
        out.extend_from_slice(&0x0403_4B50u32.to_le_bytes());
        out.extend_from_slice(&20u16.to_le_bytes()); // version needed
        out.extend_from_slice(&0x0800u16.to_le_bytes()); // UTF-8 filename flag
        out.extend_from_slice(&0u16.to_le_bytes()); // method = store
        out.extend_from_slice(&0u16.to_le_bytes()); // mod time
        out.extend_from_slice(&0x5421u16.to_le_bytes()); // mod date
        out.extend_from_slice(&crc.to_le_bytes());
        out.extend_from_slice(&size.to_le_bytes());
        out.extend_from_slice(&size.to_le_bytes());
        out.extend_from_slice(&name_len.to_le_bytes());
        out.extend_from_slice(&0u16.to_le_bytes()); // extra len
        out.extend_from_slice(name_b);
        out.extend_from_slice(data);

        // Central directory entry
        central.extend_from_slice(&0x0201_4B50u32.to_le_bytes());
        central.extend_from_slice(&20u16.to_le_bytes()); // version made by
        central.extend_from_slice(&20u16.to_le_bytes()); // version needed
        central.extend_from_slice(&0x0800u16.to_le_bytes()); // UTF-8
        central.extend_from_slice(&0u16.to_le_bytes()); // method = store
        central.extend_from_slice(&0u16.to_le_bytes());
        central.extend_from_slice(&0x5421u16.to_le_bytes());
        central.extend_from_slice(&crc.to_le_bytes());
        central.extend_from_slice(&size.to_le_bytes());
        central.extend_from_slice(&size.to_le_bytes());
        central.extend_from_slice(&name_len.to_le_bytes());
        central.extend_from_slice(&0u16.to_le_bytes()); // extra
        central.extend_from_slice(&0u16.to_le_bytes()); // comment
        central.extend_from_slice(&0u16.to_le_bytes()); // disk start
        central.extend_from_slice(&0u16.to_le_bytes()); // internal attrs
        central.extend_from_slice(&0u32.to_le_bytes()); // external attrs
        central.extend_from_slice(&offset.to_le_bytes());
        central.extend_from_slice(name_b);
    }
    let cd_offset = u32::try_from(out.len()).map_err(|_| "Practice pack exceeds 4 GiB ZIP limit")?;
    let cd_size = u32::try_from(central.len()).map_err(|_| "Practice pack central directory too large")?;
    let count = u16::try_from(entries.len()).map_err(|_| "Too many ZIP entries")?;
    out.extend_from_slice(&central);
    // End of central directory
    out.extend_from_slice(&0x0605_4B50u32.to_le_bytes());
    out.extend_from_slice(&0u16.to_le_bytes());
    out.extend_from_slice(&0u16.to_le_bytes());
    out.extend_from_slice(&count.to_le_bytes());
    out.extend_from_slice(&count.to_le_bytes());
    out.extend_from_slice(&cd_size.to_le_bytes());
    out.extend_from_slice(&cd_offset.to_le_bytes());
    out.extend_from_slice(&0u16.to_le_bytes());
    Ok(out)
}

fn fmt_mmss(ms: i32) -> String {
    let s = (ms.max(0) / 1000) as i32;
    format!("{}:{:02}", s / 60, s % 60)
}

fn slugify(s: &str) -> String {
    let out: String = s
        .chars()
        .map(|c| if c.is_ascii_alphanumeric() { c.to_ascii_lowercase() } else { '-' })
        .collect();
    let compact: String = out.split('-').filter(|p| !p.is_empty()).collect::<Vec<_>>().join("-");
    compact.chars().take(48).collect()
}

// ---------------------------------------------------------------------------
// High-level pack builder & Quaver launcher
// ---------------------------------------------------------------------------

pub struct BuiltPracticePack {
    pub pack_path: PathBuf,
    pub drill_qua_md5: String,
    pub title: String,
    pub difficulty_name: String,
    pub note_count: usize,
    pub audio_sliced: bool,
    pub audio_note: String,
}

pub fn build_practice_pack(
    qua_path: &Path,
    data_dir: &Path,
    start_ms: i32,
    end_ms: i32,
    lead_in_ms: i32,
    loops: usize,
    focus_label: &str,
) -> Result<BuiltPracticePack, String> {
    let raw_qua = std::fs::read(qua_path).map_err(|e| format!("Could not read chart file: {e}"))?;
    let parsed = rhythm_core::quaver::parse_chart(&raw_qua).map_err(|e| e.to_string())?;
    let chart_dir = qua_path.parent().ok_or("Chart folder not found.")?;

    let keep_from = lead_in_ms.min(start_ms).max(0);
    let keep_to = end_ms.max(start_ms + 2000);
    // Give 1.6s of clean audio lead-in before the first kept note and 1.8s tail after.
    let want_audio_start = (keep_from as f64 - 1600.0).max(0.0);
    let want_audio_end = keep_to as f64 + 1800.0;
    let loops = loops.clamp(1, 3);

    let mut audio_bytes: Option<(String, Vec<u8>)> = None;
    let mut audio_start_ms = 0.0f64;
    let mut audio_dur_ms = (keep_to - keep_from) as f64 + 3400.0;
    let mut audio_sliced = false;
    let mut audio_note = "Original audio included without slicing.".to_string();

    if let Some(af) = &parsed.audio_file {
        if let Some(apath) = crate::import::safe_child_path(chart_dir, af) {
            if let Ok(raw_audio) = std::fs::read(&apath) {
                let ext = apath.extension().and_then(|e| e.to_str()).unwrap_or("").to_ascii_lowercase();
                let safe_orig_name = apath
                    .file_name()
                    .and_then(|n| n.to_str())
                    .map(|n| n.to_string())
                    .unwrap_or_else(|| format!("audio.{ext}"));
                let sliced = match ext.as_str() {
                    "mp3" => slice_mp3(&raw_audio, want_audio_start, want_audio_end, loops),
                    "wav" => slice_wav(&raw_audio, want_audio_start, want_audio_end, loops),
                    "ogg" => slice_ogg(&raw_audio, want_audio_start, want_audio_end, loops),
                    _ => None,
                };
                if let Some((bytes, act_start, dur)) = sliced {
                    let clip_name = format!("clip.{ext}");
                    audio_bytes = Some((clip_name, bytes));
                    audio_start_ms = act_start;
                    audio_dur_ms = dur;
                    audio_sliced = true;
                    audio_note = format!(
                        "Frame-sliced {ext} ({}–{}, {:.1}s{}).",
                        fmt_mmss(act_start.round() as i32),
                        fmt_mmss((act_start + dur).round() as i32),
                        dur / 1000.0,
                        if loops > 1 { format!(" ×{loops} loops") } else { String::new() }
                    );
                } else {
                    audio_bytes = Some((safe_orig_name.clone(), raw_audio));
                    audio_note = format!("Kept full {safe_orig_name} audio (format couldn't be sliced); notes clipped to section (1×).");
                }
            }
        }
    }

    let range_label = format!("{}-{}", fmt_mmss(start_ms), fmt_mmss(end_ms));
    let clipped = clip_qua_yaml(
        &raw_qua,
        &ClipOptions {
            keep_from_ms: keep_from,
            keep_to_ms: keep_to,
            audio_start_ms: if audio_sliced { audio_start_ms } else { 0.0 },
            audio_duration_ms: audio_dur_ms,
            loops: if audio_sliced { loops } else { 1 },
            audio_file: audio_bytes.as_ref().map(|(n, _)| n.clone()),
            range_label,
            focus_label: focus_label.to_string(),
        },
    )
    .map_err(|e| e.to_string())?;

    let drill_qua_md5 = rhythm_core::quaver::md5_hex(clipped.yaml.as_bytes());

    let bg_bytes: Option<(String, Vec<u8>)> = parsed.background_file.as_deref().and_then(|bg| {
        let p = crate::import::safe_child_path(chart_dir, bg)?;
        let fname = p.file_name()?.to_str()?.to_string();
        std::fs::read(&p).ok().map(|b| (fname, b))
    });

    let qua_name = "drill.qua".to_string();
    let mut zip_entries: Vec<(&str, &[u8])> = vec![(&qua_name, clipped.yaml.as_bytes())];
    if let Some((name, bytes)) = &audio_bytes {
        zip_entries.push((name.as_str(), bytes.as_slice()));
    }
    if let Some((name, bytes)) = &bg_bytes {
        zip_entries.push((name.as_str(), bytes.as_slice()));
    }
    let zip_data = write_stored_zip(&zip_entries)?;

    let out_dir = data_dir.join("practice_packs");
    std::fs::create_dir_all(&out_dir).map_err(|e| format!("Could not create practice_packs folder: {e}"))?;
    let base_slug = slugify(&format!("{}-{}-{}-{}x{}", parsed.title, focus_label, start_ms / 1000, end_ms / 1000, loops));
    let short_hash = &drill_qua_md5[..8];
    let slug = if base_slug.is_empty() {
        format!("drill-{short_hash}")
    } else {
        format!("{base_slug}-{short_hash}")
    };
    let pack_path = out_dir.join(format!("{slug}.qp"));
    std::fs::write(&pack_path, zip_data).map_err(|e| format!("Could not write .qp pack: {e}"))?;

    Ok(BuiltPracticePack {
        pack_path,
        drill_qua_md5,
        title: clipped.title,
        difficulty_name: clipped.difficulty_name,
        note_count: clipped.note_count,
        audio_sliced,
        audio_note,
    })
}

/// Quaver's ZetaIpc server listens on TCP 127.0.0.1:43596 once initialized.
pub fn quaver_ipc_listening() -> bool {
    use std::net::{SocketAddr, TcpStream};
    use std::time::Duration;
    let addr: SocketAddr = ([127, 0, 0, 1], 43596).into();
    TcpStream::connect_timeout(&addr, Duration::from_millis(120)).is_ok()
}

/// Returns `true` once Quaver's `Logs/runtime.log` shows it has finished `Initialization`
/// (loading fonts, skins, and the map database) and switched to an interactive screen such as
/// `Menu` or `Select`.
///
/// Sending an IPC `.qp` import while Quaver is still on `Initialization` crashes Quaver's
/// `NotificationManager` with `KeyNotFoundException: 'Lato-Black'` before `MapsetImporter.Queue.Add`
/// executes, silently dropping the clip.
pub fn quaver_log_is_ready(log_txt: &str) -> bool {
    const MARKER: &str = "Screen has been switched to type:";
    log_txt.lines().any(|line| {
        line.split_once(MARKER)
            .map(|(_, rest)| rest.trim().trim_matches('`'))
            .is_some_and(|screen| !screen.is_empty() && !screen.eq_ignore_ascii_case("Initialization"))
    })
}

fn spawn_ipc_when_ready(
    exe_path: PathBuf,
    qdir: PathBuf,
    log_path: PathBuf,
    prev_mtime: Option<std::time::SystemTime>,
    target: String,
) {
    std::thread::spawn(move || {
        use std::time::{Duration, Instant};
        let deadline = Instant::now() + Duration::from_secs(90);
        let mut ready = false;
        while Instant::now() < deadline {
            std::thread::sleep(Duration::from_millis(400));
            if !quaver_ipc_listening() {
                continue;
            }
            if let Some(prev) = prev_mtime {
                let fresh = std::fs::metadata(&log_path)
                    .and_then(|m| m.modified())
                    .ok()
                    .is_some_and(|mt| mt > prev);
                if !fresh {
                    continue;
                }
            }
            if let Ok(txt) = std::fs::read_to_string(&log_path) {
                if quaver_log_is_ready(&txt) {
                    ready = true;
                    break;
                }
            }
        }
        if ready {
            std::thread::sleep(Duration::from_millis(500));
            let _ = Command::new(&exe_path).current_dir(&qdir).arg(&target).spawn();
        }
    });
}

/// Launch Quaver with an optional target (`.qp` pack path or `quaver://map/<id>` URI).
///
/// Quaver has two startup IPC hazards:
/// 1. Passing a CLI argument on cold start invokes `QuaverIpcHandler.HandleMessage` before
///    `QuaverGame` initializes (`NullReferenceException`).
/// 2. Sending an IPC message while Quaver is still on the `Initialization` screen (before fonts
///    load) throws `KeyNotFoundException: 'Lato-Black'` inside `NotificationManager.Show` before
///    `MapsetImporter.Queue.Add` runs.
///
/// To avoid both:
/// - If Quaver is already running AND its `Logs/runtime.log` shows it has switched past
///   `Initialization`, forward the argument immediately (`Ok(true)`).
/// - If Quaver is mid-boot (IPC open, still on `Initialization`), wait in the background until
///   `Menu`/`Select` is active, then forward (`Ok(false)`).
/// - If Quaver is closed, boot `Quaver.exe` with NO arguments, wait for the fresh `runtime.log`
///   to pass `Initialization`, then forward (`Ok(false)`).
pub fn launch_quaver(quaver_dir: &Path, arg: Option<&str>) -> Result<bool, String> {
    let exe = quaver_dir.join("Quaver.exe");
    if !exe.is_file() {
        return Err(format!("Quaver.exe not found at {}", exe.display()));
    }

    let log_path = quaver_dir.join("Logs").join("runtime.log");

    if quaver_ipc_listening() {
        let mid_boot = std::fs::read_to_string(&log_path)
            .ok()
            .is_some_and(|txt| !quaver_log_is_ready(&txt));
        if mid_boot {
            if let Some(target) = arg.map(String::from) {
                spawn_ipc_when_ready(exe, quaver_dir.to_path_buf(), log_path, None, target);
            }
            return Ok(false);
        }
        let mut cmd = Command::new(&exe);
        cmd.current_dir(quaver_dir);
        if let Some(a) = arg {
            cmd.arg(a);
        }
        cmd.spawn().map_err(|e| format!("Could not send target to Quaver: {e}"))?;
        return Ok(true);
    }

    // Cold start: capture existing runtime.log mtime so we only inspect the fresh boot log.
    let prev_mtime = std::fs::metadata(&log_path).and_then(|m| m.modified()).ok();

    let mut boot = Command::new(&exe);
    boot.current_dir(quaver_dir);
    boot.spawn().map_err(|e| format!("Could not launch Quaver: {e}"))?;

    if let Some(target) = arg.map(String::from) {
        spawn_ipc_when_ready(exe, quaver_dir.to_path_buf(), log_path, prev_mtime, target);
    }

    Ok(false)
}

#[derive(Debug, Clone, Serialize)]
pub struct QuaverClipInfo {
    pub folder_name: String,
    pub title: String,
    pub difficulty_name: String,
    pub size_bytes: u64,
}

#[derive(Debug, Clone, Serialize)]
pub struct CleanupResult {
    pub removed_folders: usize,
    pub removed_packs: usize,
    pub removed_db_rows: usize,
    pub skipped_in_use: Vec<String>,
}

fn dir_size(p: &Path) -> u64 {
    std::fs::read_dir(p)
        .ok()
        .map(|rd| rd.flatten().filter_map(|e| e.metadata().ok().map(|m| m.len())).sum())
        .unwrap_or(0)
}

/// Strictly verify a folder inside `Quaver/Songs/` is a RhythmSync-generated practice clip.
/// Requires: single `.qua` file named `drill.qua`, `Creator: RhythmSync`, `MapId: -1`,
/// `MapSetId: -1`, and `rhythmsync, practice` in Tags. Never matches real user songs.
fn inspect_verified_clip_dir(dir: &Path) -> Option<QuaverClipInfo> {
    if !dir.is_dir() {
        return None;
    }
    let mut qua_files = Vec::new();
    for entry in std::fs::read_dir(dir).ok()?.flatten() {
        let p = entry.path();
        if p.extension().is_some_and(|e| e.eq_ignore_ascii_case("qua")) {
            qua_files.push(p);
        }
    }
    if qua_files.len() != 1 {
        return None;
    }
    let qua_path = &qua_files[0];
    if qua_path.file_name().and_then(|n| n.to_str()) != Some("drill.qua") {
        return None;
    }
    let bytes = std::fs::read(qua_path).ok()?;
    let text = std::str::from_utf8(&bytes).ok()?;
    if !text.contains("rhythmsync, practice") {
        return None;
    }
    let parsed = rhythm_core::quaver::parse_chart(&bytes).ok()?;
    if parsed.creator != "RhythmSync" || parsed.map_id.is_some() || parsed.mapset_id.is_some() {
        return None;
    }
    let folder_name = dir.file_name()?.to_string_lossy().to_string();
    Some(QuaverClipInfo {
        folder_name,
        title: parsed.title,
        difficulty_name: parsed.difficulty_name,
        size_bytes: dir_size(dir),
    })
}

/// List all RhythmSync practice clip folders currently installed in `Quaver/Songs/`.
pub fn list_quaver_clips(quaver_dir: &Path) -> Vec<QuaverClipInfo> {
    let songs = quaver_dir.join("Songs");
    let Ok(rd) = std::fs::read_dir(&songs) else { return Vec::new() };
    let mut out: Vec<QuaverClipInfo> = rd
        .flatten()
        .filter_map(|e| inspect_verified_clip_dir(&e.path()))
        .collect();
    out.sort_by(|a, b| a.title.cmp(&b.title));
    out
}

/// Safely delete verified RhythmSync practice clips from `Quaver/Songs/` and clear matching
/// `.qp` archives in `practice_packs/`. Never writes to `quaver.db` (Quaver prunes missing
/// folders automatically on startup).
/// If `title_prefix` is given, only removes clips whose title begins with `"{title_prefix} [Drill "`
/// (avoiding prefix collisions like "Demo" vs "Demolition") and only removes matching `.qp` files.
pub fn cleanup_quaver_clips(quaver_dir: &Path, data_dir: &Path, title_prefix: Option<&str>) -> CleanupResult {
    let mut res = CleanupResult {
        removed_folders: 0,
        removed_packs: 0,
        removed_db_rows: 0,
        skipped_in_use: Vec::new(),
    };
    let songs = quaver_dir.join("Songs");
    let needle = title_prefix.map(|s| s.trim().to_ascii_lowercase()).filter(|s| !s.is_empty());
    let exact_drill_prefix = needle.as_ref().map(|n| format!("{n} [drill "));

    if let Ok(rd) = std::fs::read_dir(&songs) {
        for entry in rd.flatten() {
            let path = entry.path();
            let Some(info) = inspect_verified_clip_dir(&path) else { continue };
            if let Some(ref prefix) = exact_drill_prefix {
                if !info.title.to_ascii_lowercase().starts_with(prefix) {
                    continue;
                }
            }
            match std::fs::remove_dir_all(&path) {
                Ok(()) => {
                    res.removed_folders += 1;
                }
                Err(_) => {
                    res.skipped_in_use.push(info.title);
                }
            }
        }
    }

    // Clear leftover `.qp` files in RhythmSync's practice_packs folder (scoped when title_prefix is set).
    let packs = data_dir.join("practice_packs");
    let slug_prefix = needle.as_deref().map(slugify).filter(|s| !s.is_empty());
    if let Ok(rd) = std::fs::read_dir(&packs) {
        for entry in rd.flatten() {
            let p = entry.path();
            if !p.extension().is_some_and(|e| e.eq_ignore_ascii_case("qp")) {
                continue;
            }
            if let Some(ref sp) = slug_prefix {
                let stem = p.file_stem().and_then(|s| s.to_str()).unwrap_or("");
                if !stem.starts_with(&format!("{sp}-")) && stem != sp {
                    continue;
                }
            }
            if std::fs::remove_file(&p).is_ok() {
                res.removed_packs += 1;
            }
        }
    }

    res
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn wav_slicer_and_zip_roundtrip() {
        // Synthesize a 2-second 44.1kHz 16-bit mono PCM WAV.
        let sr = 44100u32;
        let samples = sr as usize * 2;
        let data_len = (samples * 2) as u32;
        let mut wav = Vec::with_capacity(44 + data_len as usize);
        wav.extend_from_slice(b"RIFF");
        wav.extend_from_slice(&(36 + data_len).to_le_bytes());
        wav.extend_from_slice(b"WAVEfmt ");
        wav.extend_from_slice(&16u32.to_le_bytes());
        wav.extend_from_slice(&1u16.to_le_bytes()); // PCM
        wav.extend_from_slice(&1u16.to_le_bytes()); // mono
        wav.extend_from_slice(&sr.to_le_bytes());
        wav.extend_from_slice(&(sr * 2).to_le_bytes());
        wav.extend_from_slice(&2u16.to_le_bytes()); // block align
        wav.extend_from_slice(&16u16.to_le_bytes()); // bits
        wav.extend_from_slice(b"data");
        wav.extend_from_slice(&data_len.to_le_bytes());
        wav.resize(44 + data_len as usize, 0);

        let (sliced, act_start, dur) = slice_wav(&wav, 500.0, 1500.0, 2).unwrap();
        assert!((act_start - 500.0).abs() < 1.0);
        assert!((dur - 1000.0).abs() < 1.0);
        assert_eq!(&sliced[0..4], b"RIFF");
        assert_eq!(sliced.len(), 44 + 44100 * 2 * 2);

        let zip = write_stored_zip(&[("drill.qua", b"Mode: Keys4\n"), ("clip.wav", &sliced)]).unwrap();
        assert_eq!(&zip[0..4], &0x0403_4B50u32.to_le_bytes());
        // EOCD signature near the end
        assert_eq!(&zip[zip.len() - 22..zip.len() - 18], &0x0605_4B50u32.to_le_bytes());
    }

    #[test]
    fn mp3_frame_slicer_handles_id3_xing_and_exact_frame_boundaries() {
        // Synthesize ID3v2 header + 1 Xing header frame + 100 MPEG1 Layer III 128kbps 44.1kHz frames.
        // Each MPEG1 Layer III frame @ 128kbps, 44100Hz, pad=0 is 417 bytes, 26.12245 ms.
        let frame_len = 417usize;
        let mut mp3 = Vec::new();
        // 10-byte ID3v2 header with 16-byte payload
        mp3.extend_from_slice(b"ID3\x03\x00\x00\x00\x00\x00\x10");
        mp3.resize(mp3.len() + 16, 0);
        // Leading Xing VBR info frame (header: 0xFF 0xFB 0x90 0x00 -> MPEG1, L3, 128kbps, 44.1kHz)
        let mut xing = vec![0u8; frame_len];
        xing[0..4].copy_from_slice(&[0xFF, 0xFB, 0x90, 0x00]);
        xing[36..40].copy_from_slice(b"Xing");
        mp3.extend_from_slice(&xing);
        // 100 real audio frames (~2612 ms)
        for i in 0..100u8 {
            let mut fr = vec![i; frame_len];
            fr[0..4].copy_from_slice(&[0xFF, 0xFB, 0x90, 0x00]);
            mp3.extend_from_slice(&fr);
        }
        let (sliced, act_start, dur) = slice_mp3(&mp3, 500.0, 1500.0, 2).unwrap();
        assert!((act_start - 496.3).abs() < 30.0, "actual start {act_start}");
        assert!((dur - 1018.8).abs() < 40.0, "dur {dur}");
        assert_eq!(sliced.len() % (frame_len * 2), 0);
        // Must not contain the skipped Xing frame
        assert!(!sliced.windows(4).any(|w| w == b"Xing"));
    }

    #[test]
    fn cleanup_only_deletes_verified_rhythmsync_clips_never_real_maps() {
        let root = std::env::temp_dir().join(format!("rhythmsync-cleanup-test-{}", std::process::id()));
        let songs = root.join("Songs");
        let data = root.join("data");
        let clip_dir = songs.join("demo-drill - 1");
        let real_dir = songs.join("Real Song");
        std::fs::create_dir_all(&clip_dir).unwrap();
        std::fs::create_dir_all(&real_dir).unwrap();
        std::fs::create_dir_all(data.join("practice_packs")).unwrap();

        let clip_qua = "Mode: Keys4\nTitle: Demo [Drill 0:10-0:30]\nCreator: RhythmSync\nMapId: -1\nMapSetId: -1\nTags: rhythmsync, practice, drill\nHitObjects:\n- StartTime: 500\n  Lane: 1\n";
        let real_qua = "Mode: Keys4\nTitle: Real Song\nCreator: Mapper\nMapId: 12345\nMapSetId: 99\nTags: electronic\nHitObjects:\n- StartTime: 500\n  Lane: 1\n";
        std::fs::write(clip_dir.join("drill.qua"), clip_qua).unwrap();
        std::fs::write(real_dir.join("12345.qua"), real_qua).unwrap();
        std::fs::write(data.join("practice_packs").join("leftover.qp"), b"PK").unwrap();

        assert_eq!(list_quaver_clips(&root).len(), 1);
        let res = cleanup_quaver_clips(&root, &data, None);
        assert_eq!(res.removed_folders, 1);
        assert_eq!(res.removed_packs, 1);
        assert!(!clip_dir.exists(), "verified clip folder should be deleted");
        assert!(real_dir.exists(), "real song folder must NEVER be touched");
        let _ = std::fs::remove_dir_all(&root);
    }

    #[test]
    fn zip_rejects_traversal_wav_rejects_adpcm_and_cleanup_avoids_prefix_collision() {
        assert!(write_stored_zip(&[("../evil.qua", b"x")]).is_err());
        assert!(write_stored_zip(&[("sub/file.qua", b"x")]).is_err());

        // ADPCM WAV (format tag 2) must return None instead of corrupt slicing.
        let mut adpcm = vec![0u8; 64];
        adpcm[0..4].copy_from_slice(b"RIFF");
        adpcm[8..12].copy_from_slice(b"WAVE");
        adpcm[12..16].copy_from_slice(b"fmt ");
        adpcm[16..20].copy_from_slice(&16u32.to_le_bytes());
        adpcm[20..22].copy_from_slice(&2u16.to_le_bytes()); // MS ADPCM
        adpcm[24..28].copy_from_slice(&44100u32.to_le_bytes());
        adpcm[32..34].copy_from_slice(&2u16.to_le_bytes());
        adpcm[36..40].copy_from_slice(b"data");
        adpcm[40..44].copy_from_slice(&20u32.to_le_bytes());
        assert!(slice_wav(&adpcm, 0.0, 500.0, 1).is_none());

        // Cleanup prefix "Demo" must NOT delete "Demolition [Drill ...]"
        let root = std::env::temp_dir().join(format!("rhythmsync-prefix-test-{}", std::process::id()));
        let songs = root.join("Songs");
        let data = root.join("data");
        let d1 = songs.join("demo-1");
        let d2 = songs.join("demolition-1");
        std::fs::create_dir_all(&d1).unwrap();
        std::fs::create_dir_all(&d2).unwrap();
        std::fs::create_dir_all(data.join("practice_packs")).unwrap();
        let mk_qua = |t: &str| format!("Mode: Keys4\nTitle: {t} [Drill 0:10-0:30]\nCreator: RhythmSync\nMapId: -1\nMapSetId: -1\nTags: rhythmsync, practice, drill\nHitObjects:\n- StartTime: 500\n  Lane: 1\n");
        std::fs::write(d1.join("drill.qua"), mk_qua("Demo")).unwrap();
        std::fs::write(d2.join("drill.qua"), mk_qua("Demolition")).unwrap();
        std::fs::write(data.join("practice_packs").join("demo-jacks-10-30x1-abcd1234.qp"), b"PK").unwrap();
        std::fs::write(data.join("practice_packs").join("demolition-jacks-10-30x1-ef012345.qp"), b"PK").unwrap();

        let res = cleanup_quaver_clips(&root, &data, Some("Demo"));
        assert_eq!(res.removed_folders, 1);
        assert_eq!(res.removed_packs, 1);
        assert!(!d1.exists());
        assert!(d2.exists(), "Demolition clip must not be deleted by Demo prefix");
        assert!(data.join("practice_packs").join("demolition-jacks-10-30x1-ef012345.qp").exists());
        let _ = std::fs::remove_dir_all(&root);
    }

    #[test]
    fn quaver_log_readiness_ignores_initialization_screen_and_waits_for_menu() {
        let init_only = "\
[9:48:14] - RUNTIME - IMPORTANT: Started IPC server on port: 43596
[9:48:17] - RUNTIME - IMPORTANT: Screen has been switched to type: `Initialization`
[9:48:17] - RUNTIME - IMPORTANT: Loading skin...
";
        assert!(
            !quaver_log_is_ready(init_only),
            "Initialization screen must NOT be treated as ready (fonts not loaded yet)"
        );

        let after_fonts_still_init = format!(
            "{init_only}[9:48:22] - RUNTIME - IMPORTANT: Loading fonts...\n[9:48:24] - RUNTIME - IMPORTANT: Game initialization task complete!\n"
        );
        assert!(!quaver_log_is_ready(&after_fonts_still_init));

        let menu_live = format!(
            "{after_fonts_still_init}[9:48:25] - RUNTIME - IMPORTANT: Screen has been switched to type: `Menu`\n"
        );
        assert!(quaver_log_is_ready(&menu_live));

        let select_live = "[9:48:30] - RUNTIME - IMPORTANT: Screen has been switched to type: `Select`\n";
        assert!(quaver_log_is_ready(select_live));
    }

    #[test]
    fn ogg_page_slicer_preserves_headers_rebases_granules_and_validates_crc() {
        let mut raw = Vec::new();
        // Page 0: BOS Vorbis identification header (44100 Hz)
        let mut id_hdr = vec![0u8; 30];
        id_hdr[0..7].copy_from_slice(b"\x01vorbis");
        id_hdr[12..16].copy_from_slice(&44100u32.to_le_bytes());
        write_ogg_page(&mut raw, 0x02, 0, 0x1234, 0, &[30], &id_hdr);
        // Page 1: Comment/setup header
        let setup_hdr = b"\x03vorbiscomment\x05vorbissetup";
        write_ogg_page(&mut raw, 0x00, 0, 0x1234, 1, &[setup_hdr.len() as u8], setup_hdr);
        // 10 audio pages, 0.5 s each (22050 samples per page -> 5.0 s total)
        for i in 1..=10u32 {
            let ht = if i == 10 { 0x04 } else { 0x00 };
            let payload = vec![i as u8; 64];
            write_ogg_page(&mut raw, ht, (i as i64) * 22050, 0x1234, i + 1, &[64], &payload);
        }

        let (sliced, act_start, dur) = slice_ogg(&raw, 1000.0, 3000.0, 2).expect("slice_ogg should succeed");
        assert!((act_start - 1000.0).abs() < 1.0, "act_start={act_start}");
        assert!((dur - 2000.0).abs() < 1.0, "dur={dur}");

        // Verify parsed output has 2 chained logical streams, valid CRCs, rebased granules, BOS/EOS flags.
        let out_pages = parse_ogg_pages(&sliced).expect("sliced Ogg must parse cleanly");
        assert_eq!(out_pages.len(), 2 * (2 + 4)); // 2 loops * (2 headers + 4 audio pages)
        assert_eq!(out_pages[0].header_type & 0x02, 0x02);
        assert_eq!(out_pages[2].granule, 22050); // rebased from 66150 - 44100
        assert_eq!(out_pages[5].header_type & 0x04, 0x04); // EOS on loop 1
        assert_eq!(out_pages[6].serial, 0x1235); // chained logical stream for loop 2
        assert_eq!(out_pages[6].header_type & 0x02, 0x02);
        // Verify CRC on page 0 directly
        let p0_len = 27 + 1 + 30;
        let mut p0_copy = sliced[..p0_len].to_vec();
        let stored_crc = u32::from_le_bytes(p0_copy[22..26].try_into().unwrap());
        p0_copy[22..26].copy_from_slice(&[0, 0, 0, 0]);
        assert_eq!(stored_crc, ogg_crc32(&p0_copy));
    }
}
