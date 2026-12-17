//! Deep Module: Pure Rust WAV Codec, Waveform Peak Extraction, Clickless 15ms Cosine-Fade
//! Loop Slicing, Pitch-Preserved WSOLA Time-Stretch, and Pace-Normalized Fluency Analysis.

use crate::model::{
    compute_loop_window, CoreError, FluencyReport, LoopWindow, Segment, StructuredTip,
};
use std::f32::consts::PI;
use std::fs::File;
use std::io::Read;
use std::path::Path;

#[derive(Debug, Clone)]
pub struct WavAudio {
    pub sample_rate: u32,
    pub samples: Vec<f32>, // mono normalized [-1.0, 1.0]
}

impl WavAudio {
    pub fn from_file(path: impl AsRef<Path>) -> Result<Self, CoreError> {
        let mut bytes = Vec::new();
        File::open(path)?.read_to_end(&mut bytes)?;
        Self::from_bytes(&bytes)
    }

    pub fn from_bytes(bytes: &[u8]) -> Result<Self, CoreError> {
        if bytes.len() < 44 || &bytes[0..4] != b"RIFF" || &bytes[8..12] != b"WAVE" {
            return Err(CoreError::Parse("not a RIFF/WAVE file".into()));
        }
        let mut pos = 12usize;
        let mut audio_format = 1u16;
        let mut sample_rate = 0u32;
        let mut channels = 0u16;
        let mut bits_per_sample = 0u16;
        let mut data_slice: Option<&[u8]> = None;

        while pos + 8 <= bytes.len() {
            let chunk_id = &bytes[pos..pos + 4];
            let chunk_size =
                u32::from_le_bytes(bytes[pos + 4..pos + 8].try_into().unwrap()) as usize;
            let body_start = pos + 8;
            let body_end = body_start.saturating_add(chunk_size).min(bytes.len());
            if chunk_id == b"fmt " && body_end - body_start >= 16 {
                audio_format =
                    u16::from_le_bytes(bytes[body_start..body_start + 2].try_into().unwrap());
                channels =
                    u16::from_le_bytes(bytes[body_start + 2..body_start + 4].try_into().unwrap());
                sample_rate =
                    u32::from_le_bytes(bytes[body_start + 4..body_start + 8].try_into().unwrap());
                bits_per_sample = u16::from_le_bytes(
                    bytes[body_start + 14..body_start + 16].try_into().unwrap(),
                );
            } else if chunk_id == b"data" {
                data_slice = Some(&bytes[body_start..body_end]);
            }
            pos = body_end.saturating_add(chunk_size & 1);
        }

        if audio_format != 1 || bits_per_sample != 16 {
            return Err(CoreError::Parse(format!(
                "unsupported WAV format (format={audio_format}, bits={bits_per_sample}); 16-bit PCM required"
            )));
        }
        if channels == 0 || sample_rate == 0 {
            return Err(CoreError::Parse(
                "invalid WAV fmt chunk (zero channels or sample rate)".into(),
            ));
        }

        let raw = data_slice.ok_or_else(|| CoreError::Parse("missing WAV data chunk".into()))?;
        let frame_stride = (channels as usize) * 2;
        let n_frames = raw.len() / frame_stride;
        let mut samples = Vec::with_capacity(n_frames);
        for f in 0..n_frames {
            let base = f * frame_stride;
            let mut sum = 0.0f32;
            for ch in 0..(channels as usize) {
                let s = i16::from_le_bytes([raw[base + ch * 2], raw[base + ch * 2 + 1]]);
                sum += (s as f32) / 32768.0;
            }
            samples.push(sum / (channels as f32));
        }
        Ok(Self {
            sample_rate,
            samples,
        })
    }

    pub fn duration_ms(&self) -> u32 {
        if self.sample_rate == 0 {
            return 0;
        }
        ((self.samples.len() as u64 * 1000) / (self.sample_rate as u64)) as u32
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
    if bars == 0 {
        return vec![];
    }
    if samples.is_empty() {
        return vec![0.0; bars];
    }
    let len = samples.len() as u64;
    let bars_u64 = bars as u64;
    let mut peaks = Vec::with_capacity(bars);
    let mut global_max = 1e-6f32;
    for b in 0..bars {
        let start = ((b as u64 * len) / bars_u64) as usize;
        let end = ((((b as u64 + 1) * len) / bars_u64) as usize)
            .max(start + 1)
            .min(samples.len());
        if start >= samples.len() {
            peaks.push(0.0);
            continue;
        }
        let mut sum_sq = 0.0f32;
        for &s in &samples[start..end] {
            sum_sq += s * s;
        }
        let rms = (sum_sq / ((end - start) as f32)).sqrt();
        if rms > global_max {
            global_max = rms;
        }
        peaks.push(rms);
    }
    for p in &mut peaks {
        *p = (*p / global_max).clamp(0.0, 1.0);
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
    let mut pcm = if (speed - 1.0).abs() > 0.01 {
        time_stretch_ola(raw, speed, audio.sample_rate)
    } else {
        raw.to_vec()
    };
    apply_cosine_fade(&mut pcm, audio.sample_rate, 15);
    Some(encode_wav_16bit(&pcm, audio.sample_rate))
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
