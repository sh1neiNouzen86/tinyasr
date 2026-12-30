use crate::settings::{ModeConfig, ReplacementRule};
use tinyasr::Word;

/// Joins TinyASR words into clean display text, honoring `word.join` (for CJK/Khmer)
/// and preserving paragraph breaks (`\n\n`) inserted by TinyPar.
pub fn join_words(words: &[Word]) -> String {
    let mut out = String::new();
    for word in words {
        let piece = word.text.as_str();
        if piece.is_empty() {
            continue;
        }
        if out.is_empty() {
            out.push_str(piece.trim_start_matches(' '));
            continue;
        }
        if word.join || piece.starts_with('\n') || out.ends_with('\n') {
            out.push_str(piece);
        } else {
            out.push(' ');
            out.push_str(piece);
        }
    }
    out.trim().to_string()
}

/// Applies Superwhisper-style mode cleanup (filler stripping, replacements, whitespace polish).
pub fn apply_mode(raw: &str, mode: &ModeConfig, replacements: &[ReplacementRule]) -> String {
    let mut text = raw.trim().to_string();
    if text.is_empty() {
        return text;
    }

    if mode.strip_fillers {
        text = strip_spoken_fillers(&text);
    }

    if !replacements.is_empty() {
        text = apply_replacements(&text, replacements);
    }

    normalize_spacing(&text)
}

const ENGLISH_FILLERS: &[&str] = &["um", "uh", "erm", "er", "ah", "hmm", "mm"];

fn strip_spoken_fillers(input: &str) -> String {
    let mut paragraphs = Vec::new();
    for para in input.split("\n\n") {
        let mut kept = Vec::new();
        let mut capitalize_next = false;

        for token in para.split_whitespace() {
            let trimmed = token.trim_matches(|c: char| matches!(c, ',' | '.' | ';' | ':' | '!' | '?'));
            let lower = trimmed.to_ascii_lowercase();
            let is_filler = !lower.is_empty() && ENGLISH_FILLERS.contains(&lower.as_str());
            if is_filler {
                if kept.is_empty()
                    || token.chars().next().is_some_and(|c| c.is_uppercase())
                {
                    capitalize_next = true;
                }
                continue;
            }
            if capitalize_next {
                kept.push(capitalize_first(token));
                capitalize_next = false;
            } else {
                kept.push(token.to_string());
            }
        }
        paragraphs.push(kept.join(" "));
    }
    paragraphs.join("\n\n")
}

fn capitalize_first(token: &str) -> String {
    let mut chars = token.chars();
    match chars.next() {
        Some(first) => {
            let mut out = String::with_capacity(token.len());
            for up in first.to_uppercase() {
                out.push(up);
            }
            out.push_str(chars.as_str());
            out
        }
        None => String::new(),
    }
}

fn apply_replacements(input: &str, rules: &[ReplacementRule]) -> String {
    let mut text = input.to_string();
    for rule in rules {
        let needle = rule.from.trim();
        if needle.is_empty() {
            continue;
        }
        text = replace_word_boundary_ci(&text, needle, &rule.to);
    }
    text
}

fn is_word_char(c: char) -> bool {
    c.is_alphanumeric() || c == '_'
}

/// Case-insensitive ASCII/Unicode replacement respecting word boundaries on both ends.
fn replace_word_boundary_ci(haystack: &str, needle: &str, replacement: &str) -> String {
    let hay_lower: Vec<char> = haystack.chars().flat_map(|c| c.to_lowercase()).collect();
    let needle_lower: Vec<char> = needle.chars().flat_map(|c| c.to_lowercase()).collect();
    let orig_chars: Vec<char> = haystack.chars().collect();

    // Only apply fast index-aligned replacement when char counts match after lowercasing.
    if hay_lower.len() != orig_chars.len() || needle_lower.is_empty() {
        return haystack.replace(needle, replacement);
    }

    let nlen = needle_lower.len();
    let mut out = String::with_capacity(haystack.len());
    let mut i = 0;
    while i < orig_chars.len() {
        if i + nlen <= hay_lower.len() && hay_lower[i..i + nlen] == needle_lower[..] {
            let before_ok = i == 0 || !is_word_char(orig_chars[i - 1]);
            let after_ok =
                i + nlen == orig_chars.len() || !is_word_char(orig_chars[i + nlen]);
            if before_ok && after_ok {
                out.push_str(replacement);
                i += nlen;
                continue;
            }
        }
        out.push(orig_chars[i]);
        i += 1;
    }
    out
}

fn normalize_spacing(input: &str) -> String {
    let mut paragraphs = Vec::new();
    for para in input.split("\n\n") {
        let collapsed: String = para.split_whitespace().collect::<Vec<_>>().join(" ");
        let fixed = collapsed
            .replace(" ,", ",")
            .replace(" .", ".")
            .replace(" !", "!")
            .replace(" ?", "?")
            .replace(" ;", ";")
            .replace(" :", ":");
        if !fixed.is_empty() {
            paragraphs.push(fixed);
        }
    }
    paragraphs.join("\n\n")
}

/// Formats timed words as SubRip (.srt).
pub fn format_srt(words: &[Word]) -> String {
    format_subtitles(words, false)
}

/// Formats timed words as WebVTT (.vtt).
pub fn format_vtt(words: &[Word]) -> String {
    format!("WEBVTT\n\n{}", format_subtitles(words, true))
}

fn format_subtitles(words: &[Word], vtt: bool) -> String {
    let mut cues: Vec<(f32, f32, Vec<Word>)> = Vec::new();
    let mut cur: Vec<Word> = Vec::new();

    for w in words {
        let should_break = !cur.is_empty()
            && (cur.len() >= 10
                || (w.start - cur.last().unwrap().end) > 1.2
                || cur
                    .last()
                    .unwrap()
                    .text
                    .ends_with(['.', '!', '?']));
        if should_break {
            let start = cur.first().unwrap().start;
            let end = cur.last().unwrap().end.max(start + 0.2);
            cues.push((start, end, std::mem::take(&mut cur)));
        }
        cur.push(w.clone());
    }
    if !cur.is_empty() {
        let start = cur.first().unwrap().start;
        let end = cur.last().unwrap().end.max(start + 0.2);
        cues.push((start, end, cur));
    }

    let mut out = String::new();
    for (idx, (start, end, cue_words)) in cues.into_iter().enumerate() {
        if !vtt {
            out.push_str(&format!("{}\n", idx + 1));
        }
        out.push_str(&format!(
            "{} --> {}\n{}\n\n",
            fmt_ts(start, vtt),
            fmt_ts(end, vtt),
            join_words(&cue_words)
        ));
    }
    out
}

fn fmt_ts(secs: f32, vtt: bool) -> String {
    let total_ms = (secs.max(0.0) * 1000.0).round() as u64;
    let ms = total_ms % 1000;
    let total_s = total_ms / 1000;
    let s = total_s % 60;
    let m = (total_s / 60) % 60;
    let h = total_s / 3600;
    let sep = if vtt { '.' } else { ',' };
    format!("{h:02}:{m:02}:{s:02}{sep}{ms:03}")
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::settings::builtin_modes;

    #[test]
    fn joins_regular_and_joined_tokens() {
        let words = vec![
            Word { text: "Hello,".into(), start: 0.0, end: 0.4, join: false },
            Word { text: "world!".into(), start: 0.4, end: 0.9, join: false },
        ];
        assert_eq!(join_words(&words), "Hello, world!");
    }

    #[test]
    fn strips_fillers_and_applies_replacements() {
        let clean = builtin_modes().into_iter().find(|m| m.id == "clean").unwrap();
        let rules = vec![ReplacementRule {
            from: "super whisper".into(),
            to: "Superwhisper".into(),
        }];
        let result = apply_mode("Um, hello uh super whisper, ah works!", &clean, &rules);
        assert_eq!(result, "Hello Superwhisper, works!");
    }

    #[test]
    fn formats_srt_and_vtt() {
        let words = vec![
            Word { text: "First".into(), start: 0.5, end: 0.9, join: false },
            Word { text: "line.".into(), start: 0.9, end: 1.4, join: false },
            Word { text: "Second.".into(), start: 2.0, end: 2.5, join: false },
        ];
        let srt = format_srt(&words);
        assert!(srt.contains("00:00:00,500 --> 00:00:01,400"));
        assert!(srt.contains("First line."));
        let vtt = format_vtt(&words);
        assert!(vtt.starts_with("WEBVTT"));
        assert!(vtt.contains("00:00:02.000 --> 00:00:02.500"));
    }
}
