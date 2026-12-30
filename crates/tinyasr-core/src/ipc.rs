use crate::catalog::ModelEntry;
use crate::history::HistoryEntry;
use crate::settings::{ModeConfig, Settings, SettingsPatch};
use serde::{Deserialize, Serialize};

pub const MAX_IPC_REQUEST_BYTES: usize = 64 * 1024;

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum Phase {
    Idle,
    Recording,
    Transcribing,
    Downloading,
    Error,
}

impl Default for Phase {
    fn default() -> Self {
        Self::Idle
    }
}

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct DownloadState {
    pub model_id: String,
    pub label: String,
    pub progress: f32,
    pub step: String,
}

#[derive(Clone, Debug, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct DebugAudioMetrics {
    pub raw_rms_db: f32,
    pub boosted_rms_db: f32,
    pub peak_db: f32,
    pub noise_floor_db: f32,
    pub base_gain_db: f32,
    pub agc_gain_db: f32,
    pub limiter_active: bool,
    pub push_ms: f32,
    /// 24 log-spaced frequency bins (60 Hz .. 8 kHz), normalized 0.0..=1.0.
    pub spectrum: Vec<f32>,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct LiveSessionState {
    pub active: bool,
    pub mode_id: String,
    pub language: String,
    pub detected_language: Option<String>,
    pub elapsed_secs: f32,
    pub audio_level: f32,
    pub committed_text: String,
    pub partial_text: String,
    pub combined_text: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub debug: Option<DebugAudioMetrics>,
}

impl Default for LiveSessionState {
    fn default() -> Self {
        Self {
            active: false,
            mode_id: "default".into(),
            language: "en".into(),
            detected_language: None,
            elapsed_secs: 0.0,
            audio_level: 0.0,
            committed_text: String::new(),
            partial_text: String::new(),
            combined_text: String::new(),
            debug: None,
        }
    }
}

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct AssetStatus {
    pub active_model_installed: bool,
    pub active_model_loaded: bool,
    pub vad_installed: bool,
    pub lid_installed: bool,
    pub para_installed: bool,
    pub loaded_languages: Vec<String>,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct StatusSnapshot {
    pub version: String,
    pub phase: Phase,
    pub last_error: Option<String>,
    pub settings: Settings,
    pub modes: Vec<ModeConfig>,
    pub assets: AssetStatus,
    pub live: LiveSessionState,
    pub download: Option<DownloadState>,
    pub file_progress: Option<f32>,
    pub last_transcript: Option<String>,
    pub history: Vec<HistoryEntry>,
    pub models: Vec<ModelEntry>,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(tag = "cmd", rename_all = "kebab-case")]
pub enum Request {
    Ping,
    Status,
    Subscribe,
    Toggle {
        #[serde(default)]
        mode: Option<String>,
        #[serde(default)]
        language: Option<String>,
    },
    Start {
        #[serde(default)]
        mode: Option<String>,
        #[serde(default)]
        language: Option<String>,
    },
    Stop,
    Cancel,
    CopyLast,
    CopyHistory {
        id: String,
    },
    DeleteHistory {
        id: String,
    },
    ClearHistory,
    SelectModel {
        id: String,
        #[serde(default)]
        language: Option<String>,
    },
    DownloadModel {
        id: String,
    },
    DeleteModel {
        id: String,
    },
    TranscribeFile {
        path: String,
        #[serde(default)]
        language: Option<String>,
        #[serde(default)]
        mode: Option<String>,
    },
    UpdateSettings {
        patch: SettingsPatch,
    },
    AddVocab {
        phrase: String,
    },
    RemoveVocab {
        phrase: String,
    },
    AddReplacement {
        from: String,
        to: String,
    },
    RemoveReplacement {
        from: String,
    },
}

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(tag = "ok", rename_all = "camelCase")]
pub enum Response {
    #[serde(rename = "true")]
    Ok {
        #[serde(skip_serializing_if = "Option::is_none")]
        message: Option<String>,
        #[serde(skip_serializing_if = "Option::is_none")]
        text: Option<String>,
        #[serde(skip_serializing_if = "Option::is_none")]
        snapshot: Option<StatusSnapshot>,
    },
    #[serde(rename = "false")]
    Err { error: String },
}

impl Response {
    pub fn ok_snapshot(snapshot: StatusSnapshot) -> Self {
        Self::Ok {
            message: None,
            text: None,
            snapshot: Some(snapshot),
        }
    }

    pub fn ok_msg(msg: impl Into<String>, snapshot: Option<StatusSnapshot>) -> Self {
        Self::Ok {
            message: Some(msg.into()),
            text: None,
            snapshot,
        }
    }

    pub fn err(msg: impl Into<String>) -> Self {
        Self::Err { error: msg.into() }
    }
}
