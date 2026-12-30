use crate::catalog;
use crate::paths;
use serde::{Deserialize, Serialize};
use std::fs;
use std::io;
use std::path::Path;

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum OutputMode {
    TypeAndCopy,
    TypeOnly,
    CopyOnly,
    PasteShortcut,
}

impl Default for OutputMode {
    fn default() -> Self {
        Self::TypeAndCopy
    }
}

impl OutputMode {
    pub fn as_str(&self) -> &'static str {
        match self {
            Self::TypeAndCopy => "type-and-copy",
            Self::TypeOnly => "type-only",
            Self::CopyOnly => "copy-only",
            Self::PasteShortcut => "paste-shortcut",
        }
    }

    pub fn parse(raw: &str) -> Option<Self> {
        match raw.trim().to_ascii_lowercase().as_str() {
            "type-and-copy" | "type_and_copy" | "both" => Some(Self::TypeAndCopy),
            "type-only" | "type_only" | "type" => Some(Self::TypeOnly),
            "copy-only" | "copy_only" | "clipboard" | "copy" => Some(Self::CopyOnly),
            "paste-shortcut" | "paste_shortcut" | "paste" => Some(Self::PasteShortcut),
            _ => None,
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ReplacementRule {
    pub from: String,
    pub to: String,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ModeConfig {
    pub id: String,
    pub name: String,
    pub description: String,
    pub strip_fillers: bool,
    pub use_paragraphs: bool,
    pub low_cpu: bool,
    pub beam: usize,
    pub context_score: f32,
    pub output_override: Option<OutputMode>,
    pub extra_vocabulary: Vec<String>,
    pub llm_prompt: Option<String>,
}

pub fn builtin_modes() -> Vec<ModeConfig> {
    vec![
        ModeConfig {
            id: "default".into(),
            name: "Dictation".into(),
            description: "Balanced full-context speech-to-text with punctuation and auto-type.".into(),
            strip_fillers: false,
            use_paragraphs: false,
            low_cpu: false,
            beam: 4,
            context_score: 1.5,
            output_override: None,
            extra_vocabulary: Vec::new(),
            llm_prompt: None,
        },
        ModeConfig {
            id: "clean".into(),
            name: "Clean Prose".into(),
            description: "Removes spoken fillers (um, uh, ah) and normalizes spacing for messages and email.".into(),
            strip_fillers: true,
            use_paragraphs: true,
            low_cpu: false,
            beam: 4,
            context_score: 1.5,
            output_override: None,
            extra_vocabulary: Vec::new(),
            llm_prompt: None,
        },
        ModeConfig {
            id: "code".into(),
            name: "Technical".into(),
            description: "Boosts technical vocabulary biasing for IDEs, terminals, and engineering notes.".into(),
            strip_fillers: true,
            use_paragraphs: false,
            low_cpu: false,
            beam: 4,
            context_score: 2.2,
            output_override: None,
            extra_vocabulary: vec![
                "Hyprland".into(),
                "Wayland".into(),
                "Omarchy".into(),
                "Quickshell".into(),
                "PipeWire".into(),
                "Rust".into(),
                "Cargo".into(),
                "systemd".into(),
                "GitHub".into(),
                "TypeScript".into(),
                "Kubernetes".into(),
                "PostgreSQL".into(),
            ],
            llm_prompt: None,
        },
        ModeConfig {
            id: "notes".into(),
            name: "Notes".into(),
            description: "Long-form dictation with automatic TinyPar paragraph splitting.".into(),
            strip_fillers: true,
            use_paragraphs: true,
            low_cpu: false,
            beam: 4,
            context_score: 1.5,
            output_override: None,
            extra_vocabulary: Vec::new(),
            llm_prompt: None,
        },
        ModeConfig {
            id: "clipboard".into(),
            name: "Clipboard".into(),
            description: "Transcribes straight to the Wayland clipboard without typing into the focused window.".into(),
            strip_fillers: false,
            use_paragraphs: false,
            low_cpu: false,
            beam: 4,
            context_score: 1.5,
            output_override: Some(OutputMode::CopyOnly),
            extra_vocabulary: Vec::new(),
            llm_prompt: None,
        },
        ModeConfig {
            id: "fast".into(),
            name: "Fast Draft".into(),
            description: "Greedy decoding (beam=1) and low-CPU pacing for instant lightweight dictation.".into(),
            strip_fillers: false,
            use_paragraphs: false,
            low_cpu: true,
            beam: 1,
            context_score: 1.2,
            output_override: None,
            extra_vocabulary: Vec::new(),
            llm_prompt: None,
        },
    ]
}

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct Settings {
    pub model_id: String,
    /// ISO language code supported by `model_id`, or `"auto"` for TinyLID detection.
    pub language: String,
    pub mode_id: String,
    pub output_mode: OutputMode,
    /// Seconds of trailing silence before automatically stopping dictation (0 = manual stop).
    pub auto_stop_silence_secs: u32,
    /// Show the floating recording HUD pill while dictating.
    pub show_hud: bool,
    /// Send a subtle desktop notification when a dictation or file transcription finishes.
    pub notify_on_complete: bool,
    /// Number of CPU worker threads for TinyASR (1..=16).
    pub threads: usize,
    /// Input microphone gain boost in decibels (0.0..=30.0 dB) applied before VAD/ASR.
    pub input_gain_db: f32,
    /// Adaptive automatic gain control (AGC) + soft limiter for quiet microphones.
    pub auto_gain: bool,
    /// Enable live spectrogram and audio telemetry overlay inside the recording HUD.
    pub debug_mode: bool,
    /// Optional PipeWire/PulseAudio source name (empty = default microphone).
    pub audio_source: String,
    /// Display hint for the user's Hyprland shortcut binding.
    pub shortcut: String,
    /// Custom vocabulary phrases passed directly into TinyASR neural context biasing.
    pub vocabulary: Vec<String>,
    /// Case-insensitive word/phrase replacements applied after decoding.
    pub replacements: Vec<ReplacementRule>,
    /// Optional local OpenAI-compatible rewrite endpoint (e.g., http://127.0.0.1:11434/v1/chat/completions).
    /// Disabled when empty so operation remains 100% offline by default.
    pub local_llm_url: String,
    pub local_llm_model: String,
    pub custom_modes: Vec<ModeConfig>,
}

impl Default for Settings {
    fn default() -> Self {
        let default_threads = std::thread::available_parallelism()
            .map(|n| n.get().clamp(1, 4))
            .unwrap_or(4);
        Self {
            model_id: "en-es-it-pt".into(),
            language: "en".into(),
            mode_id: "default".into(),
            output_mode: OutputMode::TypeAndCopy,
            auto_stop_silence_secs: 0,
            show_hud: true,
            notify_on_complete: false,
            threads: default_threads,
            input_gain_db: 12.0,
            auto_gain: true,
            debug_mode: false,
            audio_source: String::new(),
            shortcut: "Alt+Space · Right Alt".into(),
            vocabulary: Vec::new(),
            replacements: Vec::new(),
            local_llm_url: String::new(),
            local_llm_model: String::new(),
            custom_modes: Vec::new(),
        }
    }
}

impl Settings {
    pub fn sanitize(&mut self) {
        if catalog::find_model(&self.model_id).is_none() {
            self.model_id = "en-es-it-pt".into();
        }
        let lang = self.language.trim().to_string();
        if lang.is_empty() {
            self.language = catalog::find_model(&self.model_id)
                .map(|m| m.default_lang.to_string())
                .unwrap_or_else(|| "en".into());
        } else {
            self.language = lang;
        }
        if self.all_modes().iter().all(|m| m.id != self.mode_id) {
            self.mode_id = "default".into();
        }
        self.auto_stop_silence_secs = self.auto_stop_silence_secs.min(30);
        self.threads = self.threads.clamp(1, 16);
        if !self.input_gain_db.is_finite() {
            self.input_gain_db = 12.0;
        }
        self.input_gain_db = self.input_gain_db.clamp(0.0, 30.0);
        self.shortcut = self.shortcut.trim().chars().take(48).collect();
        if self.shortcut.is_empty() {
            self.shortcut = "Alt+Space · Right Alt".into();
        }
        self.vocabulary.retain(|v| !v.trim().is_empty());
        self.vocabulary.truncate(200);
        self.replacements
            .retain(|r| !r.from.trim().is_empty() && r.from.len() <= 128 && r.to.len() <= 256);
        self.replacements.truncate(200);
        self.audio_source = self.audio_source.trim().chars().take(128).collect();
        self.local_llm_url = self.local_llm_url.trim().chars().take(256).collect();
        self.local_llm_model = self.local_llm_model.trim().chars().take(128).collect();
    }

    pub fn all_modes(&self) -> Vec<ModeConfig> {
        let mut modes = builtin_modes();
        for custom in &self.custom_modes {
            if let Some(existing) = modes.iter_mut().find(|m| m.id == custom.id) {
                *existing = custom.clone();
            } else if !custom.id.trim().is_empty() {
                modes.push(custom.clone());
            }
        }
        modes
    }

    pub fn active_mode(&self) -> ModeConfig {
        self.mode_by_id(&self.mode_id)
            .unwrap_or_else(|| builtin_modes().remove(0))
    }

    pub fn mode_by_id(&self, id: &str) -> Option<ModeConfig> {
        let target = id.trim();
        self.all_modes()
            .into_iter()
            .find(|m| m.id.eq_ignore_ascii_case(target))
    }

    pub fn effective_output_mode(&self, mode: &ModeConfig) -> OutputMode {
        mode.output_override
            .clone()
            .unwrap_or_else(|| self.output_mode.clone())
    }

    pub fn load_default() -> Self {
        Self::load_from(&paths::settings_path()).unwrap_or_default()
    }

    pub fn load_from(path: &Path) -> io::Result<Self> {
        let raw = fs::read_to_string(path)?;
        let mut parsed: Settings = serde_json::from_str(&raw)
            .map_err(|e| io::Error::new(io::ErrorKind::InvalidData, e))?;
        parsed.sanitize();
        Ok(parsed)
    }

    pub fn save_default(&self) -> io::Result<()> {
        self.save_to(&paths::settings_path())
    }

    pub fn save_to(&self, path: &Path) -> io::Result<()> {
        paths::ensure_parent_dir(path)?;
        let tmp = path.with_extension("json.tmp");
        let serialized = serde_json::to_string_pretty(self)
            .map_err(|e| io::Error::new(io::ErrorKind::Other, e))?;
        fs::write(&tmp, serialized)?;
        fs::rename(&tmp, path)?;
        Ok(())
    }
}

#[derive(Clone, Debug, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SettingsPatch {
    pub model_id: Option<String>,
    pub language: Option<String>,
    pub mode_id: Option<String>,
    pub output_mode: Option<OutputMode>,
    pub auto_stop_silence_secs: Option<u32>,
    pub show_hud: Option<bool>,
    pub notify_on_complete: Option<bool>,
    pub threads: Option<usize>,
    pub input_gain_db: Option<f32>,
    pub auto_gain: Option<bool>,
    pub debug_mode: Option<bool>,
    pub audio_source: Option<String>,
    pub shortcut: Option<String>,
    pub local_llm_url: Option<String>,
    pub local_llm_model: Option<String>,
}

impl Settings {
    pub fn apply_patch(&mut self, patch: SettingsPatch) {
        if let Some(v) = patch.model_id {
            self.model_id = v;
        }
        if let Some(v) = patch.language {
            self.language = v;
        }
        if let Some(v) = patch.mode_id {
            self.mode_id = v;
        }
        if let Some(v) = patch.output_mode {
            self.output_mode = v;
        }
        if let Some(v) = patch.auto_stop_silence_secs {
            self.auto_stop_silence_secs = v;
        }
        if let Some(v) = patch.show_hud {
            self.show_hud = v;
        }
        if let Some(v) = patch.notify_on_complete {
            self.notify_on_complete = v;
        }
        if let Some(v) = patch.threads {
            self.threads = v;
        }
        if let Some(v) = patch.input_gain_db {
            self.input_gain_db = v;
        }
        if let Some(v) = patch.auto_gain {
            self.auto_gain = v;
        }
        if let Some(v) = patch.debug_mode {
            self.debug_mode = v;
        }
        if let Some(v) = patch.audio_source {
            self.audio_source = v;
        }
        if let Some(v) = patch.shortcut {
            self.shortcut = v;
        }
        if let Some(v) = patch.local_llm_url {
            self.local_llm_url = v;
        }
        if let Some(v) = patch.local_llm_model {
            self.local_llm_model = v;
        }
        self.sanitize();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn sanitize_clamps_and_validates() {
        let mut s = Settings::default();
        s.model_id = "nonexistent".into();
        s.threads = 999;
        s.auto_stop_silence_secs = 999;
        s.mode_id = "unknown".into();
        s.sanitize();
        assert_eq!(s.model_id, "en-es-it-pt");
        assert_eq!(s.threads, 16);
        assert_eq!(s.auto_stop_silence_secs, 30);
        assert_eq!(s.mode_id, "default");
    }
}
