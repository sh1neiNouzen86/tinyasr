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
