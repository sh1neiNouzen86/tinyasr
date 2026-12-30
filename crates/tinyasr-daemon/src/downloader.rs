use crate::audio::has_binary;
use std::fs;
use std::path::Path;
use std::process::{Command, Stdio};
use tinyasr_core::catalog::{
    self, LID_ASSET_FILE, LID_ASSET_GZ, ModelSpec, PARA_ASSET_FILE, PARA_ASSET_GZ, VAD_ASSET_FILE,
    VAD_ASSET_GZ,
};

pub fn download_model_bundle(
    models_dir: &Path,
    spec: &ModelSpec,
    mut on_progress: impl FnMut(f32, &str),
) -> Result<(), String> {
    if !has_binary("curl") {
        return Err("curl is required to download TinyASR models".into());
    }
    fs::create_dir_all(models_dir)
        .map_err(|e| format!("failed to create models directory: {e}"))?;

    // Build download plan: always ensure Silero VAD, TinyLID, TinyPar, and the requested ASR bundle.
    let mut assets: Vec<(&str, &str, &str, f32)> = Vec::new();
    if !catalog::is_asset_installed(&models_dir.join(VAD_ASSET_FILE)) {
        assets.push((VAD_ASSET_GZ, VAD_ASSET_FILE, "Silero VAD", 0.12));
    }
    if !catalog::is_asset_installed(&models_dir.join(PARA_ASSET_FILE)) {
        assets.push((PARA_ASSET_GZ, PARA_ASSET_FILE, "TinyPar formatter", 0.06));
    }
    if !catalog::is_asset_installed(&models_dir.join(LID_ASSET_FILE)) {
        assets.push((LID_ASSET_GZ, LID_ASSET_FILE, "TinyLID language ID", 0.14));
    }
    if !catalog::is_model_installed(models_dir, spec) {
        assets.push((spec.file_gz, spec.file_raw, spec.label, 0.68));
    }

    if assets.is_empty() {
        on_progress(1.0, "Already installed");
        return Ok(());
    }

    let total_weight: f32 = assets.iter().map(|a| a.3).sum();
    let mut completed_weight: f32 = 0.0;

    for (gz_name, raw_name, label, weight) in assets {
        let base_progress = completed_weight / total_weight;
        on_progress(base_progress, &format!("Downloading {label}"));

        let gz_tmp = models_dir.join(format!("{gz_name}.download"));
        let dest = models_dir.join(raw_name);
        download_with_fallback(gz_name, &gz_tmp)?;

        let mid_progress = (completed_weight + weight * 0.8) / total_weight;
        on_progress(mid_progress, &format!("Unpacking {label}"));

        let unpack_res = catalog::gunzip_file_atomic(&gz_tmp, &dest);
        let _ = fs::remove_file(&gz_tmp);
        unpack_res.map_err(|e| format!("failed to unpack {gz_name}: {e}"))?;

        completed_weight += weight;
        on_progress((completed_weight / total_weight).min(1.0), &format!("Installed {label}"));
    }

    Ok(())
}

fn download_with_fallback(gz_name: &str, dest_path: &Path) -> Result<(), String> {
    let urls = catalog::asset_urls(gz_name);
    let mut last_err = String::new();

    for url in urls {
        let status = Command::new("curl")
            .args([
                "-fSL",
                "--connect-timeout",
                "15",
                "--max-time",
                "300",
                "--retry",
                "2",
                "-o",
            ])
            .arg(dest_path)
            .arg(&url)
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::piped())
            .output();

        match status {
            Ok(out) if out.status.success() => {
                if fs::metadata(dest_path).map(|m| m.len() > 1024).unwrap_or(false) {
                    return Ok(());
                }
                last_err = format!("downloaded file from {url} was unexpectedly empty");
            }
            Ok(out) => {
                let err = String::from_utf8_lossy(&out.stderr);
                last_err = format!("curl failed for {url}: {}", err.trim());
            }
            Err(e) => {
                last_err = format!("failed to run curl: {e}");
            }
        }
        let _ = fs::remove_file(dest_path);
    }

    Err(last_err)
}
