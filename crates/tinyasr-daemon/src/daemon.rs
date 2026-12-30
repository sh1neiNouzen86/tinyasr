use std::fs;
use std::io::{self, BufRead, BufReader, Read, Write};
use std::os::unix::fs::PermissionsExt;
use std::os::unix::net::{UnixListener, UnixStream};
use std::sync::{Arc, Mutex};
use std::time::Duration;
use tinyasr_core::ipc::{MAX_IPC_REQUEST_BYTES, Request, Response, StatusSnapshot};
use tinyasr_core::paths;
use tinyasr_daemon::engine::DaemonEngine;

struct Subscribers {
    clients: Mutex<Vec<UnixStream>>,
}

impl Subscribers {
    fn new() -> Self {
        Self {
            clients: Mutex::new(Vec::new()),
        }
    }

    fn add(&self, mut stream: UnixStream, initial: &StatusSnapshot) {
        let _ = stream.set_write_timeout(Some(Duration::from_secs(2)));
        if let Ok(mut line) = serde_json::to_string(initial) {
            line.push('\n');
            if stream.write_all(line.as_bytes()).is_err() {
                return;
            }
            let _ = stream.flush();
        }
        let mut guard = self.clients.lock().unwrap();
        guard.push(stream);
    }

    fn broadcast(&self, snap: &StatusSnapshot) {
        let Ok(mut payload) = serde_json::to_string(snap) else {
            return;
        };
        payload.push('\n');
        let bytes = payload.as_bytes();
        let mut guard = self.clients.lock().unwrap();
        guard.retain_mut(|client| client.write_all(bytes).is_ok() && client.flush().is_ok());
    }
}

fn main() {
    let sock_path = paths::socket_path();
    if let Err(e) = paths::ensure_parent_dir(&sock_path) {
        eprintln!("tinyasrd: cannot create socket parent dir: {e}");
        std::process::exit(1);
    }

    // Refuse to clobber a healthy running instance; unlink stale sockets only.
    if sock_path.exists() {
        if UnixStream::connect(&sock_path).is_ok() {
            eprintln!("tinyasrd: already running on {}", sock_path.display());
            return;
        }
        let _ = fs::remove_file(&sock_path);
    }

    let listener = match UnixListener::bind(&sock_path) {
        Ok(l) => l,
        Err(e) => {
            eprintln!("tinyasrd: failed to bind {}: {e}", sock_path.display());
            std::process::exit(1);
        }
    };

    if let Err(e) = fs::set_permissions(&sock_path, fs::Permissions::from_mode(0o600)) {
        eprintln!("tinyasrd: failed to chmod socket 0600: {e}");
        let _ = fs::remove_file(&sock_path);
        std::process::exit(1);
    }

    let subscribers = Arc::new(Subscribers::new());
    let sub_ref = Arc::clone(&subscribers);
    let engine = Arc::new(DaemonEngine::new(Arc::new(move |snap| {
        sub_ref.broadcast(&snap);
    })));

    for conn in listener.incoming() {
        match conn {
            Ok(stream) => {
                let eng = Arc::clone(&engine);
                let subs = Arc::clone(&subscribers);
                std::thread::spawn(move || handle_client(stream, eng, subs));
            }
            Err(e) if e.kind() == io::ErrorKind::Interrupted => continue,
            Err(e) => {
                eprintln!("tinyasrd: accept error: {e}");
                std::thread::sleep(Duration::from_millis(50));
            }
        }
    }
}

fn handle_client(mut stream: UnixStream, engine: Arc<DaemonEngine>, subscribers: Arc<Subscribers>) {
    let _ = stream.set_read_timeout(Some(Duration::from_secs(10)));
    let _ = stream.set_write_timeout(Some(Duration::from_secs(30)));

    let reader_stream = match stream.try_clone() {
        Ok(s) => s,
        Err(_) => return,
    };
    let mut limited = BufReader::new(reader_stream.take(MAX_IPC_REQUEST_BYTES as u64 + 1));
    let mut line = String::new();
    match limited.read_line(&mut line) {
        Ok(0) => return,
        Ok(n) if n > MAX_IPC_REQUEST_BYTES => {
            let _ = write_response(&mut stream, &Response::err("request exceeds size limit"));
            return;
        }
        Ok(_) => {}
        Err(_) => return,
    }

    let req: Request = match serde_json::from_str(line.trim()) {
        Ok(r) => r,
        Err(e) => {
            let _ = write_response(&mut stream, &Response::err(format!("invalid request: {e}")));
            return;
        }
    };

    if matches!(req, Request::Subscribe) {
        let _ = stream.set_read_timeout(None);
        let initial = engine.snapshot();
        subscribers.add(stream, &initial);
        return;
    }

    let resp = dispatch(req, &engine);
    let _ = write_response(&mut stream, &resp);
}

fn dispatch(req: Request, engine: &DaemonEngine) -> Response {
    match req {
        Request::Ping => Response::ok_msg("pong", None),
        Request::Status => Response::ok_snapshot(engine.snapshot()),
        Request::Subscribe => Response::err("handled directly"),
        Request::Toggle { mode, language } => match engine.toggle(mode, language) {
            Ok(s) => Response::ok_snapshot(s),
            Err(e) => Response::err(e),
        },
        Request::Start { mode, language } => match engine.start(mode, language) {
            Ok(s) => Response::ok_snapshot(s),
            Err(e) => Response::err(e),
        },
        Request::Stop => match engine.stop() {
            Ok(s) => Response::ok_snapshot(s),
            Err(e) => Response::err(e),
        },
        Request::Cancel => match engine.cancel() {
            Ok(s) => Response::ok_snapshot(s),
            Err(e) => Response::err(e),
        },
        Request::CopyLast => match engine.copy_last() {
            Ok(text) => Response::Ok {
                message: Some("copied".into()),
                text: Some(text),
                snapshot: Some(engine.snapshot()),
            },
            Err(e) => Response::err(e),
        },
        Request::CopyHistory { id } => match engine.copy_history(&id) {
            Ok(text) => Response::Ok {
                message: Some("copied".into()),
                text: Some(text),
                snapshot: Some(engine.snapshot()),
            },
            Err(e) => Response::err(e),
        },
        Request::DeleteHistory { id } => match engine.delete_history(&id) {
            Ok(s) => Response::ok_snapshot(s),
            Err(e) => Response::err(e),
        },
        Request::ClearHistory => match engine.clear_history() {
            Ok(s) => Response::ok_snapshot(s),
            Err(e) => Response::err(e),
        },
        Request::SelectModel { id, language } => match engine.select_model(&id, language) {
            Ok(s) => Response::ok_snapshot(s),
            Err(e) => Response::err(e),
        },
        Request::DownloadModel { id } => match engine.download_model(&id) {
            Ok(s) => Response::ok_snapshot(s),
            Err(e) => Response::err(e),
        },
        Request::DeleteModel { id } => match engine.delete_model(&id) {
            Ok(s) => Response::ok_snapshot(s),
            Err(e) => Response::err(e),
        },
        Request::TranscribeFile {
            path,
            language,
            mode,
        } => match engine.transcribe_file(&path, language, mode) {
            Ok((text, _words)) => Response::Ok {
                message: Some("transcribed".into()),
                text: Some(text),
                snapshot: Some(engine.snapshot()),
            },
            Err(e) => Response::err(e),
        },
        Request::UpdateSettings { patch } => match engine.update_settings(patch) {
            Ok(s) => Response::ok_snapshot(s),
            Err(e) => Response::err(e),
        },
        Request::AddVocab { phrase } => match engine.add_vocab(phrase) {
            Ok(s) => Response::ok_snapshot(s),
            Err(e) => Response::err(e),
        },
        Request::RemoveVocab { phrase } => match engine.remove_vocab(&phrase) {
            Ok(s) => Response::ok_snapshot(s),
            Err(e) => Response::err(e),
        },
        Request::AddReplacement { from, to } => match engine.add_replacement(from, to) {
            Ok(s) => Response::ok_snapshot(s),
            Err(e) => Response::err(e),
        },
        Request::RemoveReplacement { from } => match engine.remove_replacement(&from) {
            Ok(s) => Response::ok_snapshot(s),
            Err(e) => Response::err(e),
        },
    }
}

fn write_response(stream: &mut UnixStream, resp: &Response) -> io::Result<()> {
    let mut json = serde_json::to_string(resp).unwrap_or_else(|_| "{\"ok\":\"false\",\"error\":\"encode\"}".into());
    json.push('\n');
    stream.write_all(json.as_bytes())?;
    stream.flush()
}
