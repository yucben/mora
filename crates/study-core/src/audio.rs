//! Deep Module: Pure Rust WAV Codec, Waveform Peak Extraction, Clickless 15ms Cosine-Fade
//! Loop Slicing, Pitch-Preserved WSOLA Time-Stretch, and Pace-Normalized Fluency Analysis.

use crate::model::{
    compute_loop_window, CoreError, FluencyReport, LoopWindow, Segment, StructuredTip,
};
use std::f32::consts::PI;
use std::fs::File;
use std::io::{Cursor, Read, Seek, SeekFrom};
use std::path::Path;

#[derive(Debug, Clone)]
pub struct WavAudio {
    pub sample_rate: u32,
    pub samples: Vec<f32>, // mono normalized [-1.0, 1.0]
}

/// Locate PCM without decoding the rest of a recording. The data chunk may
/// follow metadata, and its length must be bounded by the actual file length.
struct PcmReader<R> {
    stream: R,
    sample_rate: u32,
    channels: u16,
    offset: u64,
    frames: u64,
    truncated: bool,
}

impl<R: Read + Seek> PcmReader<R> {
    fn open(mut stream: R) -> Result<Self, CoreError> {
        let length = stream.seek(SeekFrom::End(0))?;
        stream.rewind()?;
        let mut header = [0; 12];
        if length < 44 {
            return Err(CoreError::Parse("not a RIFF/WAVE file".into()));
        }
        stream.read_exact(&mut header)?;
        if &header[..4] != b"RIFF" || &header[8..] != b"WAVE" {
            return Err(CoreError::Parse("not a RIFF/WAVE file".into()));
        }

        // Streamed WAVs may use u32::MAX for unknown RIFF and data lengths.
        let declared = u32::from_le_bytes(header[4..8].try_into().unwrap());
        let mut truncated = declared != u32::MAX && u64::from(declared) + 8 > length;
        let mut pos = 12;
        let mut fmt = None;
        let mut data = None;
        while pos + 8 <= length {
            stream.seek(SeekFrom::Start(pos))?;
            let mut chunk = [0; 8];
            stream.read_exact(&mut chunk)?;
            let size = u32::from_le_bytes(chunk[4..].try_into().unwrap()) as u64;
            let start = pos + 8;
            let available = size.min(length - start);
            match &chunk[..4] {
                b"fmt " if available >= 16 => {
                    let mut bytes = [0; 16];
                    stream.read_exact(&mut bytes)?;
                    fmt = Some(bytes);
                }
                b"data" => {
                    truncated |= size != u64::from(u32::MAX) && size > available;
                    data = Some((start, available));
                }
                _ => {}
            }
            pos = start + size + (size & 1);
        }
        let fmt = fmt.ok_or_else(|| CoreError::Parse("missing WAV fmt chunk".into()))?;
        let format = u16::from_le_bytes([fmt[0], fmt[1]]);
        let channels = u16::from_le_bytes([fmt[2], fmt[3]]);
        let sample_rate = u32::from_le_bytes(fmt[4..8].try_into().unwrap());
        let bits = u16::from_le_bytes([fmt[14], fmt[15]]);
        if format != 1 || bits != 16 {
            return Err(CoreError::Parse(format!(
                "unsupported WAV format (format={format}, bits={bits}); 16-bit PCM required"
            )));
        }
        if channels == 0 || sample_rate == 0 {
            return Err(CoreError::Parse("invalid WAV fmt chunk (zero channels or sample rate)".into()));
        }
        let (offset, size) = data.ok_or_else(|| CoreError::Parse("missing WAV data chunk".into()))?;
        let stride = channels as u64 * 2;
        let frames = size / stride;
        truncated |= size % stride != 0;
        Ok(Self { stream, sample_rate, channels, offset, frames, truncated })
    }

    fn visit(&mut self, start: u64, end: u64, mut sample: impl FnMut(f32)) -> Result<(), CoreError> {
        let stride = self.channels as usize * 2;
        let mut remaining = end.saturating_sub(start) as usize;
        self.stream.seek(SeekFrom::Start(self.offset + start * stride as u64))?;
        let batch = (65536 / stride).max(1).min(remaining);
        let mut buffer = vec![0; batch * stride];
        while remaining > 0 {
            let count = remaining.min(batch);
            let bytes = &mut buffer[..count * stride];
            self.stream.read_exact(bytes)?;
            for frame in bytes.chunks_exact(stride) {
                let sum: f32 = frame.chunks_exact(2)
                    .map(|s| i16::from_le_bytes([s[0], s[1]]) as f32 / 32768.0)
                    .sum();
                sample(sum / self.channels as f32);
            }
            remaining -= count;
        }
        Ok(())
    }

    fn read(&mut self, start: u64, end: u64) -> Result<WavAudio, CoreError> {
        let mut samples = Vec::with_capacity(end.saturating_sub(start) as usize);
        self.visit(start, end, |value| samples.push(value))?;
        Ok(WavAudio { sample_rate: self.sample_rate, samples })
    }

    fn window(&mut self, win: LoopWindow) -> Result<WavAudio, CoreError> {
        let frame = |ms: u32| (ms as u64 * self.sample_rate as u64 / 1000).min(self.frames);
        self.read(frame(win.start_ms), frame(win.end_ms))
    }
}

fn pcm_duration_ms(frames: u64, sample_rate: u32) -> u32 {
    if sample_rate == 0 {
        return 0;
    }
    (frames * 1000 / sample_rate as u64) as u32
}

impl WavAudio {
    /// Restoration requires a complete, playable file. Normal reads can still
    /// use the available frames of a partial recording.
    pub(crate) fn validate_file(path: impl AsRef<Path>, last_end_ms: u32) -> Result<(), CoreError> {
        let reader = PcmReader::open(File::open(path)?)?;
        let duration = pcm_duration_ms(reader.frames, reader.sample_rate);
        if reader.truncated || reader.frames == 0 || last_end_ms > duration {
            return Err(CoreError::Parse("invalid or incomplete WAV".into()));
        }
        Ok(())
    }

    pub fn from_file(path: impl AsRef<Path>) -> Result<Self, CoreError> {
        let mut reader = PcmReader::open(File::open(path)?)?;
        reader.read(0, reader.frames)
    }

    pub fn from_bytes(bytes: &[u8]) -> Result<Self, CoreError> {
        let mut reader = PcmReader::open(Cursor::new(bytes))?;
        reader.read(0, reader.frames)
    }

    pub(crate) fn from_window(path: impl AsRef<Path>, win: LoopWindow) -> Result<Self, CoreError> {
        PcmReader::open(File::open(path)?)?.window(win)
    }

    pub(crate) fn from_selection(
        path: impl AsRef<Path>,
        select: impl FnOnce(u32) -> LoopWindow,
    ) -> Result<(LoopWindow, Self), CoreError> {
        let mut reader = PcmReader::open(File::open(path)?)?;
        let duration = pcm_duration_ms(reader.frames, reader.sample_rate);
        let win = select(duration);
        Ok((win, reader.window(win)?))
    }

    pub fn duration_ms(&self) -> u32 {
        pcm_duration_ms(self.samples.len() as u64, self.sample_rate)
    }
}

/// Encodes mono normalized `[-1.0, 1.0]` samples as a standard 16-bit PCM RIFF/WAVE buffer.
pub fn encode_wav_16bit(samples: &[f32], sr: u32) -> Vec<u8> {
    let data_bytes = (samples.len() * 2) as u32;
    let riff_size = 36u32.saturating_add(data_bytes);
    let byte_rate = sr.saturating_mul(2);
    let mut buf = Vec::with_capacity(44 + samples.len() * 2);

    buf.extend_from_slice(b"RIFF");
    buf.extend_from_slice(&riff_size.to_le_bytes());
    buf.extend_from_slice(b"WAVE");

    buf.extend_from_slice(b"fmt ");
    buf.extend_from_slice(&16u32.to_le_bytes()); // PCM fmt chunk size
    buf.extend_from_slice(&1u16.to_le_bytes()); // PCM format
    buf.extend_from_slice(&1u16.to_le_bytes()); // Mono
    buf.extend_from_slice(&sr.to_le_bytes());
    buf.extend_from_slice(&byte_rate.to_le_bytes());
    buf.extend_from_slice(&2u16.to_le_bytes()); // Block align
    buf.extend_from_slice(&16u16.to_le_bytes()); // Bits per sample

    buf.extend_from_slice(b"data");
    buf.extend_from_slice(&data_bytes.to_le_bytes());
    for &s in samples {
        let clamped = if s.is_finite() { s.clamp(-1.0, 1.0) } else { 0.0 };
        let q = (clamped * 32768.0).round().clamp(-32768.0, 32767.0) as i16;
        buf.extend_from_slice(&q.to_le_bytes());
    }
    buf
}

/// Extracts `bars` normalized RMS peak amplitudes in `[0.0, 1.0]` spanning the full buffer.
pub fn extract_waveform_peaks(samples: &[f32], bars: usize) -> Vec<f32> {
    let mut peaks = Vec::with_capacity(bars);
    for (start, end) in waveform_ranges(samples.len() as u64, bars) {
        peaks.push(rms(&samples[start as usize..end as usize]));
    }
    normalize(peaks)
}

/// Read one display column at a time instead of allocating an entire decoded track.
pub(crate) fn file_waveform(path: &Path, bars: usize) -> Result<Vec<f32>, CoreError> {
    let mut reader = PcmReader::open(File::open(path)?)?;
    let mut peaks = Vec::with_capacity(bars);
    for (start, end) in waveform_ranges(reader.frames, bars) {
        let mut sum = 0.0;
        reader.visit(start, end, |x| sum += x * x)?;
        peaks.push((sum / (end - start).max(1) as f32).sqrt());
    }
    Ok(normalize(peaks))
}

fn waveform_ranges(frames: u64, bars: usize) -> impl Iterator<Item = (u64, u64)> {
    let bars = bars as u64;
    (0..bars).map(move |i| {
        let start = i * frames / bars;
        let end = ((i + 1) * frames / bars).max(start + 1).min(frames);
        (start, end)
    })
}

fn rms(samples: &[f32]) -> f32 {
    let sum = samples.iter().fold(0.0, |sum, x| sum + x * x);
    (sum / samples.len().max(1) as f32).sqrt()
}

fn normalize(mut peaks: Vec<f32>) -> Vec<f32> {
    let max = peaks.iter().copied().fold(1e-6f32, f32::max);
    for peak in &mut peaks {
        *peak = (*peak / max).clamp(0.0, 1.0);
    }
    peaks
}

pub fn slice_raw_ms(samples: &[f32], sample_rate: u32, start_ms: u32, end_ms: u32) -> &[f32] {
    let s = (((start_ms as u64) * (sample_rate as u64)) / 1000) as usize;
    let e = (((end_ms as u64) * (sample_rate as u64)) / 1000) as usize;
    let s = s.min(samples.len());
    let e = e.min(samples.len());
    if e <= s {
        return &[];
    }
    &samples[s..e]
}

/// Applies raised-cosine fade-in and fade-out in place so loop edges start and end cleanly at 0.
pub fn apply_cosine_fade(samples: &mut [f32], sample_rate: u32, fade_ms: u16) {
    if samples.is_empty() || fade_ms == 0 {
        return;
    }
    let fade_n = ((((fade_ms as u64) * (sample_rate as u64)) / 1000) as usize).min(samples.len() / 2);
    if fade_n == 0 {
        return;
    }
    let len = samples.len();
    for i in 0..fade_n {
        let gain = 0.5 * (1.0 - (PI * (i as f32) / (fade_n as f32)).cos());
        samples[i] *= gain;
        samples[len - 1 - i] *= gain;
    }
}

/// Slices a sample-accurate loop window and applies a smooth raised-cosine fade-in/out.
pub fn slice_loop_with_fade(
    samples: &[f32],
    sample_rate: u32,
    start_ms: u32,
    end_ms: u32,
    fade_ms: u16,
) -> Vec<f32> {
    let mut out = slice_raw_ms(samples, sample_rate, start_ms, end_ms).to_vec();
    apply_cosine_fade(&mut out, sample_rate, fade_ms);
    out
}

/// Computes midpoint-clamped loop bounds for `segments[idx]` and slices clickless faded PCM.
pub fn slice_segment_loop(
    samples: &[f32],
    sample_rate: u32,
    segments: &[Segment],
    idx: usize,
    pad_start_ms: u32,
    pad_end_ms: u32,
    fade_ms: u16,
) -> Option<(LoopWindow, Vec<f32>)> {
    let clip_duration_ms = if sample_rate > 0 {
        ((samples.len() as u64 * 1000) / (sample_rate as u64)) as u32
    } else {
        0
    };
    let win = compute_loop_window(segments, idx, clip_duration_ms, pad_start_ms, pad_end_ms)?;
    let pcm = slice_loop_with_fade(samples, sample_rate, win.start_ms, win.end_ms, fade_ms);
    Some((win, pcm))
}

/// Pitch-preserved WSOLA (Waveform Similarity Overlap-Add) time-stretch for `speed` in `0.7..=1.3`.
///
/// Uses 32ms periodic Hann windows at 50% overlap (exact COLA) and normalized cross-correlation
/// over a ±12ms tolerance window to lock glottal pitch periods in phase.
pub fn time_stretch_ola(samples: &[f32], speed: f32, sr: u32) -> Vec<f32> {
    let speed = speed.clamp(0.7, 1.3);
    if samples.is_empty() || sr == 0 || (speed - 1.0).abs() <= 0.01 {
        return samples.to_vec();
    }

    let mut win_len = (((sr as usize) * 32) / 1000).max(64);
    if win_len % 2 != 0 {
        win_len += 1;
    }
    if samples.len() <= win_len {
        return samples.to_vec();
    }

    let hop_s = win_len / 2;
    let hop_a = (hop_s as f32) * speed;
    let max_delta = (((sr as usize) * 12) / 1000).max(16);

    let hann: Vec<f32> = (0..win_len)
        .map(|i| 0.5 * (1.0 - (2.0 * PI * (i as f32) / (win_len as f32)).cos()))
        .collect();

    let target_len = ((samples.len() as f32) / speed).round().max(1.0) as usize;
    let mut out = vec![0.0f32; target_len + win_len];
    let mut norm = vec![0.0f32; target_len + win_len];

    // Place initial frame at position 0.
    for i in 0..win_len {
        out[i] += samples[i] * hann[i];
        norm[i] += hann[i];
    }

    let mut prev_src_pos = 0usize;
    let max_src_start = samples.len() - win_len;
    let mut k = 1usize;

    loop {
        let out_pos = k * hop_s;
        if out_pos >= target_len {
            break;
        }
        let raw_nom = ((k as f32) * hop_a).round() as usize;
        let is_tail = raw_nom > max_src_start;
        let nom_pos = raw_nom.min(max_src_start);

        let nat_pos = (prev_src_pos + hop_s).min(max_src_start);
        let search_lo = nom_pos.saturating_sub(max_delta);
        let search_hi = (nom_pos + max_delta).min(max_src_start);

        let best_pos = find_best_wsola_offset(samples, nat_pos, search_lo, search_hi, hop_s);

        for i in 0..win_len {
            out[out_pos + i] += samples[best_pos + i] * hann[i];
            norm[out_pos + i] += hann[i];
        }

        prev_src_pos = best_pos;
        if is_tail {
            break;
        }
        k += 1;
    }

    for i in 0..target_len {
        if norm[i] > 1e-4 {
            out[i] = (out[i] / norm[i]).clamp(-1.0, 1.0);
        } else {
            out[i] = 0.0;
        }
    }
    out.truncate(target_len);
    out
}

fn find_best_wsola_offset(
    samples: &[f32],
    nat_pos: usize,
    search_lo: usize,
    search_hi: usize,
    corr_len: usize,
) -> usize {
    if search_lo >= search_hi {
        return search_lo;
    }
    let nat = &samples[nat_pos..nat_pos + corr_len];
    let nat_energy: f32 = nat.iter().map(|&x| x * x).sum();
    if nat_energy < 1e-7 {
        return (search_lo + search_hi) / 2;
    }

    let score_at = |cand: usize| -> f32 {
        let sl = &samples[cand..cand + corr_len];
        let mut dot = 0.0f32;
        let mut e = 0.0f32;
        for i in 0..corr_len {
            dot += nat[i] * sl[i];
            e += sl[i] * sl[i];
        }
        if e < 1e-7 {
            -1.0
        } else {
            dot / e.sqrt()
        }
    };

    // Coarse sweep (step 4) followed by fine ±3 sample search for speed + exact lock.
    let mut best_pos = search_lo;
    let mut best_score = f32::NEG_INFINITY;
    let mut cand = search_lo;
    while cand <= search_hi {
        let sc = score_at(cand);
        if sc > best_score {
            best_score = sc;
            best_pos = cand;
        }
        cand += 4;
    }
    if search_hi > best_pos && (search_hi - search_lo) % 4 != 0 {
        let sc = score_at(search_hi);
        if sc > best_score {
            best_score = sc;
            best_pos = search_hi;
        }
    }

    let refine_lo = best_pos.saturating_sub(3).max(search_lo);
    let refine_hi = (best_pos + 3).min(search_hi);
    for c in refine_lo..=refine_hi {
        let sc = score_at(c);
        if sc > best_score {
            best_score = sc;
            best_pos = c;
        }
    }

    best_pos
}

/// Renders a midpoint-clamped, optionally WSOLA-stretched, 15ms cosine-faded segment WAV.
pub fn render_segment_wav(
    audio: &WavAudio,
    segments: &[Segment],
    idx: usize,
    speed: f32,
    pad_start_ms: u32,
    pad_end_ms: u32,
) -> Option<Vec<u8>> {
    let win = compute_loop_window(
        segments,
        idx,
        audio.duration_ms(),
        pad_start_ms,
        pad_end_ms,
    )?;
    let raw = slice_raw_ms(&audio.samples, audio.sample_rate, win.start_ms, win.end_ms);
    Some(render_loop_wav(raw, speed, audio.sample_rate))
}

pub fn render_loop_wav(raw: &[f32], speed: f32, sample_rate: u32) -> Vec<u8> {
    let mut pcm = time_stretch_ola(raw, speed, sample_rate);
    apply_cosine_fade(&mut pcm, sample_rate, 15);
    encode_wav_16bit(&pcm, sample_rate)
}

/// Linear resampler used when browser microphone sample rate differs from clip WAV sample rate.
pub fn resample_linear(samples: &[f32], from_sr: u32, to_sr: u32) -> Vec<f32> {
    if samples.is_empty() || from_sr == 0 || to_sr == 0 || from_sr == to_sr {
        return samples.to_vec();
    }
    let ratio = (to_sr as f64) / (from_sr as f64);
    let out_len = ((samples.len() as f64) * ratio).round().max(1.0) as usize;
    let mut out = Vec::with_capacity(out_len);
    for i in 0..out_len {
        let src_pos = (i as f64) / ratio;
        let idx = src_pos.floor() as usize;
        let frac = (src_pos - (idx as f64)) as f32;
        let a = samples[idx.min(samples.len() - 1)];
        let b = samples[(idx + 1).min(samples.len() - 1)];
        out.push(a + (b - a) * frac);
    }
    out
}

fn frame_rms(samples: &[f32], sr: u32, frame_ms: u32) -> (Vec<f32>, f32) {
    let step = ((sr * frame_ms) / 1000).max(1) as usize;
    let n = samples.len() / step;
    let mut out = Vec::with_capacity(n);
    for i in 0..n {
        let sl = &samples[i * step..(i + 1) * step];
        let sum_sq: f32 = sl.iter().map(|x| x * x).sum();
        out.push((sum_sq / (step as f32) + 1e-10).sqrt());
    }
    (out, (frame_ms as f32) / 1000.0)
}

fn percentile(vals: &[f32], p: f32) -> f32 {
    if vals.is_empty() {
        return 0.0;
    }
    let mut sorted = vals.to_vec();
    sorted.sort_by(|a, b| a.total_cmp(b));
    let idx = (((sorted.len() - 1) as f32) * p).round() as usize;
    sorted[idx.min(sorted.len() - 1)]
}

/// Keep the complete span between the first and last sustained sounds.
fn speech_span(samples: &[f32], sr: u32) -> &[f32] {
    let (rms, _) = frame_rms(samples, sr, 10);
    if rms.len() < 2 {
        return samples;
    }
    // Leave some headroom over the room tone. Either edge can contain
    // speech, so cap the gate at -46 dBFS and below the loud syllables
    // even on low-gain microphones. Use the same floor as internal_pauses.
    let room = rms[0].max(rms[rms.len() - 1]);
    let threshold = (room * 1.5)
        .min(0.005)
        .min(percentile(&rms, 0.98) * 0.30)
        .max(1e-4 / 0.16);
    let audible = |pair: &[f32]| pair.iter().all(|&level| level >= threshold);
    let Some(first) = rms.windows(2).position(audible) else {
        // Let the existing silence check report empty or inaudible attempts.
        return samples;
    };
    let last = rms.windows(2).rposition(audible).unwrap_or(first) + 2;
    let step = (sr / 100).max(1) as usize;
    let end = if last == rms.len() {
        samples.len()
    } else {
        last * step
    };
    &samples[first * step..end]
}

fn internal_pauses(samples: &[f32], sr: u32, min_pause_s: f32) -> (Vec<f32>, f32) {
    let (rms, dt) = frame_rms(samples, sr, 20);
    if rms.len() < 4 {
        return (vec![], 0.0);
    }
    let thresh = percentile(&rms, 0.75) * 0.16;
    if thresh < 1e-4 {
        return (vec![], 0.0);
    }
    let active: Vec<bool> = rms.iter().map(|&v| v >= thresh).collect();
    let Some(first) = active.iter().position(|&b| b) else {
        return (vec![], 0.0);
    };
    let last = active.iter().rposition(|&b| b).unwrap_or(first);
    if last <= first {
        return (vec![], 0.0);
    }
    let sub = &active[first..=last];
    let art_ratio = (sub.iter().filter(|&&b| b).count() as f32) / (sub.len() as f32);

    let mut pauses = Vec::new();
    let mut i = 0;
    while i < sub.len() {
        if !sub[i] {
            let mut j = i;
            while j < sub.len() && !sub[j] {
                j += 1;
            }
            let dur = ((j - i) as f32) * dt;
            if dur >= min_pause_s {
                pauses.push(dur);
            }
            i = j;
        } else {
            i += 1;
        }
    }
    (pauses, art_ratio)
}

pub fn envelope_dtw(ref_pcm: &[f32], hyp_pcm: &[f32], sr: u32) -> f32 {
    fn norm_log_env(pcm: &[f32], sr: u32) -> Vec<f32> {
        let (env, _) = frame_rms(pcm, sr, 40);
        if env.is_empty() {
            return vec![0.0];
        }
        let mean = env.iter().sum::<f32>() / (env.len() as f32) + 1e-8;
        let logv: Vec<f32> = env.iter().map(|&v| (1.0 + v / mean).ln()).collect();
        let lm = logv.iter().sum::<f32>() / (logv.len() as f32);
        let var = logv.iter().map(|&v| (v - lm) * (v - lm)).sum::<f32>() / (logv.len() as f32);
        let std = var.sqrt() + 1e-6;
        logv.into_iter().map(|v| (v - lm) / std).collect()
    }

    let r = norm_log_env(ref_pcm, sr);
    let h = norm_log_env(hyp_pcm, sr);
    let (n, m) = (r.len(), h.len());
    let mut prev = vec![f32::INFINITY; m + 1];
    let mut cur = vec![f32::INFINITY; m + 1];
    prev[0] = 0.0;
    for i in 1..=n {
        cur[0] = f32::INFINITY;
        for j in 1..=m {
            let cost = (r[i - 1] - h[j - 1]).abs();
            cur[j] = cost + prev[j].min(cur[j - 1]).min(prev[j - 1]);
        }
        std::mem::swap(&mut prev, &mut cur);
    }
    prev[m] / ((n + m) as f32)
}

/// Pace-normalized acoustic fluency verification (same sample rate).
pub fn analyze_fluency(ref_pcm: &[f32], hyp_pcm: &[f32], sr: u32) -> FluencyReport {
    if hyp_pcm.is_empty() {
        let empty = StructuredTip {
            code: "empty_recording".into(),
            args: vec![],
            text: "EMPTY_RECORDING".into(),
        };
        return FluencyReport {
            pace_ratio: 0.0,
            ref_articulation_ratio: 0.0,
            hyp_articulation_ratio: 0.0,
            extra_stalls: 0,
            extra_micro_pauses: 0,
            rhythm_dtw: 1.0,
            passed: false,
            flags: vec![empty.text.clone()],
            structured_flags: vec![empty],
        };
    }

    // Compare the same spoken interval for pace, pauses and rhythm. These
    // borrowed slices leave both complete recordings available for replay.
    let ref_pcm = speech_span(ref_pcm, sr);
    let hyp_pcm = speech_span(hyp_pcm, sr);
    let (ref_pauses, ref_art) = internal_pauses(ref_pcm, sr, 0.20);
    let (hyp_pauses, hyp_art) = internal_pauses(hyp_pcm, sr, 0.20);
    let pace_ratio = (hyp_pcm.len() as f32) / (ref_pcm.len().max(1) as f32);
    let stall_thresh = 0.45 * pace_ratio.max(1.0);

    let ref_stalls = ref_pauses.iter().filter(|&&p| p >= 0.45).count();
    let hyp_stalls = hyp_pauses.iter().filter(|&&p| p >= stall_thresh).count();
    let extra_stalls = hyp_stalls.saturating_sub(ref_stalls);
    let extra_micro_pauses = hyp_pauses.len().saturating_sub(ref_pauses.len());
    let art_drop = ref_art - hyp_art;
    let rhythm_dtw = envelope_dtw(ref_pcm, hyp_pcm, sr);

    let mut structured_flags = Vec::new();
    if hyp_art == 0.0 {
        structured_flags.push(StructuredTip {
            code: "silent_recording".into(),
            args: vec![],
            text: "SILENT_RECORDING".into(),
        });
    }
    if extra_stalls >= 1 {
        structured_flags.push(StructuredTip {
            code: "hesitation_stall".into(),
            args: vec![extra_stalls.to_string()],
            text: format!("HESITATION_STALL(+{extra_stalls})"),
        });
    }
    if extra_micro_pauses >= 3 && art_drop >= 0.06 {
        structured_flags.push(StructuredTip {
            code: "choppy_delivery".into(),
            args: vec![extra_micro_pauses.to_string()],
            text: format!("CHOPPY_DELIVERY(+{extra_micro_pauses} pauses)"),
        });
    }
    if !(0.70..=1.45).contains(&pace_ratio) {
        let ratio_str = format!("{pace_ratio:.2}");
        structured_flags.push(StructuredTip {
            code: "pace_deviation".into(),
            text: format!("PACE_DEVIATION({ratio_str}x)"),
            args: vec![ratio_str],
        });
    }
    if rhythm_dtw > 0.36 {
        let dtw_str = format!("{rhythm_dtw:.3}");
        structured_flags.push(StructuredTip {
            code: "rhythm_drift".into(),
            text: format!("RHYTHM_DRIFT({dtw_str})"),
            args: vec![dtw_str],
        });
    }

    let flags: Vec<String> = structured_flags.iter().map(|f| f.text.clone()).collect();

    FluencyReport {
        pace_ratio,
        ref_articulation_ratio: ref_art,
        hyp_articulation_ratio: hyp_art,
        extra_stalls,
        extra_micro_pauses,
        rhythm_dtw,
        passed: flags.is_empty(),
        flags,
        structured_flags,
    }
}

/// Fluency verification when recording sample rate differs from reference clip sample rate.
pub fn analyze_fluency_with_rates(
    ref_pcm: &[f32],
    ref_sr: u32,
    hyp_pcm: &[f32],
    hyp_sr: u32,
) -> FluencyReport {
    if hyp_sr == ref_sr {
        analyze_fluency(ref_pcm, hyp_pcm, ref_sr)
    } else {
        let resampled = resample_linear(hyp_pcm, hyp_sr, ref_sr);
        analyze_fluency(ref_pcm, &resampled, ref_sr)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn estimate_freq_zcr(samples: &[f32], sr: u32) -> f32 {
        let start = samples.len() / 5;
        let end = (samples.len() * 4) / 5;
        let mut crossings = 0usize;
        for w in samples[start..end].windows(2) {
            if (w[0] <= 0.0 && w[1] > 0.0) || (w[0] >= 0.0 && w[1] < 0.0) {
                crossings += 1;
            }
        }
        let dur_s = ((end - start) as f32) / (sr as f32);
        (crossings as f32) / (2.0 * dur_s)
    }

    #[test]
    fn seek_handles_odd_metadata_stereo_and_partial_last_frame() {
        let mut wav = encode_wav_16bit(&[0.5, -0.5, 0.25, 0.75, 0.125, 0.375, 0.75], 1000);
        wav[22..24].copy_from_slice(&2u16.to_le_bytes());
        wav[28..32].copy_from_slice(&4000u32.to_le_bytes());
        wav[32..34].copy_from_slice(&4u16.to_le_bytes());
        wav.splice(36..36, *b"JUNK\x01\0\0\0x\0");
        let size = (wav.len() - 8) as u32;
        wav[4..8].copy_from_slice(&size.to_le_bytes());
        let mut reader = PcmReader::open(Cursor::new(wav)).unwrap();
        let part = reader.window(LoopWindow { start_ms: 1, end_ms: 99 }).unwrap();
        assert_eq!(part.samples, [0.5, 0.25]);
        assert!(reader.window(LoopWindow { start_ms: 9, end_ms: 10 }).unwrap().samples.is_empty());
    }

    #[test]
    fn reading_a_loop_skips_unrelated_audio() {
        struct Counted(Cursor<Vec<u8>>, usize);
        impl Read for Counted {
            fn read(&mut self, buf: &mut [u8]) -> std::io::Result<usize> {
                let n = self.0.read(buf)?;
                self.1 += n;
                Ok(n)
            }
        }
        impl Seek for Counted {
            fn seek(&mut self, pos: SeekFrom) -> std::io::Result<u64> {
                self.0.seek(pos)
            }
        }
        let bytes = encode_wav_16bit(&vec![0.5; 160_000], 16_000);
        let mut reader = PcmReader::open(Counted(Cursor::new(bytes), 0)).unwrap();
        let part = reader.window(LoopWindow { start_ms: 9010, end_ms: 9110 }).unwrap();
        assert_eq!(part.samples.len(), 1600);
        assert_eq!(reader.stream.1, 44 + 3200);
    }

    #[test]
    fn wav_16bit_encode_decode_roundtrip_is_accurate() {
        let sr = 16_000u32;
        let original: Vec<f32> = (0..1600)
            .map(|i| (2.0 * PI * 440.0 * (i as f32) / (sr as f32)).sin() * 0.75)
            .collect();
        let bytes = encode_wav_16bit(&original, sr);
        assert_eq!(&bytes[0..4], b"RIFF");
        assert_eq!(&bytes[8..12], b"WAVE");
        assert_eq!(bytes.len(), 44 + original.len() * 2);

        let decoded = WavAudio::from_bytes(&bytes).expect("valid wav");
        assert_eq!(decoded.sample_rate, sr);
        assert_eq!(decoded.samples.len(), original.len());
        let max_err = original
            .iter()
            .zip(decoded.samples.iter())
            .map(|(a, b)| (a - b).abs())
            .fold(0.0f32, f32::max);
        assert!(max_err < 1.0 / 32768.0 + 1e-6, "max quantization err {max_err}");
    }

    #[test]
    fn fade_slice_starts_and_ends_at_zero_preventing_clicks() {
        let dc_wave = vec![0.8f32; 16_000];
        let sliced = slice_loop_with_fade(&dc_wave, 16_000, 100, 600, 15);
        assert_eq!(sliced.len(), 8_000);
        assert!(sliced[0].abs() < 1e-5, "start sample must be faded to zero");
        assert!(
            sliced[sliced.len() - 1].abs() < 1e-5,
            "end sample must be faded to zero"
        );
        assert!((sliced[4_000] - 0.8).abs() < 1e-5);
    }

    #[test]
    fn wsola_time_stretch_changes_duration_while_preserving_pitch() {
        let sr = 16_000u32;
        let freq = 220.0f32;
        let tone: Vec<f32> = (0..sr * 2)
            .map(|i| (2.0 * PI * freq * (i as f32) / (sr as f32)).sin() * 0.6)
            .collect();

        for speed in [0.75f32, 1.25f32] {
            let stretched = time_stretch_ola(&tone, speed, sr);
            let expected_len = ((tone.len() as f32) / speed).round();
            let len_err = ((stretched.len() as f32) - expected_len).abs() / expected_len;
            assert!(
                len_err < 0.02,
                "speed {speed}: length err {len_err} (got {}, expected {expected_len})",
                stretched.len()
            );

            let measured_freq = estimate_freq_zcr(&stretched, sr);
            let pitch_err = (measured_freq - freq).abs() / freq;
            assert!(
                pitch_err < 0.03,
                "speed {speed}: pitch drifted to {measured_freq:.1}Hz (expected {freq}Hz)"
            );
            assert!(stretched.iter().all(|s| s.is_finite()));
        }
    }

    #[test]
    fn waveform_peaks_returns_exact_bar_count() {
        let sr = 16_000u32;
        let tone: Vec<f32> = (0..sr)
            .map(|i| ((i as f32) * 0.05).sin() * 0.5)
            .collect();
        let peaks = extract_waveform_peaks(&tone, 240);
        assert_eq!(peaks.len(), 240);
        assert!(peaks.iter().all(|&p| (0.0..=1.0).contains(&p)));
    }

    #[test]
    fn fluency_compares_speech_even_with_different_record_button_timing() {
        // Quiet sounds at both ends are much softer than the stressed middle.
        let sr = 16_000;
        let speech: Vec<f32> = (0..6720)
            .map(|i| {
                let gain = if (1280..5440).contains(&i) {
                    0.3
                } else {
                    0.008
                };
                (i as f32 * 0.08).sin() * gain
            })
            .collect();
        for noise in [0.0, 0.002] {
            let mut take = vec![0.0; 19_200];
            take.extend_from_slice(&speech);
            take.resize(take.len() + 9600, noise);
            assert_eq!(speech_span(&take, sr), speech);
            for (reference, recording) in [(&speech, &take), (&take, &speech)] {
                let report = analyze_fluency(reference, recording, sr);
                assert!(report.passed, "{report:?}");
                assert!((report.pace_ratio - 1.0).abs() < 0.01);
                assert!(report.rhythm_dtw < 0.01);
            }
        }
    }

    #[test]
    fn fluency_handles_a_quiet_microphone_over_room_tone() {
        let sr = 16_000;
        let original: Vec<f32> = (0..sr).map(|i| (i as f32 * 0.08).sin() * 0.25).collect();
        let room: Vec<f32> = (0..9600).map(|i| (i as f32 * 0.05).sin() * 0.004).collect();
        let mut take = room.clone();
        take.extend(original.iter().map(|s| s * 0.1));
        take.extend(room);
        let report = analyze_fluency(&original, &take, sr);
        assert!((report.pace_ratio - 1.0).abs() < 0.01);
        assert!(report.passed, "{report:?}");
    }

    #[test]
    fn fluency_still_flags_changed_delivery_after_trimming() {
        let sr = 16_000;
        let original: Vec<f32> = (0..sr).map(|i| (i as f32 * 0.08).sin() * 0.25).collect();
        for (length, ratio) in [(9600, 0.6), (25_600, 1.6)] {
            let mut take = vec![0.0; 3200];
            take.extend(original.iter().copied().cycle().take(length));
            take.resize(take.len() + 3200, 0.0);
            let report = analyze_fluency(&original, &take, sr);
            assert!(!report.passed);
            assert!((report.pace_ratio - ratio).abs() < 0.01);
            assert!(report
                .structured_flags
                .iter()
                .any(|f| f.code == "pace_deviation"));
        }
    }

    #[test]
    fn fluency_catches_mid_clause_stall_on_synthetic_speech() {
        let sr = 16_000u32;
        let ref_sig: Vec<f32> = (0..sr * 3)
            .map(|i| ((i as f32) * 0.08).sin() * 0.4)
            .collect();
        let mut hyp_sig = ref_sig[..sr as usize].to_vec();
        hyp_sig.extend(vec![0.0f32; (sr as usize * 6) / 10]);
        hyp_sig.extend_from_slice(&ref_sig[sr as usize..]);

        let rep = analyze_fluency(&ref_sig, &hyp_sig, sr);
        assert!(!rep.passed, "Must catch 600ms mid-clause hesitation stall");
        assert_eq!(rep.extra_stalls, 1);
        let stall_flag = rep
            .structured_flags
            .iter()
            .find(|f| f.code == "hesitation_stall")
            .expect("hesitation_stall structured flag");
        assert_eq!(stall_flag.args, vec!["1"]);
        assert_eq!(stall_flag.text, "HESITATION_STALL(+1)");
        let flag_texts: Vec<String> = rep.structured_flags.iter().map(|f| f.text.clone()).collect();
        assert_eq!(rep.flags, flag_texts);
    }

    #[test]
    fn fluency_emits_structured_flags_for_empty_and_silent_recordings() {
        let sr = 16_000u32;
        let ref_sig: Vec<f32> = (0..sr)
            .map(|i| ((i as f32) * 0.08).sin() * 0.4)
            .collect();

        let empty_rep = analyze_fluency(&ref_sig, &[], sr);
        assert!(!empty_rep.passed);
        assert_eq!(empty_rep.flags, vec!["EMPTY_RECORDING"]);
        assert_eq!(
            empty_rep.structured_flags,
            vec![StructuredTip {
                code: "empty_recording".into(),
                args: vec![],
                text: "EMPTY_RECORDING".into(),
            }]
        );

        let silent_2x = vec![0.0f32; (sr * 2) as usize];
        let silent_rep = analyze_fluency(&ref_sig, &silent_2x, sr);
        assert!(!silent_rep.passed);
        assert!(silent_rep.structured_flags.iter().any(|f| {
            f.code == "silent_recording" && f.args.is_empty() && f.text == "SILENT_RECORDING"
        }));
        assert!(silent_rep.structured_flags.iter().any(|f| {
            f.code == "pace_deviation"
                && f.args == vec!["2.00"]
                && f.text == "PACE_DEVIATION(2.00x)"
        }));
        let flag_texts: Vec<String> = silent_rep
            .structured_flags
            .iter()
            .map(|f| f.text.clone())
            .collect();
        assert_eq!(silent_rep.flags, flag_texts);
    }

    #[test]
    fn fluency_with_different_sample_rates_normalizes_pace() {
        let ref_sig: Vec<f32> = (0..16_000 * 2)
            .map(|i| (2.0 * PI * 200.0 * (i as f32) / 16_000.0).sin() * 0.5)
            .collect();
        let hyp_48k: Vec<f32> = (0..48_000 * 2)
            .map(|i| (2.0 * PI * 200.0 * (i as f32) / 48_000.0).sin() * 0.5)
            .collect();
        let rep = analyze_fluency_with_rates(&ref_sig, 16_000, &hyp_48k, 48_000);
        assert!(
            (rep.pace_ratio - 1.0).abs() < 0.05,
            "expected ~1.0 pace ratio across 16k/48k, got {}",
            rep.pace_ratio
        );
        assert!(rep.passed, "identical duration signal should pass: {:?}", rep.flags);
    }
}
