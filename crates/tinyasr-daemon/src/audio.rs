use std::io::{self, Read};
use std::os::unix::process::CommandExt;
use std::path::Path;
use std::process::{Child, Command, Stdio};
use tinyasr::SAMPLE_RATE;

/// 80 ms per read chunk at 16 kHz = 1280 f32 samples = 5120 bytes.
pub const CHUNK_SAMPLES: usize = 1280;
const CHUNK_BYTES: usize = CHUNK_SAMPLES * 4;

pub struct MicCapture {
    child: Child,
    stdout: std::process::ChildStdout,
    backend: &'static str,
}

impl MicCapture {
    pub fn start(source: &str) -> Result<Self, String> {
        if has_binary("pw-record") {
            let mut cmd = Command::new("pw-record");
            cmd.args([
                "--raw",
                "--rate",
                &SAMPLE_RATE.to_string(),
                "--channels",
                "1",
                "--format",
                "f32",
                "--latency",
                "40ms",
                "--media-category",
                "Capture",
                "--media-role",
                "Communication",
            ]);
            if !source.trim().is_empty() {
                cmd.args(["--target", source.trim()]);
            }
            cmd.arg("-");
            return spawn_capture(cmd, "pw-record");
        }

        if has_binary("parec") {
            let mut cmd = Command::new("parec");
            cmd.args([
                "--raw",
                &format!("--rate={SAMPLE_RATE}"),
                "--channels=1",
                "--format=float32le",
                "--latency-msec=40",
            ]);
            if !source.trim().is_empty() {
                cmd.arg(format!("--device={}", source.trim()));
            }
            return spawn_capture(cmd, "parec");
        }

        Err("no audio capture binary found (expected pw-record or parec)".into())
    }

    pub fn backend(&self) -> &'static str {
        self.backend
    }

    /// Reads up to `CHUNK_SAMPLES` f32 samples. Returns `Ok(0)` on EOF.
    pub fn read_chunk(&mut self, out: &mut Vec<f32>) -> io::Result<usize> {
        out.clear();
        let mut raw = [0u8; CHUNK_BYTES];
        let mut filled = 0;
        while filled < raw.len() {
            match self.stdout.read(&mut raw[filled..]) {
                Ok(0) => break,
                Ok(n) => filled += n,
                Err(e) if e.kind() == io::ErrorKind::Interrupted => continue,
                Err(e) => return Err(e),
            }
        }
        let samples = filled / 4;
        out.reserve(samples);
        for chunk in raw[..samples * 4].chunks_exact(4) {
            let v = f32::from_le_bytes([chunk[0], chunk[1], chunk[2], chunk[3]]);
            out.push(if v.is_finite() { v.clamp(-1.0, 1.0) } else { 0.0 });
        }
        Ok(samples)
    }

    pub fn stop(&mut self) {
        let _ = self.child.kill();
        let _ = self.child.wait();
    }
}

impl Drop for MicCapture {
    fn drop(&mut self) {
        self.stop();
    }
}

fn spawn_capture(mut cmd: Command, backend: &'static str) -> Result<MicCapture, String> {
    cmd.stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::null());

    // Ensure the capture child dies immediately if tinyasrd exits unexpectedly.
    unsafe {
        cmd.pre_exec(|| {
            if libc::prctl(libc::PR_SET_PDEATHSIG, libc::SIGTERM) != 0 {
                return Err(io::Error::last_os_error());
            }
            Ok(())
        });
    }

    let mut child = cmd
        .spawn()
        .map_err(|e| format!("failed to launch {backend}: {e}"))?;
    let stdout = child
        .stdout
        .take()
        .ok_or_else(|| format!("{backend} stdout unavailable"))?;
    Ok(MicCapture {
        child,
        stdout,
        backend,
    })
}

/// Computes normalized perceptual audio level in `0.0..=1.0` from mono f32 PCM.
pub fn rms_level(samples: &[f32]) -> f32 {
    if samples.is_empty() {
        return 0.0;
    }
    let sum_sq: f32 = samples.iter().map(|s| s * s).sum();
    let rms = (sum_sq / samples.len() as f32).sqrt();
    if rms <= 1e-6 {
        return 0.0;
    }
    // Map -55 dBFS .. -8 dBFS linearly to 0.0 .. 1.0
    let db = 20.0 * rms.log10();
    ((db + 55.0) / 47.0).clamp(0.0, 1.0)
}

/// Real-time microphone signal booster:
/// 1. 60 Hz DC-blocking high-pass filter (removes mic DC bias & sub-bass rumble)
/// 2. User-configured input gain boost (dB)
/// 3. Optional adaptive automatic gain control (AGC) gated above a tracked noise floor
/// 4. Soft-knee tanh limiter so boosted speech never hard-clips into Zipformer/VAD
pub struct SignalConditioner {
    hp_prev_in: f32,
    hp_prev_out: f32,
    agc_gain: f32,
    noise_floor_rms: f32,
    noise_floor_init: bool,
}

impl Default for SignalConditioner {
    fn default() -> Self {
        Self::new()
    }
}

#[derive(Clone, Copy, Debug, Default)]
pub struct ConditionerStats {
    pub raw_rms_db: f32,
    pub boosted_rms_db: f32,
    pub peak_db: f32,
    pub noise_floor_db: f32,
    pub base_gain_db: f32,
    pub agc_gain_db: f32,
    pub limiter_active: bool,
}

#[inline]
fn linear_to_db(v: f32) -> f32 {
    if v <= 1e-6 {
        -96.0
    } else {
        (20.0 * v.log10()).clamp(-96.0, 0.0)
    }
}

impl SignalConditioner {
    pub fn new() -> Self {
        Self {
            hp_prev_in: 0.0,
            hp_prev_out: 0.0,
            agc_gain: 1.0,
            noise_floor_rms: 0.002,
            noise_floor_init: false,
        }
    }

    pub fn process(&mut self, samples: &mut [f32], gain_db: f32, auto_gain: bool) -> ConditionerStats {
        if samples.is_empty() {
            return ConditionerStats::default();
        }

        // 1. High-pass filter (~60 Hz at 16 kHz: r = exp(-2*pi*60/16000) ~= 0.9767)
        const HP_R: f32 = 0.9767;
        let mut raw_sum_sq = 0.0f32;
        for s in samples.iter_mut() {
            let x = *s;
            let y = x - self.hp_prev_in + HP_R * self.hp_prev_out;
            self.hp_prev_in = x;
            self.hp_prev_out = y;
            *s = y;
            raw_sum_sq += y * y;
        }
        let raw_rms = (raw_sum_sq / samples.len() as f32).sqrt();

        // 2. Apply base linear gain from user dB setting (0..30 dB => 1.0..31.6x)
        let clamped_gain_db = gain_db.clamp(0.0, 30.0);
        let base_gain = 10.0f32.powf(clamped_gain_db / 20.0);
        let mut sum_sq = 0.0f32;
        let mut peak = 0.0f32;
        for s in samples.iter_mut() {
            let v = *s * base_gain;
            *s = v;
            sum_sq += v * v;
            peak = peak.max(v.abs());
        }
        let chunk_rms = (sum_sq / samples.len() as f32).sqrt();

        // 3. Adaptive AGC (only boosts above room floor; pulls down quickly on loud peaks)
        let target_gain = if auto_gain {
            if chunk_rms > 1e-5 {
                if !self.noise_floor_init {
                    self.noise_floor_rms = chunk_rms.min(0.03);
                    self.noise_floor_init = true;
                } else if chunk_rms < self.noise_floor_rms {
                    // Track quieter pauses quickly
                    self.noise_floor_rms =
                        self.noise_floor_rms * 0.85 + chunk_rms * 0.15;
                } else {
                    // Creep floor up very slowly so speech doesn't raise it
                    self.noise_floor_rms =
                        (self.noise_floor_rms * 0.995 + chunk_rms * 0.005).min(0.05);
                }
            }

            // Target healthy ASR speech RMS (~0.16 / -16 dBFS)
            const TARGET_RMS: f32 = 0.16;
            const MAX_AGC_GAIN: f32 = 8.0; // up to +18 dB dynamic lift
            const MIN_AGC_GAIN: f32 = 0.25;

            if peak * self.agc_gain > 0.90 && peak > 1e-5 {
                (0.85 / peak).clamp(MIN_AGC_GAIN, MAX_AGC_GAIN)
            } else if chunk_rms > (self.noise_floor_rms * 2.2).max(0.0015) {
                let desired = (TARGET_RMS / chunk_rms).clamp(1.0, MAX_AGC_GAIN);
                // Cap by headroom so peaks stay clean
                let peak_cap = if peak > 1e-5 { 0.88 / peak } else { MAX_AGC_GAIN };
                desired.min(peak_cap).clamp(MIN_AGC_GAIN, MAX_AGC_GAIN)
            } else {
                // During silence/noise floor, gently decay AGC toward modest baseline
                (self.agc_gain * 0.96 + 1.0 * 0.04).clamp(1.0, MAX_AGC_GAIN)
            }
        } else {
            1.0
        };

        // Smooth gain transition across the chunk to avoid zipper clicks
        let start_gain = self.agc_gain;
        let alpha = if target_gain < start_gain { 0.55 } else { 0.22 };
        let end_gain = start_gain + (target_gain - start_gain) * alpha;
        self.agc_gain = end_gain;

        let denom = samples.len().max(1) as f32;
        let mut out_sum_sq = 0.0f32;
        let mut out_peak = 0.0f32;
        let mut limiter_active = false;
        for (i, s) in samples.iter_mut().enumerate() {
            let g = start_gain + (end_gain - start_gain) * (i as f32 / denom);
            let pre = *s * g;
            if pre.abs() > 0.80 {
                limiter_active = true;
            }
            let out = soft_limit(pre);
            *s = out;
            out_sum_sq += out * out;
            out_peak = out_peak.max(out.abs());
        }
        let out_rms = (out_sum_sq / samples.len() as f32).sqrt();

        ConditionerStats {
            raw_rms_db: linear_to_db(raw_rms),
            boosted_rms_db: linear_to_db(out_rms),
            peak_db: linear_to_db(out_peak),
            noise_floor_db: linear_to_db(self.noise_floor_rms),
            base_gain_db: clamped_gain_db,
            agc_gain_db: 20.0 * end_gain.max(1e-4).log10(),
            limiter_active,
        }
    }
}

/// Computes a 24-band log-frequency spectrum (60 Hz .. 8000 Hz) normalized to `0.0..=1.0`
/// using a zero-dependency 256-point Radix-2 FFT with Hann windowing.
pub fn compute_spectrum_24(samples: &[f32]) -> Vec<f32> {
    const N: usize = 256;
    const BANDS: usize = 24;
    if samples.len() < N {
        return vec![0.0; BANDS];
    }

    // Average power across up to 4 overlapping windows inside the chunk for stable visuals.
    let mut avg_power = [0.0f32; N / 2 + 1];
    let step = ((samples.len() - N) / 3).max(1);
    let mut windows = 0usize;
    let mut offset = 0usize;
    let mut re = [0.0f32; N];
    let mut im = [0.0f32; N];

    while offset + N <= samples.len() && windows < 4 {
        for i in 0..N {
            let w = 0.5 * (1.0 - (2.0 * std::f32::consts::PI * i as f32 / (N - 1) as f32).cos());
            re[i] = samples[offset + i] * w;
            im[i] = 0.0;
        }
        fft_radix2(&mut re, &mut im);
        let scale = 2.0 / (N as f32);
        for k in 0..=N / 2 {
            let mag2 = (re[k] * re[k] + im[k] * im[k]) * scale * scale;
            avg_power[k] += mag2;
        }
        windows += 1;
        offset += step;
    }

    if windows == 0 {
        return vec![0.0; BANDS];
    }
    let inv_w = 1.0 / windows as f32;
    for p in &mut avg_power {
        *p *= inv_w;
    }

    // Map FFT bins (bin_hz = 16000 / 256 = 62.5 Hz) into 24 log-spaced bands from 62.5 Hz to 8000 Hz.
    let min_f = 62.5f32;
    let max_f = (SAMPLE_RATE as f32) * 0.5;
    let ratio = (max_f / min_f).powf(1.0 / BANDS as f32);
    let bin_hz = SAMPLE_RATE as f32 / N as f32;

    let mut out = Vec::with_capacity(BANDS);
    for b in 0..BANDS {
        let f_lo = min_f * ratio.powi(b as i32);
        let f_hi = min_f * ratio.powi(b as i32 + 1);
        let k_lo = ((f_lo / bin_hz).floor() as usize).clamp(1, N / 2);
        let k_hi = ((f_hi / bin_hz).ceil() as usize).clamp(k_lo, N / 2);
        let mut band_power = 0.0f32;
        for k in k_lo..=k_hi {
            band_power = band_power.max(avg_power[k]);
        }
        let mag = band_power.sqrt();
        // Map -64 dB .. -4 dB to 0.0 .. 1.0
        let db = if mag <= 1e-6 { -96.0 } else { 20.0 * mag.log10() };
        let norm = ((db + 64.0) / 60.0).clamp(0.0, 1.0);
        out.push((norm * 1000.0).round() / 1000.0);
    }
    out
}

fn fft_radix2(re: &mut [f32], im: &mut [f32]) {
    let n = re.len();
    let mut j = 0usize;
    for i in 1..n {
        let mut bit = n >> 1;
        while j & bit != 0 {
            j ^= bit;
            bit >>= 1;
        }
        j ^= bit;
        if i < j {
            re.swap(i, j);
            im.swap(i, j);
        }
    }

    let mut len = 2usize;
    while len <= n {
        let half = len >> 1;
        let ang = -2.0 * std::f32::consts::PI / len as f32;
        let wlen_re = ang.cos();
        let wlen_im = ang.sin();
        let mut i = 0;
        while i < n {
            let mut w_re = 1.0f32;
            let mut w_im = 0.0f32;
            for k in 0..half {
                let u_re = re[i + k];
                let u_im = im[i + k];
                let v_re = re[i + k + half] * w_re - im[i + k + half] * w_im;
                let v_im = re[i + k + half] * w_im + im[i + k + half] * w_re;
                re[i + k] = u_re + v_re;
                im[i + k] = u_im + v_im;
                re[i + k + half] = u_re - v_re;
                im[i + k + half] = u_im - v_im;
                let next_re = w_re * wlen_re - w_im * wlen_im;
                let next_im = w_re * wlen_im + w_im * wlen_re;
                w_re = next_re;
                w_im = next_im;
            }
            i += len;
        }
        len <<= 1;
    }
}

#[inline]
fn soft_limit(x: f32) -> f32 {
    // Transparent below 0.80; smooth tanh knee into [-0.98, 0.98] above.
    const KNEE: f32 = 0.80;
    let ax = x.abs();
    if ax <= KNEE {
        x
    } else {
        let excess = (ax - KNEE) / (1.0 - KNEE);
        let limited = KNEE + (1.0 - KNEE) * 0.9 * excess.tanh();
        limited.copysign(x)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn conditioner_boosts_quiet_speech_without_clipping() {
        let mut cond = SignalConditioner::new();
        // Seed ambient floor with 2 quiet room frames, then feed a quiet 440 Hz tone + DC offset.
        let mut ambient = vec![0.0005f32; CHUNK_SAMPLES];
        cond.process(&mut ambient, 12.0, true);
        let mut ambient2 = vec![0.0005f32; CHUNK_SAMPLES];
        cond.process(&mut ambient2, 12.0, true);

        let ac_only: Vec<f32> = (0..CHUNK_SAMPLES)
            .map(|i| 0.012 * (2.0 * std::f32::consts::PI * 440.0 * i as f32 / 16000.0).sin())
            .collect();
        let before_ac_rms = rms_level(&ac_only);

        let mut buf = vec![0.0f32; CHUNK_SAMPLES];
        for _ in 0..8 {
            for (i, s) in buf.iter_mut().enumerate() {
                *s = 0.05 + ac_only[i];
            }
            cond.process(&mut buf, 12.0, true);
        }
        let peak = buf.iter().map(|s| s.abs()).fold(0.0f32, f32::max);
        let after_rms = rms_level(&buf);
        assert!(after_rms > before_ac_rms + 0.25, "expected strong AC boost ({after_rms} vs {before_ac_rms})");
        assert!(peak <= 0.99, "signal clipped: peak={peak}");
        // DC offset should be removed (mean near 0)
        let mean: f32 = buf.iter().sum::<f32>() / buf.len() as f32;
        assert!(mean.abs() < 0.02, "DC offset not removed: mean={mean}");
    }

    #[test]
    fn conditioner_limits_loud_bursts_safely() {
        let mut cond = SignalConditioner::new();
        let mut buf: Vec<f32> = (0..CHUNK_SAMPLES)
            .map(|i| 0.95 * (2.0 * std::f32::consts::PI * 300.0 * i as f32 / 16000.0).sin())
            .collect();
        let stats = cond.process(&mut buf, 24.0, true);
        assert!(stats.limiter_active);
        for &s in &buf {
            assert!(s.is_finite() && s.abs() <= 0.99);
        }
    }

    #[test]
    fn spectrum_24_isolates_1khz_tone_and_silence() {
        let silence = vec![0.0f32; CHUNK_SAMPLES];
        let s_spec = compute_spectrum_24(&silence);
        assert_eq!(s_spec.len(), 24);
        assert!(s_spec.iter().all(|&v| v == 0.0));

        let tone: Vec<f32> = (0..CHUNK_SAMPLES)
            .map(|i| 0.4 * (2.0 * std::f32::consts::PI * 1000.0 * i as f32 / 16000.0).sin())
            .collect();
        let t_spec = compute_spectrum_24(&tone);
        assert_eq!(t_spec.len(), 24);
        let (peak_idx, &peak_val) = t_spec
            .iter()
            .enumerate()
            .max_by(|a, b| a.1.partial_cmp(b.1).unwrap())
            .unwrap();
        // 1 kHz lies around band 12..14 in log(62.5..8000) across 24 bands.
        assert!((11..=15).contains(&peak_idx), "unexpected 1kHz peak band: {peak_idx} ({t_spec:?})");
        assert!(peak_val > 0.7, "expected strong 1kHz peak: {peak_val}");
        assert!(t_spec[0] < 0.2 && t_spec[23] < 0.2, "unexpected leakage: {t_spec:?}");
    }
}

/// Streams any audio/video file as 16 kHz mono f32le via ffmpeg.
pub struct FileDecoder {
    child: Child,
    stdout: std::process::ChildStdout,
}

impl FileDecoder {
    pub fn open(path: &Path) -> Result<Self, String> {
        if !path.is_file() {
            return Err(format!("file not found: {}", path.display()));
        }
        if !has_binary("ffmpeg") {
            return Err("ffmpeg is required to transcribe audio/video files".into());
        }
        let mut cmd = Command::new("ffmpeg");
        cmd.args(["-v", "error", "-nostdin", "-i"])
            .arg(path)
            .args([
                "-f",
                "f32le",
                "-acodec",
                "pcm_f32le",
                "-ac",
                "1",
                "-ar",
                &SAMPLE_RATE.to_string(),
                "-",
            ])
            .stdin(Stdio::null())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped());

        unsafe {
            cmd.pre_exec(|| {
                let _ = libc::prctl(libc::PR_SET_PDEATHSIG, libc::SIGTERM);
                Ok(())
            });
        }

        let mut child = cmd
            .spawn()
            .map_err(|e| format!("failed to launch ffmpeg: {e}"))?;
        let stdout = child
            .stdout
            .take()
            .ok_or_else(|| "ffmpeg stdout unavailable".to_string())?;
        Ok(Self { child, stdout })
    }

    pub fn read_samples(&mut self, out: &mut Vec<f32>, max_samples: usize) -> io::Result<usize> {
        out.clear();
        let mut raw = vec![0u8; max_samples * 4];
        let mut filled = 0;
        while filled < raw.len() {
            match self.stdout.read(&mut raw[filled..]) {
                Ok(0) => break,
                Ok(n) => filled += n,
                Err(e) if e.kind() == io::ErrorKind::Interrupted => continue,
                Err(e) => return Err(e),
            }
        }
        let samples = filled / 4;
        out.reserve(samples);
        for chunk in raw[..samples * 4].chunks_exact(4) {
            let v = f32::from_le_bytes([chunk[0], chunk[1], chunk[2], chunk[3]]);
            out.push(if v.is_finite() { v.clamp(-1.0, 1.0) } else { 0.0 });
        }
        Ok(samples)
    }

    pub fn finish(mut self) -> Result<(), String> {
        let status = self
            .child
            .wait()
            .map_err(|e| format!("ffmpeg wait failed: {e}"))?;
        if status.success() {
            Ok(())
        } else {
            Err(format!("ffmpeg exited with status {status}"))
        }
    }
}

impl Drop for FileDecoder {
    fn drop(&mut self) {
        let _ = self.child.kill();
        let _ = self.child.wait();
    }
}

pub fn has_binary(name: &str) -> bool {
    let Some(path_var) = std::env::var_os("PATH") else {
        return false;
    };
    for dir in std::env::split_paths(&path_var) {
        let candidate = dir.join(name);
        if candidate.is_file() {
            return true;
        }
    }
    false
}
