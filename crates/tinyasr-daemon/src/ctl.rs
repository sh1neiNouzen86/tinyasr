use std::env;
use std::io::{self, BufRead, BufReader, Write};
use std::os::unix::net::UnixStream;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::time::{Duration, Instant};
use tinyasr::{Models, SAMPLE_RATE, Transcription, Word};
use tinyasr_core::catalog;
use tinyasr_core::ipc::{Request, Response, StatusSnapshot};
use tinyasr_core::paths;
use tinyasr_core::postprocess;
use tinyasr_core::settings::{OutputMode, Settings, SettingsPatch};
use tinyasr_daemon::audio::{self, FileDecoder};
use tinyasr_daemon::downloader;

fn main() {
    // Allow downstream pipes (e.g. `tinyasr-ctl models list | head`) to close cleanly without panicking.
    unsafe {
        libc::signal(libc::SIGPIPE, libc::SIG_DFL);
    }

    let args: Vec<String> = env::args().skip(1).collect();
    if args.is_empty() || matches!(args[0].as_str(), "-h" | "--help" | "help") {
        print_usage();
        return;
    }

    let exit_code = match run(&args) {
        Ok(()) => 0,
        Err(err) => {
            eprintln!("tinyasr-ctl: {err}");
            1
        }
    };
    if exit_code != 0 {
        std::process::exit(exit_code);
    }
}

fn run(args: &[String]) -> Result<(), String> {
    match args[0].as_str() {
        "--verify" | "verify" => cmd_verify(),
        "stream" => cmd_stream(),
        "status" => cmd_status(&args[1..]),
        "toggle" => cmd_toggle_or_start(true, &args[1..]),
        "start" => cmd_toggle_or_start(false, &args[1..]),
        "stop" => {
            send_ok(&Request::Stop)?;
            Ok(())
        }
        "cancel" => {
            send_ok(&Request::Cancel)?;
            Ok(())
        }
        "copy-last" => {
            let resp = send_ok(&Request::CopyLast)?;
            if let Response::Ok { text: Some(t), .. } = resp {
                println!("{t}");
            }
            Ok(())
        }
        "mode" => cmd_mode(&args[1..]),
        "models" => cmd_models(&args[1..]),
        "vocab" => cmd_vocab(&args[1..]),
        "replace" => cmd_replace(&args[1..]),
        "history" => cmd_history(&args[1..]),
        "set" => cmd_set(&args[1..]),
        "transcribe" => cmd_transcribe(&args[1..]),
        other => Err(format!("unknown command '{other}' (run `tinyasr-ctl --help`)")),
    }
}

fn cmd_status(args: &[String]) -> Result<(), String> {
    let json_out = args.iter().any(|a| a == "--json");
    let snap = fetch_snapshot()?;
    if json_out {
        println!(
            "{}",
            serde_json::to_string_pretty(&snap).map_err(|e| e.to_string())?
        );
        return Ok(());
    }
    println!("TinyASR v{}", snap.version);
    println!("  Phase:      {:?}", snap.phase);
    println!(
        "  Model:      {} (installed={}, loaded={})",
        snap.settings.model_id, snap.assets.active_model_installed, snap.assets.active_model_loaded
    );
    println!("  Language:   {}", snap.settings.language);
    println!("  Mode:       {}", snap.settings.mode_id);
    println!("  Output:     {}", snap.settings.output_mode.as_str());
    println!(
        "  Mic boost:  +{:.1} dB (AGC {})",
        snap.settings.input_gain_db,
        if snap.settings.auto_gain { "on" } else { "off" }
    );
    println!("  Debug HUD:  {}", if snap.settings.debug_mode { "on" } else { "off" });
    println!("  HUD:        {}", snap.settings.show_hud);
    println!(
        "  Auto-stop:  {}",
        if snap.settings.auto_stop_silence_secs == 0 {
            "off".to_string()
        } else {
            format!("{}s silence", snap.settings.auto_stop_silence_secs)
        }
    );
    println!("  Shortcut:   {}", snap.settings.shortcut);
    println!(
        "  Assets:     vad={} lid={} para={}",
        snap.assets.vad_installed, snap.assets.lid_installed, snap.assets.para_installed
    );
    if let Some(err) = snap.last_error {
        println!("  Last error: {err}");
    }
    if let Some(last) = snap.last_transcript {
        println!("  Last text:  {last}");
    }
    Ok(())
}

fn cmd_stream() -> Result<(), String> {
    let mut stream = connect_or_spawn()?;
    let _ = stream.set_read_timeout(None);
    let req = serde_json::to_string(&Request::Subscribe).map_err(|e| e.to_string())?;
    stream
        .write_all(format!("{req}\n").as_bytes())
        .map_err(|e| format!("failed to send subscribe: {e}"))?;
    stream.flush().map_err(|e| e.to_string())?;

    let reader = BufReader::new(stream);
    let stdout = io::stdout();
    let mut out = stdout.lock();
    for line in reader.lines() {
        let line = line.map_err(|e| format!("stream closed: {e}"))?;
        if writeln!(out, "{line}").is_err() || out.flush().is_err() {
            break;
        }
    }
    Ok(())
}

fn cmd_toggle_or_start(is_toggle: bool, args: &[String]) -> Result<(), String> {
    let mut mode: Option<String> = None;
    let mut language: Option<String> = None;
    let mut i = 0;
    while i < args.len() {
        match args[i].as_str() {
            "--mode" | "-m" => {
                i += 1;
                mode = args.get(i).cloned();
            }
            "--lang" | "--language" | "-l" => {
                i += 1;
                language = args.get(i).cloned();
            }
            _ => {}
        }
        i += 1;
    }
    let req = if is_toggle {
        Request::Toggle { mode, language }
    } else {
        Request::Start { mode, language }
    };
    send_ok(&req)?;
    Ok(())
}

fn cmd_mode(args: &[String]) -> Result<(), String> {
    if args.is_empty() || args[0] == "list" {
        let snap = fetch_snapshot()?;
        for m in snap.modes {
            let active = if m.id == snap.settings.mode_id { "*" } else { " " };
            println!("{active} {:<12} {:<14} {}", m.id, m.name, m.description);
        }
        return Ok(());
    }
    let patch = SettingsPatch {
        mode_id: Some(args[0].clone()),
        ..Default::default()
    };
    send_ok(&Request::UpdateSettings { patch })?;
    Ok(())
}

fn cmd_models(args: &[String]) -> Result<(), String> {
    let sub = args.first().map(String::as_str).unwrap_or("list");
    match sub {
        "list" => {
            let dir = paths::models_dir();
            let settings = Settings::load_default();
            for entry in catalog::list_entries(&dir, &settings.model_id) {
                let mark = if entry.active {
                    "*"
                } else if entry.installed {
                    "+"
                } else {
                    " "
                };
                println!(
                    "{mark} {:<22} {:>5.1} MiB  [{}]  {}",
                    entry.id,
                    entry.size_mib,
                    entry.languages.join(","),
                    entry.label
                );
            }
            Ok(())
        }
        "download" | "install" => {
            let id = args
                .get(1)
                .map(String::as_str)
                .unwrap_or("en-es-it-pt");
            let async_via_daemon = args.iter().any(|a| a == "--async");
            if async_via_daemon {
                send_ok(&Request::DownloadModel { id: id.to_string() })?;
                return Ok(());
            }
            let spec = catalog::find_model(id)
                .ok_or_else(|| format!("unknown model '{id}' (run `tinyasr-ctl models list`)"))?;
            let dir = paths::models_dir();
            downloader::download_model_bundle(&dir, spec, |p, step| {
                println!("[{:>3}%] {step}", (p * 100.0).round() as u32);
            })?;
            // Notify running daemon if present so it refreshes asset state & selects the model.
            if UnixStream::connect(paths::socket_path()).is_ok() {
                let _ = send_request(&Request::SelectModel {
                    id: spec.id.to_string(),
                    language: None,
                });
            } else {
                let mut settings = Settings::load_default();
                settings.model_id = spec.id.to_string();
                if !settings.language.eq_ignore_ascii_case("auto")
                    && !spec
                        .languages
                        .iter()
                        .any(|l| l.eq_ignore_ascii_case(&settings.language))
                {
                    settings.language = spec.default_lang.to_string();
                }
                let _ = settings.save_default();
            }
            println!("Installed model '{}' in {}", spec.id, dir.display());
            Ok(())
        }
        "select" | "use" => {
            let id = args
                .get(1)
                .ok_or_else(|| "usage: tinyasr-ctl models select <model-id> [--lang <code>]".to_string())?;
            let mut lang = None;
            let mut i = 2;
            while i < args.len() {
                if matches!(args[i].as_str(), "--lang" | "-l") {
                    i += 1;
                    lang = args.get(i).cloned();
                }
                i += 1;
            }
            send_ok(&Request::SelectModel {
                id: id.clone(),
                language: lang,
            })?;
            Ok(())
        }
        "remove" | "delete" => {
            let id = args
                .get(1)
                .ok_or_else(|| "usage: tinyasr-ctl models remove <model-id>".to_string())?;
            send_ok(&Request::DeleteModel { id: id.clone() })?;
            Ok(())
        }
        other => Err(format!("unknown models subcommand '{other}'")),
    }
}

fn cmd_vocab(args: &[String]) -> Result<(), String> {
    let sub = args.first().map(String::as_str).unwrap_or("list");
    match sub {
        "list" => {
            let snap = fetch_snapshot()?;
            if snap.settings.vocabulary.is_empty() {
                println!("(no custom vocabulary phrases)");
            } else {
                for p in snap.settings.vocabulary {
                    println!("{p}");
                }
            }
            Ok(())
        }
        "add" => {
            let phrase = args[1..].join(" ");
            if phrase.trim().is_empty() {
                return Err("usage: tinyasr-ctl vocab add <phrase>".into());
            }
            send_ok(&Request::AddVocab { phrase })?;
            Ok(())
        }
        "remove" | "rm" => {
            let phrase = args[1..].join(" ");
            if phrase.trim().is_empty() {
                return Err("usage: tinyasr-ctl vocab remove <phrase>".into());
            }
            send_ok(&Request::RemoveVocab { phrase })?;
            Ok(())
        }
        other => Err(format!("unknown vocab subcommand '{other}'")),
    }
}

fn cmd_replace(args: &[String]) -> Result<(), String> {
    let sub = args.first().map(String::as_str).unwrap_or("list");
    match sub {
        "list" => {
            let snap = fetch_snapshot()?;
            if snap.settings.replacements.is_empty() {
                println!("(no text replacement rules)");
            } else {
                for r in snap.settings.replacements {
                    println!("{} => {}", r.from, r.to);
                }
            }
            Ok(())
        }
        "add" => {
            let from = args
                .get(1)
                .ok_or_else(|| "usage: tinyasr-ctl replace add <from> <to>".to_string())?
                .clone();
            let to = args
                .get(2)
                .ok_or_else(|| "usage: tinyasr-ctl replace add <from> <to>".to_string())?
                .clone();
            send_ok(&Request::AddReplacement { from, to })?;
            Ok(())
        }
        "remove" | "rm" => {
            let from = args
                .get(1)
                .ok_or_else(|| "usage: tinyasr-ctl replace remove <from>".to_string())?
                .clone();
            send_ok(&Request::RemoveReplacement { from })?;
            Ok(())
        }
        other => Err(format!("unknown replace subcommand '{other}'")),
    }
}

fn cmd_history(args: &[String]) -> Result<(), String> {
    let sub = args.first().map(String::as_str).unwrap_or("list");
    match sub {
        "list" => {
            let snap = fetch_snapshot()?;
            if snap.history.is_empty() {
                println!("(history empty)");
                return Ok(());
            }
            for e in snap.history {
                println!(
                    "{} [{}|{}|{:.1}s] {}",
                    e.id, e.mode_id, e.language, e.duration_secs, e.text
                );
            }
            Ok(())
        }
        "copy" => {
            if let Some(id) = args.get(1) {
                send_ok(&Request::CopyHistory { id: id.clone() })?;
            } else {
                send_ok(&Request::CopyLast)?;
            }
            Ok(())
        }
        "delete" | "rm" => {
            let id = args
                .get(1)
                .ok_or_else(|| "usage: tinyasr-ctl history delete <id>".to_string())?;
            send_ok(&Request::DeleteHistory { id: id.clone() })?;
            Ok(())
        }
        "clear" => {
            send_ok(&Request::ClearHistory)?;
            Ok(())
        }
        other => Err(format!("unknown history subcommand '{other}'")),
    }
}

fn cmd_set(args: &[String]) -> Result<(), String> {
    if args.len() < 2 {
        return Err("usage: tinyasr-ctl set <key> <value>".into());
    }
    let key = args[0].as_str();
    let val = args[1..].join(" ");
    let mut patch = SettingsPatch::default();
    match key {
        "model" | "model-id" => patch.model_id = Some(val),
        "lang" | "language" => patch.language = Some(val),
        "mode" | "mode-id" => patch.mode_id = Some(val),
        "output" | "output-mode" => {
            let parsed = OutputMode::parse(&val)
                .ok_or_else(|| "valid output modes: type-and-copy, type-only, copy-only, paste-shortcut".to_string())?;
            patch.output_mode = Some(parsed);
        }
        "auto-stop" | "auto-stop-silence" => {
            let secs: u32 = val
                .parse()
                .map_err(|_| "auto-stop must be an integer (0..30 seconds)".to_string())?;
            patch.auto_stop_silence_secs = Some(secs);
        }
        "hud" | "show-hud" => patch.show_hud = Some(parse_bool(&val)?),
        "notify" | "notify-on-complete" => patch.notify_on_complete = Some(parse_bool(&val)?),
        "threads" => {
            let n: usize = val
                .parse()
                .map_err(|_| "threads must be an integer (1..16)".to_string())?;
            patch.threads = Some(n);
        }
        "gain" | "input-gain" | "boost" => {
            let db: f32 = val
                .trim_end_matches("dB")
                .trim_end_matches("db")
                .trim()
                .parse()
                .map_err(|_| "gain must be a number in dB (0..30)".to_string())?;
            patch.input_gain_db = Some(db);
        }
        "agc" | "auto-gain" => patch.auto_gain = Some(parse_bool(&val)?),
        "debug" | "debug-mode" | "spectrogram" => patch.debug_mode = Some(parse_bool(&val)?),
        "source" | "audio-source" => patch.audio_source = Some(val),
        "shortcut" => patch.shortcut = Some(val),
        "llm-url" | "local-llm-url" => patch.local_llm_url = Some(val),
        "llm-model" | "local-llm-model" => patch.local_llm_model = Some(val),
        other => return Err(format!("unknown setting '{other}'")),
    }
    send_ok(&Request::UpdateSettings { patch })?;
    Ok(())
}

fn cmd_transcribe(args: &[String]) -> Result<(), String> {
    let mut path: Option<String> = None;
    let mut language: Option<String> = None;
    let mut mode: Option<String> = None;
    let mut format = "text".to_string();

    let mut i = 0;
    while i < args.len() {
        match args[i].as_str() {
            "--lang" | "--language" | "-l" => {
                i += 1;
                language = args.get(i).cloned();
            }
            "--mode" | "-m" => {
                i += 1;
                mode = args.get(i).cloned();
            }
            "--format" | "-f" => {
                i += 1;
                if let Some(f) = args.get(i) {
                    format = f.to_ascii_lowercase();
                }
            }
            arg if !arg.starts_with('-') && path.is_none() => {
                path = Some(arg.to_string());
            }
            _ => {}
        }
        i += 1;
    }

    let file_path = path.ok_or_else(|| {
        "usage: tinyasr-ctl transcribe <audio-file> [--lang <code>] [--mode <id>] [--format text|srt|vtt|json]"
            .to_string()
    })?;

    if format == "text" {
        let resp = send_ok(&Request::TranscribeFile {
            path: file_path,
            language,
            mode,
        })?;
        if let Response::Ok { text: Some(t), .. } = resp {
            println!("{t}");
        }
        return Ok(());
    }

    // Direct local transcription for timed subtitle / JSON export formats.
    let settings = Settings::load_default();
    let dir = paths::models_dir();
    let spec = catalog::find_model(&settings.model_id)
        .ok_or_else(|| format!("unknown model '{}'", settings.model_id))?;
    let asr_path = catalog::model_file_path(&dir, spec);
    let vad_path = catalog::vad_file_path(&dir);
    let para_path = catalog::para_file_path(&dir);
    if !catalog::is_model_installed(&dir, spec) || !catalog::is_asset_installed(&vad_path) {
        return Err(format!(
            "model '{}' is not installed; run `tinyasr-ctl models download {}`",
            spec.id, spec.id
        ));
    }

    let active_mode = mode
        .as_deref()
        .and_then(|id| settings.mode_by_id(id))
        .unwrap_or_else(|| settings.active_mode());

    let mut models = Models::load_file(&asr_path, &vad_path).map_err(|e| e.to_string())?;
    models.set_threads(settings.threads);
    if active_mode.use_paragraphs && catalog::is_asset_installed(&para_path) {
        let _ = models.set_para_file(Some(&para_path));
    }

    let mut decoder = FileDecoder::open(Path::new(&file_path))?;
    let mut pcm = Vec::new();
    let mut chunk = Vec::with_capacity(SAMPLE_RATE as usize * 4);
    while decoder
        .read_samples(&mut chunk, SAMPLE_RATE as usize * 4)
        .map_err(|e| e.to_string())?
        > 0
    {
        pcm.extend_from_slice(&chunk);
    }
    decoder.finish()?;

    let req_lang = language.unwrap_or_else(|| settings.language.clone());
    let model_langs: Vec<String> = models.langs().into_iter().map(str::to_string).collect();
    let lang = if req_lang.eq_ignore_ascii_case("auto") {
        let lid_path = catalog::lid_file_path(&dir);
        if catalog::is_asset_installed(&lid_path) {
            if let Ok(mut lid) = tinyasr::lid::Model::from_file(&lid_path) {
                if let Ok(vad_bytes) = std::fs::read(&vad_path) {
                    let _ = lid.set_vad(&vad_bytes);
                }
                let cand: Vec<&str> = model_langs.iter().map(String::as_str).collect();
                lid.detect(&pcm, &cand)
                    .map(|(l, _)| l)
                    .unwrap_or_else(|| spec.default_lang.to_string())
            } else {
                spec.default_lang.to_string()
            }
        } else {
            spec.default_lang.to_string()
        }
    } else {
        req_lang
    };

    let mut tx = Transcription::new(&models, &lang, active_mode.beam.max(1))?;
    let mut words: Vec<Word> = Vec::new();
    for piece_pcm in pcm.chunks(SAMPLE_RATE as usize * 10) {
        tx.push(piece_pcm);
        while let Some(w) = tx.next() {
            words.extend(w);
        }
    }
    tx.finish();
    while let Some(w) = tx.next() {
        words.extend(w);
    }

    match format.as_str() {
        "srt" => print!("{}", postprocess::format_srt(&words)),
        "vtt" => print!("{}", postprocess::format_vtt(&words)),
        "json" => {
            let items: Vec<serde_json::Value> = words
                .iter()
                .map(|w| {
                    serde_json::json!({
                        "text": w.text,
                        "start": w.start,
                        "end": w.end,
                        "join": w.join
                    })
                })
                .collect();
            let raw = postprocess::join_words(&words);
            let text = postprocess::apply_mode(&raw, &active_mode, &settings.replacements);
            println!(
                "{}",
                serde_json::to_string_pretty(&serde_json::json!({
                    "language": lang,
                    "mode": active_mode.id,
                    "text": text,
                    "words": items
                }))
                .map_err(|e| e.to_string())?
            );
        }
        other => return Err(format!("unsupported format '{other}' (expected text, srt, vtt, json)")),
    }
    Ok(())
}

fn cmd_verify() -> Result<(), String> {
    println!("TinyASR Engine API:   v{}", tinyasr::version());
    println!("Audio capture:        pw-record={} parec={}", audio::has_binary("pw-record"), audio::has_binary("parec"));
    println!("Wayland output:       wtype={} wl-copy={}", audio::has_binary("wtype"), audio::has_binary("wl-copy"));
    println!("File decoder:         ffmpeg={} curl={}", audio::has_binary("ffmpeg"), audio::has_binary("curl"));

    let snap = fetch_snapshot()?;
    println!("Daemon IPC:           ok (v{}, phase={:?})", snap.version, snap.phase);
    println!("Models dir:           {}", paths::models_dir().display());
    println!(
        "Active model:         {} (installed={}, loaded={}, vad={}, lid={}, para={})",
        snap.settings.model_id,
        snap.assets.active_model_installed,
        snap.assets.active_model_loaded,
        snap.assets.vad_installed,
        snap.assets.lid_installed,
        snap.assets.para_installed
    );

    if !audio::has_binary("pw-record") && !audio::has_binary("parec") {
        return Err("missing audio capture backend (install pipewire or pulseaudio-utils)".into());
    }
    if !audio::has_binary("wtype") && !audio::has_binary("wl-copy") {
        return Err("missing Wayland output backend (install wtype and wl-clipboard)".into());
    }

    // If the active model is installed, run a real in-process TinyASR silence smoke test.
    if snap.assets.active_model_installed && snap.assets.vad_installed {
        let dir = paths::models_dir();
        if let Some(spec) = catalog::find_model(&snap.settings.model_id) {
            let t0 = Instant::now();
            let mut models = Models::load_file(
                catalog::model_file_path(&dir, spec),
                catalog::vad_file_path(&dir),
            )
            .map_err(|e| format!("model load failed: {e}"))?;
            models.set_threads(snap.settings.threads);
            let lang = models
                .langs()
                .first()
                .copied()
                .unwrap_or(spec.default_lang);
            let mut session = tinyasr::Session::new(&models, lang, Default::default())?;
            let silence = vec![0.0f32; SAMPLE_RATE as usize];
            let _ = session.push(&silence);
            let _ = session.finish();
            println!(
                "Inference smoke test: ok ({} loaded & decoded 1.0s in {} ms)",
                spec.id,
                t0.elapsed().as_millis()
            );
        }
    } else {
        println!(
            "Inference smoke test: skipped (download a model via `tinyasr-ctl models download {}`)",
            snap.settings.model_id
        );
    }

    Ok(())
}

fn fetch_snapshot() -> Result<StatusSnapshot, String> {
    match send_ok(&Request::Status)? {
        Response::Ok {
            snapshot: Some(s), ..
        } => Ok(s),
        _ => Err("daemon did not return a status snapshot".into()),
    }
}

fn send_ok(req: &Request) -> Result<Response, String> {
    match send_request(req)? {
        Response::Err { error } => Err(error),
        ok => Ok(ok),
    }
}

fn send_request(req: &Request) -> Result<Response, String> {
    let mut stream = connect_or_spawn()?;
    let _ = stream.set_read_timeout(Some(Duration::from_secs(300)));
    let _ = stream.set_write_timeout(Some(Duration::from_secs(5)));

    let line = serde_json::to_string(req).map_err(|e| e.to_string())?;
    stream
        .write_all(format!("{line}\n").as_bytes())
        .map_err(|e| format!("IPC write failed: {e}"))?;
    stream.flush().map_err(|e| e.to_string())?;

    let mut reader = BufReader::new(stream);
    let mut resp_line = String::new();
    reader
        .read_line(&mut resp_line)
        .map_err(|e| format!("IPC read failed: {e}"))?;
    serde_json::from_str(resp_line.trim()).map_err(|e| format!("invalid daemon response: {e}"))
}

fn connect_or_spawn() -> Result<UnixStream, String> {
    let sock = paths::socket_path();
    if let Ok(stream) = UnixStream::connect(&sock) {
        return Ok(stream);
    }

    let daemon_bin = find_daemon_binary()
        .ok_or_else(|| "tinyasrd binary not found (run `./setup` to build and install)".to_string())?;

    Command::new(&daemon_bin)
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .spawn()
        .map_err(|e| format!("failed to launch {}: {e}", daemon_bin.display()))?;

    let deadline = Instant::now() + Duration::from_secs(3);
    while Instant::now() < deadline {
        if let Ok(stream) = UnixStream::connect(&sock) {
            return Ok(stream);
        }
        std::thread::sleep(Duration::from_millis(40));
    }

    Err(format!(
        "timed out waiting for tinyasrd on {}",
        sock.display()
    ))
}

fn find_daemon_binary() -> Option<PathBuf> {
    if let Ok(exe) = env::current_exe() {
        if let Some(dir) = exe.parent() {
            let sibling = dir.join("tinyasrd");
            if sibling.is_file() {
                return Some(sibling);
            }
        }
    }
    if let Some(path_var) = env::var_os("PATH") {
        for dir in env::split_paths(&path_var) {
            let candidate = dir.join("tinyasrd");
            if candidate.is_file() {
                return Some(candidate);
            }
        }
    }
    let local = paths::home_dir().join(".local/bin/tinyasrd");
    if local.is_file() {
        return Some(local);
    }
    None
}

fn parse_bool(raw: &str) -> Result<bool, String> {
    match raw.trim().to_ascii_lowercase().as_str() {
        "true" | "1" | "yes" | "on" => Ok(true),
        "false" | "0" | "no" | "off" => Ok(false),
        _ => Err(format!("invalid boolean '{raw}' (expected true or false)")),
    }
}

fn print_usage() {
    println!(
        "tinyasr-ctl — offline Superwhisper-style speech-to-text controller for Omarchy

USAGE:
  tinyasr-ctl status [--json]
  tinyasr-ctl stream
  tinyasr-ctl toggle [--mode <id>] [--lang <code>]
  tinyasr-ctl start [--mode <id>] [--lang <code>]
  tinyasr-ctl stop
  tinyasr-ctl cancel
  tinyasr-ctl copy-last
  tinyasr-ctl transcribe <file> [--lang <code>] [--mode <id>] [--format text|srt|vtt|json]
  tinyasr-ctl mode [list|<id>]
  tinyasr-ctl models [list|download <id>|select <id> [--lang <code>]|remove <id>]
  tinyasr-ctl vocab [list|add <phrase>|remove <phrase>]
  tinyasr-ctl replace [list|add <from> <to>|remove <from>]
  tinyasr-ctl history [list|copy [id]|delete <id>|clear]
  tinyasr-ctl set <key> <value>
  tinyasr-ctl --verify

SETTINGS KEYS:
  model, language, mode, output (type-and-copy|type-only|copy-only|paste-shortcut),
  gain (0..30 dB), agc (true|false), debug (true|false), auto-stop (0..30),
  hud (true|false), notify (true|false), threads (1..16), source, shortcut, llm-url, llm-model"
    );
}
