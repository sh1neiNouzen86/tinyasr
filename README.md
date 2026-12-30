# TinyASR for Omarchy

> **Attribution — Please star the upstream speech engine!**
> Speech recognition, quantized INT4 Zipformer models, Silero VAD integration, `tinylid`, and `tinypar` are powered by **[dkaraush/tinyasr](https://github.com/dkaraush/tinyasr)** ([TelegramMessenger/TinyASR](https://huggingface.co/TelegramMessenger/TinyASR)), licensed under Apache-2.0.

A fast, 100% offline **Superwhisper** replacement for **Omarchy** and Wayland Linux, built with **Rust** (`tinyasrd` + `tinyasr-ctl`) and **Quickshell QML** (`io.github.sh1neinouzen86.tinyasr`).

## Highlights

- **Tiny local models (~30–38 MiB each, 75 languages)** — Runs completely on-device with native ARM64 (`i8mm` / `dotprod` / NEON) and x86_64 SIMD. No cloud API keys, no subscriptions, no Electron runtime.
- **Real-time streaming + second-pass accuracy** — Live partial captions appear in a Superwhisper-style floating bottom-center HUD pill as you speak, followed by a full-context `beam=4` decode with punctuation, capitalization, and optional `tinypar` paragraph splitting on stop.
- **System-wide Wayland dictation** — Types directly into any focused terminal, browser, or editor via `wtype`, copies to the clipboard via `wl-copy`, or uses clipboard paste mode.
- **Superwhisper-style Modes** — Switch instantly between `Dictation`, `Clean Prose` (strips spoken fillers like *um/uh/ah*), `Technical` (boosted developer context biasing), `Notes` (`tinypar` paragraphs), `Clipboard`, and `Fast Draft` (`beam=1`, low-CPU).
- **Spoken Language Identification (`tinylid`)** — Set language to `Auto` to automatically detect the spoken language among the active bundle's languages using Silero VAD + `tinylid`.
- **Custom Vocabulary & Replacements** — Vocabulary phrases feed directly into TinyASR's neural context biasing (`set_context_phrases`), paired with case-insensitive post-decode replacement rules.
- **File Transcription** — Transcribe any audio or video file (`.wav`, `.mp3`, `.m4a`, `.ogg`, `.flac`, `.mp4`, `.webm`) via `ffmpeg` into plain text, `.srt`, `.vtt`, or timestamped `.json`.
- **Zero-polling Bar Widget** — `Panel.qml` subscribes to `tinyasr-ctl stream` over a `0600` local Unix socket (`$XDG_RUNTIME_DIR/omarchy-tinyasr.sock`). Zero background polling when idle; instant updates and live audio waveform while recording.

## Architecture

| Component | Path | Role |
|---|---|---|
| **ASR Engine** | `crates/tinyasr` | Vendored zero-dependency `dkaraush/tinyasr` engine (INT4 Zipformer, Silero VAD, `tinylid`, `tinypar`) |
| **Core Library** | `crates/tinyasr-core` | 38-bundle model catalog, atomic gzip unpacker, Superwhisper modes, settings, post-processor, history, IPC types |
| **Daemon & CLI** | `crates/tinyasr-daemon` | `tinyasrd` persistent inference & PipeWire capture daemon (`0600` Unix socket + JSONL stream) and `tinyasr-ctl` CLI |
| **Omarchy Plugin** | `manifest.json`, `Panel.qml`, `components/`, `i18n/` | Bar status button, Superwhisper control `PopupCard`, and click-through floating `OverlayWindow` recording HUD |

## Dependencies

- **Runtime:** `pipewire` (`pw-record`, or `parec`), `wtype`, `wl-clipboard` (`wl-copy`), `curl` (only when explicitly downloading models from `dkaraush/tinyasr` / `TelegramMessenger/TinyASR`).
- **Optional:** `ffmpeg` (for `tinyasr-ctl transcribe <file>`), `omarchy-notification-send` or `libnotify` (`notify-send`).
- **Build-time:** Rust toolchain (`cargo` / `rustc`).

## Installation

### Omarchy Plugin + Local Build

```bash
omarchy plugin add https://github.com/sh1neiNouzen86/tinyasr --enable \
  && ~/.config/omarchy/plugins/io.github.sh1neinouzen86.tinyasr/setup
```

Download the default English / Spanish / Italian / Portuguese bundle (~30.7 MiB + VAD/LID/TinyPar):

```bash
tinyasr-ctl models download en-es-it-pt
```

Place TinyASR on the Omarchy bar:

```bash
omarchy bar put io.github.sh1neinouzen86.tinyasr --section right
```

*(Optional)* Keep `tinyasrd` warm at login so dictation starts in milliseconds:

```bash
systemctl --user enable --now omarchy-tinyasr.service
```

### Native Omarchy Dictation Backend (Replaces Superwhisper)

Register TinyASR as Omarchy's default dictation backend so Omarchy's built-in Hyprland bindings (`Alt+Space` toggle dictation and hold `Right Alt` push-to-talk) drive `tinyasr` directly:

```bash
omarchy-dictation-use tinyasr && hyprctl reload
```

Verify active dictation bindings:

```bash
omarchy default dictation
omarchy menu keybindings --print | grep -i dictation
```

## Bar Widget Controls

- **Left-click:** Open the Superwhisper control card (Start/Stop, Modes, Language & Model Manager, Output delivery, Silence auto-stop, Recent history).
- **Right-click:** Start or stop dictation immediately.
- **Middle-click:** Copy the last transcription to the clipboard.

## CLI Reference (`tinyasr-ctl`)

```bash
# Dictation control
tinyasr-ctl toggle
tinyasr-ctl start --mode code --lang en
tinyasr-ctl stop
tinyasr-ctl cancel

# Status & verification
tinyasr-ctl status
tinyasr-ctl status --json
tinyasr-ctl --verify

# Models (75 languages across 38 bundles)
tinyasr-ctl models list
tinyasr-ctl models download en-es-it-pt
tinyasr-ctl models download vi
tinyasr-ctl models select vi --lang vi
tinyasr-ctl models remove vi

# Superwhisper modes
tinyasr-ctl mode list
tinyasr-ctl mode clean
tinyasr-ctl mode code
tinyasr-ctl mode notes

# Custom vocabulary (neural context biasing) & text replacements
tinyasr-ctl vocab add "Hyprland"
tinyasr-ctl vocab add "Omarchy"
tinyasr-ctl replace add "super whisper" "Superwhisper"

# Output & behavior settings
tinyasr-ctl set output type-and-copy    # type-and-copy | type-only | copy-only | paste-shortcut
tinyasr-ctl set gain 12                 # microphone input boost in dB (0..30, default 12)
tinyasr-ctl set agc true                # adaptive auto-gain control + soft limiter
tinyasr-ctl set debug true              # show live FFT spectrogram & DSP telemetry in HUD
tinyasr-ctl set language auto           # auto (TinyLID) or any code in the active bundle
tinyasr-ctl set auto-stop 3             # auto-stop after 3s of silence (0 = off)
tinyasr-ctl set hud true
tinyasr-ctl set notify false

# Transcribe audio / video files
tinyasr-ctl transcribe meeting.m4a
tinyasr-ctl transcribe lecture.mp4 --format srt > lecture.srt
tinyasr-ctl transcribe memo.ogg --format json

# History
tinyasr-ctl history list
tinyasr-ctl history copy
tinyasr-ctl history clear
```

## Removal / Uninstall

```bash
omarchy bar remove io.github.sh1neinouzen86.tinyasr || true
omarchy plugin remove io.github.sh1neinouzen86.tinyasr
systemctl --user disable --now omarchy-tinyasr.service 2>/dev/null || true
rm -f ~/.local/bin/tinyasrd \
      ~/.local/bin/tinyasr-ctl \
      ~/.local/bin/tinyasr \
      ~/.local/bin/omarchy-dictation-tinyasr \
      ~/.config/systemd/user/omarchy-tinyasr.service
systemctl --user daemon-reload 2>/dev/null || true
```

To also remove downloaded models, settings, and history:

```bash
rm -rf ~/.local/share/omarchy-tinyasr ~/.config/omarchy-tinyasr
```

## Privacy & Security

- **Offline inference:** All audio capture, VAD, language detection, recognition, and formatting stay strictly on-device.
- **Explicit downloads only:** Network access (`curl` over HTTPS to fixed `dkaraush/tinyasr` / `TelegramMessenger/TinyASR` model URLs) happens only when you explicitly install a model.
- **Owner-only IPC:** `$XDG_RUNTIME_DIR/omarchy-tinyasr.sock` is created with mode `0600` and enforces a 64 KiB request limit.
- **Lock-screen safe:** Live microphone recording cancels automatically if the Omarchy session locks, and spawned capture processes set `PR_SET_PDEATHSIG(SIGTERM)`.

## License

Apache License 2.0 — see [LICENSE](LICENSE).
