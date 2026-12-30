use crate::audio::{self, FileDecoder, MicCapture};
use crate::downloader;
use crate::output;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};
use tinyasr::{Event, Models, Options, SAMPLE_RATE, Session, Transcription, Word};
use tinyasr_core::APP_VERSION;
use tinyasr_core::catalog;
use tinyasr_core::history::{HistoryEntry, HistoryStore, now_ms};
use tinyasr_core::ipc::{AssetStatus, DebugAudioMetrics, DownloadState, LiveSessionState, Phase, StatusSnapshot};
use tinyasr_core::paths;
use tinyasr_core::postprocess;
use tinyasr_core::settings::{ModeConfig, ReplacementRule, Settings, SettingsPatch};

/// Loaded inference state cached in memory by tinyasrd.
struct LoadedEngine {
    model_id: String,
    threads: usize,
    use_para: bool,
    models: Arc<Models>,
    languages: Vec<String>,
}

struct LoadedLid {
    lid: Arc<tinyasr::lid::Model>,
}

struct ActiveRecording {
    stop_flag: Arc<AtomicBool>,
    cancel_flag: Arc<AtomicBool>,
}

struct InnerState {
    phase: Phase,
    last_error: Option<String>,
    settings: Settings,
    history: HistoryStore,
    live: LiveSessionState,
    download: Option<DownloadState>,
    file_progress: Option<f32>,
    loaded: Option<LoadedEngine>,
    lid: Option<LoadedLid>,
    recording: Option<ActiveRecording>,
    models_dir: PathBuf,
}

pub type SnapshotCallback = Arc<dyn Fn(StatusSnapshot) + Send + Sync>;

pub struct DaemonEngine {
    state: Arc<Mutex<InnerState>>,
    on_change: SnapshotCallback,
}

impl DaemonEngine {
    pub fn new(on_change: SnapshotCallback) -> Self {
        let settings = Settings::load_default();
        let history = HistoryStore::load_default();
        let models_dir = paths::models_dir();
        let inner = InnerState {
            phase: Phase::Idle,
            last_error: None,
            settings,
            history,
            live: LiveSessionState::default(),
            download: None,
            file_progress: None,
            loaded: None,
            lid: None,
            recording: None,
            models_dir,
        };
        let engine = Self {
            state: Arc::new(Mutex::new(inner)),
            on_change,
        };
        // Pre-warm active model in background if already installed so first dictation starts instantly.
        engine.prewarm_async();
        engine
    }

    fn prewarm_async(&self) {
        let state = Arc::clone(&self.state);
        let on_change = Arc::clone(&self.on_change);
        std::thread::spawn(move || {
            let _ = ensure_loaded_models(&state);
            let snap = snapshot_from(&state);
            on_change(snap);
        });
    }

    pub fn snapshot(&self) -> StatusSnapshot {
        snapshot_from(&self.state)
    }

    fn emit(&self) {
        let snap = self.snapshot();
        (self.on_change)(snap);
    }

    pub fn toggle(&self, mode: Option<String>, language: Option<String>) -> Result<StatusSnapshot, String> {
        let is_recording = {
            let g = self.state.lock().unwrap();
            g.phase == Phase::Recording
        };
        if is_recording {
            self.stop()
        } else {
            self.start(mode, language)
        }
    }

    pub fn start(&self, mode_override: Option<String>, lang_override: Option<String>) -> Result<StatusSnapshot, String> {
        {
            let g = self.state.lock().unwrap();
            match g.phase {
                Phase::Recording => return Ok(build_snapshot(&g)),
                Phase::Transcribing => return Err("transcription already in progress".into()),
                Phase::Downloading => return Err("model download in progress".into()),
                Phase::Idle | Phase::Error => {}
            }
        }

        // Ensure models are installed & loaded synchronously before opening the mic.
        let (models, lid, settings, mode, requested_lang) = {
            ensure_loaded_models(&self.state)?;
            let g = self.state.lock().unwrap();
            let loaded = g
                .loaded
                .as_ref()
                .ok_or_else(|| "active model could not be loaded".to_string())?;
            let mode = mode_override
                .as_deref()
                .and_then(|id| g.settings.mode_by_id(id))
                .unwrap_or_else(|| g.settings.active_mode());
            let requested_lang = lang_override
                .as_deref()
                .map(|s| s.trim().to_string())
                .filter(|s| !s.is_empty())
                .unwrap_or_else(|| g.settings.language.clone());
            (
                Arc::clone(&loaded.models),
                g.lid.as_ref().map(|l| Arc::clone(&l.lid)),
                g.settings.clone(),
                mode,
                requested_lang,
            )
        };

        let stop_flag = Arc::new(AtomicBool::new(false));
        let cancel_flag = Arc::new(AtomicBool::new(false));
        let (ready_tx, ready_rx) = std::sync::mpsc::sync_channel::<Result<(), String>>(1);

        let state = Arc::clone(&self.state);
        let on_change = Arc::clone(&self.on_change);
        let stop_clone = Arc::clone(&stop_flag);
        let cancel_clone = Arc::clone(&cancel_flag);
        let source = settings.audio_source.clone();

        // Spawn capture on the recording thread itself so PR_SET_PDEATHSIG tracks
        // this long-lived thread rather than the short-lived IPC handler thread.
        std::thread::spawn(move || {
            let capture = match MicCapture::start(&source) {
                Ok(c) => c,
                Err(err) => {
                    let _ = ready_tx.send(Err(err));
                    return;
                }
            };
            {
                let mut g = state.lock().unwrap();
                g.phase = Phase::Recording;
                g.last_error = None;
                g.live = LiveSessionState {
                    active: true,
                    mode_id: mode.id.clone(),
                    language: requested_lang.clone(),
                    detected_language: if requested_lang.eq_ignore_ascii_case("auto") {
                        None
                    } else {
                        Some(requested_lang.clone())
                    },
                    elapsed_secs: 0.0,
                    audio_level: 0.0,
                    committed_text: String::new(),
                    partial_text: String::new(),
                    combined_text: String::new(),
                    debug: None,
                };
                g.recording = Some(ActiveRecording {
                    stop_flag: Arc::clone(&stop_clone),
                    cancel_flag: Arc::clone(&cancel_clone),
                });
            }
            on_change(snapshot_from(&state));
            let _ = ready_tx.send(Ok(()));

            run_recording_loop(
                state,
                on_change,
                capture,
                models,
                lid,
                settings,
                mode,
                requested_lang,
                stop_clone,
                cancel_clone,
            );
        });

        match ready_rx.recv() {
            Ok(Ok(())) => Ok(self.snapshot()),
            Ok(Err(err)) => Err(err),
            Err(_) => Err("audio capture thread exited unexpectedly".into()),
        }
    }

    pub fn stop(&self) -> Result<StatusSnapshot, String> {
        let mut g = self.state.lock().unwrap();
        if let Some(rec) = &g.recording {
            rec.stop_flag.store(true, Ordering::SeqCst);
            g.phase = Phase::Transcribing;
            let snap = build_snapshot(&g);
            drop(g);
            (self.on_change)(snap.clone());
            Ok(snap)
        } else {
            Ok(build_snapshot(&g))
        }
    }

    pub fn cancel(&self) -> Result<StatusSnapshot, String> {
        let mut g = self.state.lock().unwrap();
        if let Some(rec) = &g.recording {
            rec.cancel_flag.store(true, Ordering::SeqCst);
            rec.stop_flag.store(true, Ordering::SeqCst);
            g.phase = Phase::Idle;
            g.live = LiveSessionState::default();
            let snap = build_snapshot(&g);
            drop(g);
            (self.on_change)(snap.clone());
            Ok(snap)
        } else {
            g.last_error = None;
            if g.phase == Phase::Error {
                g.phase = Phase::Idle;
            }
            let snap = build_snapshot(&g);
            drop(g);
            (self.on_change)(snap.clone());
            Ok(snap)
        }
    }

    pub fn copy_last(&self) -> Result<String, String> {
        let text = {
            let g = self.state.lock().unwrap();
            g.history
                .latest()
                .map(|e| e.text.clone())
                .ok_or_else(|| "transcription history is empty".to_string())?
        };
        output::copy_to_clipboard(&text)?;
        Ok(text)
    }

    pub fn copy_history(&self, id: &str) -> Result<String, String> {
        let text = {
            let g = self.state.lock().unwrap();
            g.history
                .get(id)
                .map(|e| e.text.clone())
                .ok_or_else(|| format!("history entry '{id}' not found"))?
        };
        output::copy_to_clipboard(&text)?;
        Ok(text)
    }

    pub fn delete_history(&self, id: &str) -> Result<StatusSnapshot, String> {
        {
            let mut g = self.state.lock().unwrap();
            if g.history.delete(id) {
                let _ = g.history.save_default();
            }
        }
        self.emit();
        Ok(self.snapshot())
    }

    pub fn clear_history(&self) -> Result<StatusSnapshot, String> {
        {
            let mut g = self.state.lock().unwrap();
            g.history.clear();
            let _ = g.history.save_default();
        }
        self.emit();
        Ok(self.snapshot())
    }

    pub fn update_settings(&self, patch: SettingsPatch) -> Result<StatusSnapshot, String> {
        let needs_reload = {
            let mut g = self.state.lock().unwrap();
            let prev_model = g.settings.model_id.clone();
            let prev_threads = g.settings.threads;
            let prev_para = g.settings.active_mode().use_paragraphs;
            g.settings.apply_patch(patch);
            let _ = g.settings.save_default();
            prev_model != g.settings.model_id
                || prev_threads != g.settings.threads
                || prev_para != g.settings.active_mode().use_paragraphs
        };
        if needs_reload {
            self.prewarm_async();
        }
        self.emit();
        Ok(self.snapshot())
    }

    pub fn add_vocab(&self, phrase: String) -> Result<StatusSnapshot, String> {
        let phrase = phrase.trim().to_string();
        if phrase.is_empty() {
            return Err("vocabulary phrase cannot be empty".into());
        }
        {
            let mut g = self.state.lock().unwrap();
            if !g
                .settings
                .vocabulary
                .iter()
                .any(|v| v.eq_ignore_ascii_case(&phrase))
            {
                g.settings.vocabulary.push(phrase);
                g.settings.sanitize();
                let _ = g.settings.save_default();
            }
        }
        self.emit();
        Ok(self.snapshot())
    }

    pub fn remove_vocab(&self, phrase: &str) -> Result<StatusSnapshot, String> {
        let target = phrase.trim();
        {
            let mut g = self.state.lock().unwrap();
            g.settings
                .vocabulary
                .retain(|v| !v.eq_ignore_ascii_case(target));
            let _ = g.settings.save_default();
        }
        self.emit();
        Ok(self.snapshot())
    }

    pub fn add_replacement(&self, from: String, to: String) -> Result<StatusSnapshot, String> {
        let from = from.trim().to_string();
        if from.is_empty() {
            return Err("replacement source text cannot be empty".into());
        }
        {
            let mut g = self.state.lock().unwrap();
            if let Some(existing) = g
                .settings
                .replacements
                .iter_mut()
                .find(|r| r.from.eq_ignore_ascii_case(&from))
            {
                existing.to = to;
            } else {
                g.settings.replacements.push(ReplacementRule { from, to });
            }
            g.settings.sanitize();
            let _ = g.settings.save_default();
        }
        self.emit();
        Ok(self.snapshot())
    }

    pub fn remove_replacement(&self, from: &str) -> Result<StatusSnapshot, String> {
        let target = from.trim();
        {
            let mut g = self.state.lock().unwrap();
            g.settings
                .replacements
                .retain(|r| !r.from.eq_ignore_ascii_case(target));
            let _ = g.settings.save_default();
        }
        self.emit();
        Ok(self.snapshot())
    }

    pub fn select_model(&self, id: &str, language: Option<String>) -> Result<StatusSnapshot, String> {
        let spec = catalog::find_model(id)
            .ok_or_else(|| format!("unknown model '{id}'"))?;
        {
            let mut g = self.state.lock().unwrap();
            g.settings.model_id = spec.id.to_string();
            if let Some(lang) = language.filter(|l| !l.trim().is_empty()) {
                g.settings.language = lang;
            } else if !g.settings.language.eq_ignore_ascii_case("auto")
                && !spec
                    .languages
                    .iter()
                    .any(|l| l.eq_ignore_ascii_case(&g.settings.language))
            {
                g.settings.language = spec.default_lang.to_string();
            }
            g.settings.sanitize();
            let _ = g.settings.save_default();
            g.loaded = None;
        }
        self.emit();
        self.prewarm_async();
        Ok(self.snapshot())
    }

    pub fn delete_model(&self, id: &str) -> Result<StatusSnapshot, String> {
        let spec = catalog::find_model(id)
            .ok_or_else(|| format!("unknown model '{id}'"))?;
        let path = {
            let mut g = self.state.lock().unwrap();
            if g.phase == Phase::Recording || g.phase == Phase::Transcribing {
                return Err("cannot delete model while busy".into());
            }
            if g.loaded.as_ref().is_some_and(|l| l.model_id == spec.id) {
                g.loaded = None;
            }
            catalog::model_file_path(&g.models_dir, spec)
        };
        if path.exists() {
            std::fs::remove_file(&path)
                .map_err(|e| format!("failed to delete {}: {e}", path.display()))?;
        }
        self.emit();
        Ok(self.snapshot())
    }

    pub fn download_model(&self, id: &str) -> Result<StatusSnapshot, String> {
        let spec = catalog::find_model(id)
            .ok_or_else(|| format!("unknown model '{id}'"))?;
        let models_dir = {
            let mut g = self.state.lock().unwrap();
            if g.phase != Phase::Idle && g.phase != Phase::Error {
                return Err("daemon is currently busy".into());
            }
            g.phase = Phase::Downloading;
            g.last_error = None;
            g.download = Some(DownloadState {
                model_id: spec.id.to_string(),
                label: spec.label.to_string(),
                progress: 0.0,
                step: "Starting download".into(),
            });
            g.models_dir.clone()
        };
        self.emit();

        let state = Arc::clone(&self.state);
        let on_change = Arc::clone(&self.on_change);
        std::thread::spawn(move || {
            let res = downloader::download_model_bundle(&models_dir, spec, |progress, step| {
                let snap = {
                    let mut g = state.lock().unwrap();
                    g.download = Some(DownloadState {
                        model_id: spec.id.to_string(),
                        label: spec.label.to_string(),
                        progress,
                        step: step.to_string(),
                    });
                    build_snapshot(&g)
                };
                on_change(snap);
            });

            {
                let mut g = state.lock().unwrap();
                g.download = None;
                match res {
                    Ok(()) => {
                        g.phase = Phase::Idle;
                        g.settings.model_id = spec.id.to_string();
                        if !g.settings.language.eq_ignore_ascii_case("auto")
                            && !spec
                                .languages
                                .iter()
                                .any(|l| l.eq_ignore_ascii_case(&g.settings.language))
                        {
                            g.settings.language = spec.default_lang.to_string();
                        }
                        let _ = g.settings.save_default();
                        g.loaded = None;
                    }
                    Err(err) => {
                        g.phase = Phase::Error;
                        g.last_error = Some(err);
                    }
                }
            }
            let _ = ensure_loaded_models(&state);
            on_change(snapshot_from(&state));
        });

        Ok(self.snapshot())
    }

    pub fn transcribe_file(
        &self,
        path: &str,
        lang_override: Option<String>,
        mode_override: Option<String>,
    ) -> Result<(String, Vec<Word>), String> {
        {
            let g = self.state.lock().unwrap();
            if g.phase != Phase::Idle && g.phase != Phase::Error {
                return Err("daemon is currently busy".into());
            }
        }
        ensure_loaded_models(&self.state)?;

        let (models, lid, settings, mode, requested_lang) = {
            let mut g = self.state.lock().unwrap();
            g.phase = Phase::Transcribing;
            g.last_error = None;
            g.file_progress = Some(0.0);
            let loaded = g
                .loaded
                .as_ref()
                .ok_or_else(|| "active model is not loaded".to_string())?;
            let mode = mode_override
                .as_deref()
                .and_then(|id| g.settings.mode_by_id(id))
                .unwrap_or_else(|| g.settings.active_mode());
            let requested_lang = lang_override
                .as_deref()
                .map(|s| s.trim().to_string())
                .filter(|s| !s.is_empty())
                .unwrap_or_else(|| g.settings.language.clone());
            (
                Arc::clone(&loaded.models),
                g.lid.as_ref().map(|l| Arc::clone(&l.lid)),
                g.settings.clone(),
                mode,
                requested_lang,
            )
        };
        self.emit();

        let started = Instant::now();
        let result = run_file_transcription(
            Path::new(path),
            &models,
            lid.as_deref(),
            &settings,
            &mode,
            &requested_lang,
            |progress| {
                let snap = {
                    let mut g = self.state.lock().unwrap();
                    g.file_progress = Some(progress);
                    build_snapshot(&g)
                };
                (self.on_change)(snap);
            },
        );

        let elapsed_ms = started.elapsed().as_millis() as u64;
        match result {
            Ok((final_text, raw_text, words, lang, duration_secs)) => {
                if !final_text.is_empty() {
                    let _ = output::copy_to_clipboard(&final_text);
                    if settings.notify_on_complete {
                        output::send_notification("TinyASR File Transcribed", &final_text);
                    }
                    let mut g = self.state.lock().unwrap();
                    g.history.push(HistoryEntry {
                        id: format!("f-{}", now_ms()),
                        timestamp_ms: now_ms(),
                        text: final_text.clone(),
                        raw_text,
                        language: lang,
                        model_id: settings.model_id.clone(),
                        mode_id: mode.id.clone(),
                        duration_secs,
                        processing_ms: elapsed_ms,
                        source: "file".into(),
                    });
                    let _ = g.history.save_default();
                    g.phase = Phase::Idle;
                    g.file_progress = None;
                } else {
                    let mut g = self.state.lock().unwrap();
                    g.phase = Phase::Idle;
                    g.file_progress = None;
                }
                self.emit();
                Ok((final_text, words))
            }
            Err(err) => {
                {
                    let mut g = self.state.lock().unwrap();
                    g.phase = Phase::Error;
                    g.last_error = Some(err.clone());
                    g.file_progress = None;
                }
                self.emit();
                Err(err)
            }
        }
    }
}

fn ensure_loaded_models(state: &Arc<Mutex<InnerState>>) -> Result<(), String> {
    let (models_dir, model_id, threads, use_para, need_asr, need_lid) = {
        let g = state.lock().unwrap();
        let use_para = g.settings.active_mode().use_paragraphs;
        let need_asr = match &g.loaded {
            Some(l) => {
                l.model_id != g.settings.model_id
                    || l.threads != g.settings.threads
                    || l.use_para != use_para
            }
            None => true,
        };
        let need_lid = g.lid.is_none();
        (
            g.models_dir.clone(),
            g.settings.model_id.clone(),
            g.settings.threads,
            use_para,
            need_asr,
            need_lid,
        )
    };

    let spec = catalog::find_model(&model_id)
        .ok_or_else(|| format!("unknown model '{model_id}'"))?;
    let asr_path = catalog::model_file_path(&models_dir, spec);
    let vad_path = catalog::vad_file_path(&models_dir);
    let para_path = catalog::para_file_path(&models_dir);
    let lid_path = catalog::lid_file_path(&models_dir);

    if !catalog::is_model_installed(&models_dir, spec) || !catalog::is_asset_installed(&vad_path) {
        return Err(format!(
            "model '{}' is not downloaded yet — run `tinyasr-ctl models download {}` or click Install in the bar widget",
            spec.id, spec.id
        ));
    }

    if need_asr {
        let mut models = Models::load_file(&asr_path, &vad_path)
            .map_err(|e| format!("failed to load TinyASR model '{}': {e}", spec.id))?;
        models.set_threads(threads);
        if use_para && catalog::is_asset_installed(&para_path) {
            let _ = models.set_para_file(Some(&para_path));
        }
        let languages = models.langs().into_iter().map(str::to_string).collect();
        let mut g = state.lock().unwrap();
        g.loaded = Some(LoadedEngine {
            model_id,
            threads,
            use_para,
            models: Arc::new(models),
            languages,
        });
    }

    if need_lid && catalog::is_asset_installed(&lid_path) {
        if let Ok(mut lid) = tinyasr::lid::Model::from_file(&lid_path) {
            if let Ok(vad_bytes) = std::fs::read(&vad_path) {
                let _ = lid.set_vad(&vad_bytes);
            }
            lid.set_threads(threads);
            let mut g = state.lock().unwrap();
            g.lid = Some(LoadedLid { lid: Arc::new(lid) });
        }
    }

    Ok(())
}

#[allow(clippy::too_many_arguments)]
fn run_recording_loop(
    state: Arc<Mutex<InnerState>>,
    on_change: SnapshotCallback,
    mut capture: MicCapture,
    models: Arc<Models>,
    lid: Option<Arc<tinyasr::lid::Model>>,
    settings: Settings,
    mode: ModeConfig,
    requested_lang: String,
    stop_flag: Arc<AtomicBool>,
    cancel_flag: Arc<AtomicBool>,
) {
    let start_instant = Instant::now();
    let auto_detect = requested_lang.eq_ignore_ascii_case("auto");
    let model_langs: Vec<String> = models.langs().into_iter().map(str::to_string).collect();

    let mut session: Option<Session<'_>> = None;
    let mut active_lang: String = if auto_detect {
        model_langs
            .first()
            .cloned()
            .unwrap_or_else(|| "en".to_string())
    } else {
        resolve_session_lang(&requested_lang, &model_langs)
    };

    if !auto_detect || lid.is_none() {
        match create_session(&models, &active_lang, &settings, &mode, start_instant) {
            Ok(s) => session = Some(s),
            Err(err) => {
                finish_with_error(&state, &on_change, err);
                return;
            }
        }
    }

    let mut lid_buffer: Vec<f32> = Vec::new();
    let mut chunk_buf: Vec<f32> = Vec::with_capacity(audio::CHUNK_SAMPLES);
    let mut conditioner = audio::SignalConditioner::new();
    let mut committed_words: Vec<Word> = Vec::new();
    let mut partial_open: Vec<Word> = Vec::new();
    let mut partial_tail: Vec<Word> = Vec::new();
    let mut total_samples: usize = 0;

    let mut last_speech_instant = Instant::now();
    let mut heard_any_speech = false;
    let mut last_emit = Instant::now() - Duration::from_millis(200);

    while !stop_flag.load(Ordering::SeqCst) {
        let n = match capture.read_chunk(&mut chunk_buf) {
            Ok(0) => break,
            Ok(n) => n,
            Err(_) => break,
        };
        total_samples += n;
        // Read live gain/AGC/debug settings on every chunk so tuning applies immediately mid-recording.
        let (gain_db, auto_gain, debug_mode) = {
            let g = state.lock().unwrap();
            (g.settings.input_gain_db, g.settings.auto_gain, g.settings.debug_mode)
        };
        let cond_stats = conditioner.process(&mut chunk_buf, gain_db, auto_gain);
        let level = audio::rms_level(&chunk_buf);
        if level > 0.12 {
            heard_any_speech = true;
            last_speech_instant = Instant::now();
        }

        let push_t0 = Instant::now();
        if session.is_none() {
            lid_buffer.extend_from_slice(&chunk_buf);
            // Collect ~1.6 s of audio (or speech) before picking language with TinyLID.
            if lid_buffer.len() >= (SAMPLE_RATE as usize * 16) / 10 {
                if let Some(lid_model) = &lid {
                    let cand: Vec<&str> = model_langs.iter().map(String::as_str).collect();
                    if let Some((detected, _prob)) = lid_model.detect(&lid_buffer, &cand) {
                        active_lang = detected;
                    }
                }
                match create_session(&models, &active_lang, &settings, &mode, start_instant) {
                    Ok(mut s) => {
                        let events = s.push(&lid_buffer);
                        apply_events(
                            events,
                            &mut committed_words,
                            &mut partial_open,
                            &mut partial_tail,
                        );
                        session = Some(s);
                        lid_buffer.clear();
                    }
                    Err(err) => {
                        finish_with_error(&state, &on_change, err);
                        return;
                    }
                }
            }
        } else if let Some(s) = session.as_mut() {
            let events = s.push(&chunk_buf);
            apply_events(
                events,
                &mut committed_words,
                &mut partial_open,
                &mut partial_tail,
            );
        }
        let push_ms = push_t0.elapsed().as_secs_f32() * 1000.0;

        // Optional VAD/RMS auto-stop after trailing silence
        if settings.auto_stop_silence_secs > 0 && heard_any_speech {
            if last_speech_instant.elapsed()
                >= Duration::from_secs(settings.auto_stop_silence_secs as u64)
            {
                stop_flag.store(true, Ordering::SeqCst);
            }
        }

        // Emit live HUD state at ~15 Hz while recording (skip if already cancelled).
        if !cancel_flag.load(Ordering::SeqCst)
            && last_emit.elapsed() >= Duration::from_millis(65)
        {
            last_emit = Instant::now();
            let committed_text = postprocess::join_words(&committed_words);
            let mut partial_words = Vec::with_capacity(partial_open.len() + partial_tail.len());
            partial_words.extend(partial_open.iter().cloned());
            partial_words.extend(partial_tail.iter().cloned());
            let partial_text = postprocess::join_words(&partial_words);
            let combined_text = combine_text(&committed_text, &partial_text);
            let debug_metrics = if debug_mode {
                Some(DebugAudioMetrics {
                    raw_rms_db: (cond_stats.raw_rms_db * 10.0).round() / 10.0,
                    boosted_rms_db: (cond_stats.boosted_rms_db * 10.0).round() / 10.0,
                    peak_db: (cond_stats.peak_db * 10.0).round() / 10.0,
                    noise_floor_db: (cond_stats.noise_floor_db * 10.0).round() / 10.0,
                    base_gain_db: cond_stats.base_gain_db,
                    agc_gain_db: (cond_stats.agc_gain_db * 10.0).round() / 10.0,
                    limiter_active: cond_stats.limiter_active,
                    push_ms: (push_ms * 10.0).round() / 10.0,
                    spectrum: audio::compute_spectrum_24(&chunk_buf),
                })
            } else {
                None
            };

            let snap = {
                let mut g = state.lock().unwrap();
                g.live.elapsed_secs = start_instant.elapsed().as_secs_f32();
                g.live.audio_level = level;
                g.live.detected_language = Some(active_lang.clone());
                g.live.committed_text = committed_text;
                g.live.partial_text = partial_text;
                g.live.combined_text = combined_text;
                g.live.debug = debug_metrics;
                build_snapshot(&g)
            };
            on_change(snap);
        }
    }

    capture.stop();

    if cancel_flag.load(Ordering::SeqCst) {
        let snap = {
            let mut g = state.lock().unwrap();
            g.recording = None;
            g.phase = Phase::Idle;
            g.live = LiveSessionState::default();
            build_snapshot(&g)
        };
        on_change(snap);
        return;
    }

    // Mark transcribing while running full-context finish() pass.
    {
        let snap = {
            let mut g = state.lock().unwrap();
            g.phase = Phase::Transcribing;
            g.live.audio_level = 0.0;
            build_snapshot(&g)
        };
        on_change(snap);
    }

    let finish_start = Instant::now();

    // If user stopped before the 1.6 s LID window filled, detect & decode buffered audio now.
    if session.is_none() && !lid_buffer.is_empty() {
        if let Some(lid_model) = &lid {
            let cand: Vec<&str> = model_langs.iter().map(String::as_str).collect();
            if let Some((detected, _)) = lid_model.detect(&lid_buffer, &cand) {
                active_lang = detected;
            }
        }
        if let Ok(mut s) = create_session(&models, &active_lang, &settings, &mode, start_instant) {
            let events = s.push(&lid_buffer);
            apply_events(
                events,
                &mut committed_words,
                &mut partial_open,
                &mut partial_tail,
            );
            session = Some(s);
        }
    }

    if let Some(mut s) = session {
        let events = s.finish();
        apply_events(
            events,
            &mut committed_words,
            &mut partial_open,
            &mut partial_tail,
        );
    }

    let raw_text = postprocess::join_words(&committed_words);
    let mut final_text = postprocess::apply_mode(&raw_text, &mode, &settings.replacements);
    if let Some(prompt) = &mode.llm_prompt {
        if let Some(rewritten) = output::optional_llm_rewrite(
            &settings.local_llm_url,
            &settings.local_llm_model,
            prompt,
            &final_text,
        ) {
            final_text = rewritten;
        }
    }

    let duration_secs = total_samples as f32 / SAMPLE_RATE as f32;
    let processing_ms = finish_start.elapsed().as_millis() as u64;
    let mut delivery_err: Option<String> = None;

    if !final_text.is_empty() {
        let effective_out = settings.effective_output_mode(&mode);
        if let Err(err) = output::deliver_transcript(&final_text, &effective_out) {
            delivery_err = Some(err);
        }
        if settings.notify_on_complete {
            output::send_notification("TinyASR", &final_text);
        }
    }

    let snap = {
        let mut g = state.lock().unwrap();
        g.recording = None;
        g.live = LiveSessionState::default();
        if !final_text.is_empty() {
            g.history.push(HistoryEntry {
                id: format!("m-{}", now_ms()),
                timestamp_ms: now_ms(),
                text: final_text,
                raw_text,
                language: active_lang,
                model_id: settings.model_id.clone(),
                mode_id: mode.id.clone(),
                duration_secs,
                processing_ms,
                source: "mic".into(),
            });
            let _ = g.history.save_default();
        }
        if let Some(err) = delivery_err {
            g.phase = Phase::Error;
            g.last_error = Some(err);
        } else {
            g.phase = Phase::Idle;
            g.last_error = None;
        }
        build_snapshot(&g)
    };
    on_change(snap);
}

fn run_file_transcription(
    path: &Path,
    models: &Models,
    lid: Option<&tinyasr::lid::Model>,
    settings: &Settings,
    mode: &ModeConfig,
    requested_lang: &str,
    mut on_progress: impl FnMut(f32),
) -> Result<(String, String, Vec<Word>, String, f32), String> {
    let mut decoder = FileDecoder::open(path)?;
    let mut pcm = Vec::new();
    let mut buf = Vec::with_capacity(SAMPLE_RATE as usize * 4);
    while decoder
        .read_samples(&mut buf, SAMPLE_RATE as usize * 4)
        .map_err(|e| format!("failed reading decoded audio: {e}"))?
        > 0
    {
        pcm.extend_from_slice(&buf);
    }
    decoder.finish()?;

    if pcm.is_empty() {
        return Err("audio file contained no decodable samples".into());
    }

    let model_langs: Vec<String> = models.langs().into_iter().map(str::to_string).collect();
    let lang = if requested_lang.eq_ignore_ascii_case("auto") {
        if let Some(lid_model) = lid {
            let cand: Vec<&str> = model_langs.iter().map(String::as_str).collect();
            lid_model
                .detect(&pcm, &cand)
                .map(|(l, _)| l)
                .unwrap_or_else(|| model_langs.first().cloned().unwrap_or_else(|| "en".into()))
        } else {
            model_langs.first().cloned().unwrap_or_else(|| "en".into())
        }
    } else {
        resolve_session_lang(requested_lang, &model_langs)
    };

    let mut tx = Transcription::new(models, &lang, mode.beam.max(1))?;
    let phrases = collect_vocab_phrases(settings, mode);
    if !phrases.is_empty() {
        let refs: Vec<&str> = phrases.iter().map(String::as_str).collect();
        tx.set_context_phrases(&refs, mode.context_score);
    }

    let total_secs = (pcm.len() as f32 / SAMPLE_RATE as f32).max(0.001);
    let mut words: Vec<Word> = Vec::new();
    let step = SAMPLE_RATE as usize * 10;

    for chunk in pcm.chunks(step) {
        tx.push(chunk);
        while let Some(piece) = tx.next() {
            words.extend(piece);
            on_progress((tx.position() / total_secs).clamp(0.0, 0.98));
        }
    }
    tx.finish();
    while let Some(piece) = tx.next() {
        words.extend(piece);
    }
    on_progress(1.0);

    let raw_text = postprocess::join_words(&words);
    let mut final_text = postprocess::apply_mode(&raw_text, mode, &settings.replacements);
    if let Some(prompt) = &mode.llm_prompt {
        if let Some(rewritten) = output::optional_llm_rewrite(
            &settings.local_llm_url,
            &settings.local_llm_model,
            prompt,
            &final_text,
        ) {
            final_text = rewritten;
        }
    }
    Ok((final_text, raw_text, words, lang, total_secs))
}

fn create_session<'m>(
    models: &'m Models,
    lang: &str,
    settings: &Settings,
    mode: &ModeConfig,
    start: Instant,
) -> Result<Session<'m>, String> {
    let opt = Options {
        clock: Some(Box::new(move || start.elapsed().as_secs_f64())),
        decode_rtf: 0.1,
        beam: mode.beam.max(1),
        low_cpu: mode.low_cpu,
    };
    let mut session = Session::new(models, lang, opt)?;
    let phrases = collect_vocab_phrases(settings, mode);
    if !phrases.is_empty() {
        let refs: Vec<&str> = phrases.iter().map(String::as_str).collect();
        session.set_context_phrases(&refs, mode.context_score);
    }
    Ok(session)
}

fn collect_vocab_phrases(settings: &Settings, mode: &ModeConfig) -> Vec<String> {
    let mut phrases = settings.vocabulary.clone();
    for extra in &mode.extra_vocabulary {
        if !phrases.iter().any(|p| p.eq_ignore_ascii_case(extra)) {
            phrases.push(extra.clone());
        }
    }
    phrases
}

fn resolve_session_lang(requested: &str, available: &[String]) -> String {
    if available
        .iter()
        .any(|c| c.eq_ignore_ascii_case(requested) || c.split(['-', '_']).next().is_some_and(|b| b.eq_ignore_ascii_case(requested)))
    {
        requested.to_string()
    } else {
        available
            .first()
            .cloned()
            .unwrap_or_else(|| requested.to_string())
    }
}

fn apply_events(
    events: Vec<Event>,
    committed: &mut Vec<Word>,
    partial_open: &mut Vec<Word>,
    partial_tail: &mut Vec<Word>,
) {
    for event in events {
        match event {
            Event::Commit(words) => {
                committed.extend(words);
            }
            Event::Replace(words) => {
                *committed = words;
                partial_open.clear();
                partial_tail.clear();
            }
            Event::Partial { open, tail } => {
                *partial_open = open;
                *partial_tail = tail;
            }
            Event::Eou { .. } => {}
        }
    }
}

fn combine_text(committed: &str, partial: &str) -> String {
    match (committed.is_empty(), partial.is_empty()) {
        (true, true) => String::new(),
        (false, true) => committed.to_string(),
        (true, false) => partial.to_string(),
        (false, false) => format!("{committed} {partial}"),
    }
}

fn finish_with_error(
    state: &Arc<Mutex<InnerState>>,
    on_change: &SnapshotCallback,
    err: String,
) {
    let snap = {
        let mut g = state.lock().unwrap();
        g.recording = None;
        g.live = LiveSessionState::default();
        g.phase = Phase::Error;
        g.last_error = Some(err);
        build_snapshot(&g)
    };
    on_change(snap);
}

fn snapshot_from(state: &Arc<Mutex<InnerState>>) -> StatusSnapshot {
    let g = state.lock().unwrap();
    build_snapshot(&g)
}

fn build_snapshot(g: &InnerState) -> StatusSnapshot {
    let spec = catalog::find_model(&g.settings.model_id);
    let active_installed = spec
        .map(|s| catalog::is_model_installed(&g.models_dir, s))
        .unwrap_or(false);
    let loaded_languages = g
        .loaded
        .as_ref()
        .map(|l| l.languages.clone())
        .or_else(|| {
            spec.map(|s| s.languages.iter().map(|c| (*c).to_string()).collect())
        })
        .unwrap_or_default();

    StatusSnapshot {
        version: APP_VERSION.to_string(),
        phase: g.phase.clone(),
        last_error: g.last_error.clone(),
        settings: g.settings.clone(),
        modes: g.settings.all_modes(),
        assets: AssetStatus {
            active_model_installed: active_installed,
            active_model_loaded: g.loaded.is_some(),
            vad_installed: catalog::is_asset_installed(&catalog::vad_file_path(&g.models_dir)),
            lid_installed: catalog::is_asset_installed(&catalog::lid_file_path(&g.models_dir)),
            para_installed: catalog::is_asset_installed(&catalog::para_file_path(&g.models_dir)),
            loaded_languages,
        },
        live: g.live.clone(),
        download: g.download.clone(),
        file_progress: g.file_progress,
        last_transcript: g.history.latest().map(|e| e.text.clone()),
        history: g.history.recent(25),
        models: catalog::list_entries(&g.models_dir, &g.settings.model_id),
    }
}
