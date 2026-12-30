use serde::{Deserialize, Serialize};
use std::fs::{self, File};
use std::io::{self, Read, Write};
use std::path::{Path, PathBuf};

pub const GITHUB_MODEL_BASE: &str =
    "https://raw.githubusercontent.com/dkaraush/tinyasr/main/models";
pub const HF_MODEL_BASE: &str =
    "https://huggingface.co/TelegramMessenger/TinyASR/resolve/main";

pub const VAD_ASSET_GZ: &str = "silero_vad.onnx.gz";
pub const VAD_ASSET_FILE: &str = "silero_vad.onnx";
pub const LID_ASSET_GZ: &str = "tinylid.bin.gz";
pub const LID_ASSET_FILE: &str = "tinylid.bin";
pub const PARA_ASSET_GZ: &str = "tinypar.tpar.gz";
pub const PARA_ASSET_FILE: &str = "tinypar.tpar";

/// Hard upper bound for decompressed model files to guard against malformed archives.
pub const MAX_MODEL_DECOMPRESSED_BYTES: u64 = 160 * 1024 * 1024;

#[derive(Clone, Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ModelSpec {
    pub id: &'static str,
    pub label: &'static str,
    pub file_gz: &'static str,
    pub file_raw: &'static str,
    pub size_mib: f32,
    pub languages: &'static [&'static str],
    pub default_lang: &'static str,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ModelEntry {
    pub id: String,
    pub label: String,
    pub size_mib: f32,
    pub languages: Vec<String>,
    pub default_lang: String,
    pub installed: bool,
    pub active: bool,
}

pub const MODEL_CATALOG: &[ModelSpec] = &[
    ModelSpec {
        id: "en-es-it-pt",
        label: "English / Spanish / Italian / Portuguese",
        file_gz: "en-es-it-pt.tzf.gz",
        file_raw: "en-es-it-pt.tzf",
        size_mib: 30.7,
        languages: &["en", "es", "it", "pt"],
        default_lang: "en",
    },
    ModelSpec {
        id: "en-ru-uk",
        label: "English / Russian / Ukrainian",
        file_gz: "en-ru-uk.tzf.gz",
        file_raw: "en-ru-uk.tzf",
        size_mib: 31.9,
        languages: &["en", "ru", "uk"],
        default_lang: "en",
    },
    ModelSpec {
        id: "fr-de",
        label: "French / German",
        file_gz: "fr-de.tzf.gz",
        file_raw: "fr-de.tzf",
        size_mib: 30.8,
        languages: &["fr", "de"],
        default_lang: "fr",
    },
    ModelSpec {
        id: "vi",
        label: "Vietnamese",
        file_gz: "vi.tzf.gz",
        file_raw: "vi.tzf",
        size_mib: 35.1,
        languages: &["vi"],
        default_lang: "vi",
    },
    ModelSpec {
        id: "ja",
        label: "Japanese",
        file_gz: "ja.tzf.gz",
        file_raw: "ja.tzf",
        size_mib: 37.0,
        languages: &["ja"],
        default_lang: "ja",
    },
    ModelSpec {
        id: "zh",
        label: "Chinese (Mandarin)",
        file_gz: "zh.tzf.gz",
        file_raw: "zh.tzf",
        size_mib: 35.5,
        languages: &["zh"],
        default_lang: "zh",
    },
    ModelSpec {
        id: "yue",
        label: "Cantonese",
        file_gz: "yue.tzf.gz",
        file_raw: "yue.tzf",
        size_mib: 37.9,
        languages: &["yue"],
        default_lang: "yue",
    },
    ModelSpec {
        id: "ko",
        label: "Korean",
        file_gz: "ko.tzf.gz",
        file_raw: "ko.tzf",
        size_mib: 36.0,
        languages: &["ko"],
        default_lang: "ko",
    },
    ModelSpec {
        id: "nl-sv-no-da-is-af",
        label: "Dutch / Swedish / Norwegian / Danish / Icelandic / Afrikaans",
        file_gz: "nl-sv-no-da-is-af.tzf.gz",
        file_raw: "nl-sv-no-da-is-af.tzf",
        size_mib: 36.5,
        languages: &["nl", "sv", "no", "da", "is", "af"],
        default_lang: "nl",
    },
    ModelSpec {
        id: "pl-cs-sk",
        label: "Polish / Czech / Slovak",
        file_gz: "pl-cs-sk.tzf.gz",
        file_raw: "pl-cs-sk.tzf",
        size_mib: 30.3,
        languages: &["pl", "cs", "sk"],
        default_lang: "pl",
    },
    ModelSpec {
        id: "bg-sr-hr-bs-sl-mk",
        label: "Bulgarian / Serbian / Croatian / Bosnian / Slovenian / Macedonian",
        file_gz: "bg-sr-hr-bs-sl-mk.tzf.gz",
        file_raw: "bg-sr-hr-bs-sl-mk.tzf",
        size_mib: 35.1,
        languages: &["bg", "sr", "hr", "bs", "sl", "mk"],
        default_lang: "bg",
    },
    ModelSpec {
        id: "hu-fi-et",
        label: "Hungarian / Finnish / Estonian",
        file_gz: "hu-fi-et.tzf.gz",
        file_raw: "hu-fi-et.tzf",
        size_mib: 36.0,
        languages: &["hu", "fi", "et"],
        default_lang: "hu",
    },
    ModelSpec {
        id: "ro-sq",
        label: "Romanian / Albanian",
        file_gz: "ro-sq.tzf.gz",
        file_raw: "ro-sq.tzf",
        size_mib: 35.1,
        languages: &["ro", "sq"],
        default_lang: "ro",
    },
    ModelSpec {
        id: "el",
        label: "Greek",
        file_gz: "el.tzf.gz",
        file_raw: "el.tzf",
        size_mib: 34.2,
        languages: &["el"],
        default_lang: "el",
    },
    ModelSpec {
        id: "tr-az",
        label: "Turkish / Azerbaijani",
        file_gz: "tr-az.tzf.gz",
        file_raw: "tr-az.tzf",
        size_mib: 29.9,
        languages: &["tr", "az"],
        default_lang: "tr",
    },
    ModelSpec {
        id: "ar",
        label: "Arabic",
        file_gz: "ar.tzf.gz",
        file_raw: "ar.tzf",
        size_mib: 29.8,
        languages: &["ar"],
        default_lang: "ar",
    },
    ModelSpec {
        id: "he",
        label: "Hebrew",
        file_gz: "he.tzf.gz",
        file_raw: "he.tzf",
        size_mib: 36.0,
        languages: &["he"],
        default_lang: "he",
    },
    ModelSpec {
        id: "fa",
        label: "Persian (Farsi)",
        file_gz: "fa.tzf.gz",
        file_raw: "fa.tzf",
        size_mib: 34.2,
        languages: &["fa"],
        default_lang: "fa",
    },
    ModelSpec {
        id: "en-fa",
        label: "English / Persian",
        file_gz: "en-fa.tzf.gz",
        file_raw: "en-fa.tzf",
        size_mib: 28.7,
        languages: &["en", "fa"],
        default_lang: "en",
    },
    ModelSpec {
        id: "hi-mr-ur",
        label: "Hindi / Marathi / Urdu",
        file_gz: "hi-mr-ur.tzf.gz",
        file_raw: "hi-mr-ur.tzf",
        size_mib: 30.4,
        languages: &["hi", "mr", "ur"],
        default_lang: "hi",
    },
    ModelSpec {
        id: "ta-te-kn-ml",
        label: "Tamil / Telugu / Kannada / Malayalam",
        file_gz: "ta-te-kn-ml.tzf.gz",
        file_raw: "ta-te-kn-ml.tzf",
        size_mib: 37.0,
        languages: &["ta", "te", "kn", "ml"],
        default_lang: "ta",
    },
    ModelSpec {
        id: "gu-bn-pa-si-or-as",
        label: "Gujarati / Bengali / Punjabi / Sinhala / Odia / Assamese",
        file_gz: "gu-bn-pa-si-or-as.tzf.gz",
        file_raw: "gu-bn-pa-si-or-as.tzf",
        size_mib: 36.5,
        languages: &["gu", "bn", "pa", "si", "or", "as"],
        default_lang: "gu",
    },
    ModelSpec {
        id: "bn",
        label: "Bengali",
        file_gz: "bn.tzf.gz",
        file_raw: "bn.tzf",
        size_mib: 34.2,
        languages: &["bn"],
        default_lang: "bn",
    },
    ModelSpec {
        id: "id-ms",
        label: "Indonesian / Malay",
        file_gz: "id-ms.tzf.gz",
        file_raw: "id-ms.tzf",
        size_mib: 29.9,
        languages: &["id", "ms"],
        default_lang: "id",
    },
    ModelSpec {
        id: "th-lo",
        label: "Thai / Lao",
        file_gz: "th-lo.tzf.gz",
        file_raw: "th-lo.tzf",
        size_mib: 35.1,
        languages: &["th", "lo"],
        default_lang: "th",
    },
    ModelSpec {
        id: "en-km",
        label: "English / Khmer",
        file_gz: "en-km.tzf.gz",
        file_raw: "en-km.tzf",
        size_mib: 28.7,
        languages: &["en", "km"],
        default_lang: "en",
    },
    ModelSpec {
        id: "my",
        label: "Burmese",
        file_gz: "my.tzf.gz",
        file_raw: "my.tzf",
        size_mib: 34.2,
        languages: &["my"],
        default_lang: "my",
    },
    ModelSpec {
        id: "lt-lv",
        label: "Lithuanian / Latvian",
        file_gz: "lt-lv.tzf.gz",
        file_raw: "lt-lv.tzf",
        size_mib: 35.1,
        languages: &["lt", "lv"],
        default_lang: "lt",
    },
    ModelSpec {
        id: "be",
        label: "Belarusian",
        file_gz: "be.tzf.gz",
        file_raw: "be.tzf",
        size_mib: 35.1,
        languages: &["be"],
        default_lang: "be",
    },
    ModelSpec {
        id: "ka-hy",
        label: "Georgian / Armenian",
        file_gz: "ka-hy.tzf.gz",
        file_raw: "ka-hy.tzf",
        size_mib: 35.1,
        languages: &["ka", "hy"],
        default_lang: "ka",
    },
    ModelSpec {
        id: "kk-ky",
        label: "Kazakh / Kyrgyz",
        file_gz: "kk-ky.tzf.gz",
        file_raw: "kk-ky.tzf",
        size_mib: 36.0,
        languages: &["kk", "ky"],
        default_lang: "kk",
    },
    ModelSpec {
        id: "uz",
        label: "Uzbek",
        file_gz: "uz.tzf.gz",
        file_raw: "uz.tzf",
        size_mib: 32.6,
        languages: &["uz"],
        default_lang: "uz",
    },
    ModelSpec {
        id: "tg",
        label: "Tajik",
        file_gz: "tg.tzf.gz",
        file_raw: "tg.tzf",
        size_mib: 35.0,
        languages: &["tg"],
        default_lang: "tg",
    },
    ModelSpec {
        id: "tk",
        label: "Turkmen",
        file_gz: "tk.tzf.gz",
        file_raw: "tk.tzf",
        size_mib: 35.1,
        languages: &["tk"],
        default_lang: "tk",
    },
    ModelSpec {
        id: "tt-ba",
        label: "Tatar / Bashkir",
        file_gz: "tt-ba.tzf.gz",
        file_raw: "tt-ba.tzf",
        size_mib: 36.0,
        languages: &["tt", "ba"],
        default_lang: "tt",
    },
    ModelSpec {
        id: "mn",
        label: "Mongolian",
        file_gz: "mn.tzf.gz",
        file_raw: "mn.tzf",
        size_mib: 35.0,
        languages: &["mn"],
        default_lang: "mn",
    },
    ModelSpec {
        id: "ku",
        label: "Kurdish (Kurmanji / Sorani)",
        file_gz: "ku.tzf.gz",
        file_raw: "ku.tzf",
        size_mib: 35.1,
        languages: &["ku-Kurmanji", "ku-Sorani"],
        default_lang: "ku-Kurmanji",
    },
    ModelSpec {
        id: "am",
        label: "Amharic",
        file_gz: "am.tzf.gz",
        file_raw: "am.tzf",
        size_mib: 35.0,
        languages: &["am"],
        default_lang: "am",
    },
];

pub fn find_model(id: &str) -> Option<&'static ModelSpec> {
    let needle = id.trim();
    MODEL_CATALOG
        .iter()
        .find(|m| m.id.eq_ignore_ascii_case(needle))
}

pub fn model_file_path(models_dir: &Path, spec: &ModelSpec) -> PathBuf {
    models_dir.join(spec.file_raw)
}

pub fn vad_file_path(models_dir: &Path) -> PathBuf {
    models_dir.join(VAD_ASSET_FILE)
}

pub fn lid_file_path(models_dir: &Path) -> PathBuf {
    models_dir.join(LID_ASSET_FILE)
}

pub fn para_file_path(models_dir: &Path) -> PathBuf {
    models_dir.join(PARA_ASSET_FILE)
}

pub fn is_model_installed(models_dir: &Path, spec: &ModelSpec) -> bool {
    let p = model_file_path(models_dir, spec);
    fs::metadata(&p).map(|m| m.is_file() && m.len() > 1024).unwrap_or(false)
}

pub fn is_asset_installed(path: &Path) -> bool {
    fs::metadata(path).map(|m| m.is_file() && m.len() > 1024).unwrap_or(false)
}

pub fn list_entries(models_dir: &Path, active_id: &str) -> Vec<ModelEntry> {
    MODEL_CATALOG
        .iter()
        .map(|m| ModelEntry {
            id: m.id.to_string(),
            label: m.label.to_string(),
            size_mib: m.size_mib,
            languages: m.languages.iter().map(|s| (*s).to_string()).collect(),
            default_lang: m.default_lang.to_string(),
            installed: is_model_installed(models_dir, m),
            active: m.id.eq_ignore_ascii_case(active_id),
        })
        .collect()
}

pub fn asset_urls(gz_name: &str) -> [String; 2] {
    [
        format!("{GITHUB_MODEL_BASE}/{gz_name}"),
        format!("{HF_MODEL_BASE}/{gz_name}"),
    ]
}

/// Decompresses a `.gz` file atomically into `dest`, enforcing a strict maximum output size.
pub fn gunzip_file_atomic(gz_path: &Path, dest: &Path) -> io::Result<u64> {
    if let Some(parent) = dest.parent() {
        fs::create_dir_all(parent)?;
    }
    let tmp = dest.with_extension("part");
    let src_file = File::open(gz_path)?;
    let mut decoder = flate2::read::GzDecoder::new(src_file);
    let mut out = File::create(&tmp)?;

    let mut buf = vec![0u8; 64 * 1024];
    let mut total: u64 = 0;
    loop {
        let n = decoder.read(&mut buf)?;
        if n == 0 {
            break;
        }
        total = total.saturating_add(n as u64);
        if total > MAX_MODEL_DECOMPRESSED_BYTES {
            let _ = fs::remove_file(&tmp);
            return Err(io::Error::new(
                io::ErrorKind::InvalidData,
                "decompressed model exceeds safety size limit",
            ));
        }
        out.write_all(&buf[..n])?;
    }
    out.flush()?;
    drop(out);
    fs::rename(&tmp, dest)?;
    Ok(total)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn catalog_contains_default_and_unique_ids() {
        assert!(find_model("en-es-it-pt").is_some());
        assert!(find_model("vi").is_some());
        assert!(find_model("ja").is_some());
        let mut seen = std::collections::HashSet::new();
        for m in MODEL_CATALOG {
            assert!(seen.insert(m.id), "duplicate model id: {}", m.id);
            assert!(!m.languages.is_empty());
            assert!(m.languages.contains(&m.default_lang));
        }
    }
}
