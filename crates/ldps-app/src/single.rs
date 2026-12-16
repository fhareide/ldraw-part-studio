//! One running copy for each user: a second start, or a part sent from
//! tex2ldraw, opens its files as new tabs in the window already open, which
//! comes to the front (`docs/tex2ldraw-bridge-decisions.md`).
//!
//! The first copy listens on `127.0.0.1` at a random port and writes the port
//! and a token to `instance.json` in the settings folder (readable by this user
//! alone). A later start sends the token, then the files as one JSON line, and
//! quits when the window says `ok`. Runs for agents and tests
//! (`--allow-agents`, `LDPS_LIVE_FILE`) and `--new-window` always get their own window.

use serde_json::{Value, json};
use std::io::{BufRead, BufReader, Read, Write};
use std::net::{SocketAddr, TcpListener, TcpStream};
use std::path::PathBuf;
use std::sync::mpsc::{Receiver, channel};
use std::sync::{Arc, OnceLock};
use std::time::Duration;

fn address_file() -> PathBuf {
    crate::settings::config_dir().join("instance.json")
}

/// Does this start get a window of its own, whatever else is running?
pub fn own_window(args: &[String]) -> bool {
    args.iter().any(|a| a == "--new-window" || a == "--allow-agents") || std::env::var_os("LDPS_LIVE_FILE").is_some()
}

/// Hand `files` to the window already running. True when it took them.
pub fn hand_over(files: &[PathBuf]) -> bool {
    let Ok(text) = std::fs::read_to_string(address_file()) else { return false };
    let Ok(v) = serde_json::from_str::<Value>(&text) else { return false };
    let (Some(port), Some(token)) = (v["port"].as_u64(), v["token"].as_str()) else { return false };
    let addr = SocketAddr::from(([127, 0, 0, 1], port as u16));
    let Ok(mut s) = TcpStream::connect_timeout(&addr, Duration::from_millis(500)) else { return false };
    let _ = s.set_read_timeout(Some(Duration::from_secs(5)));
    let files: Vec<String> = files.iter().map(|f| std::path::absolute(f).unwrap_or_else(|_| f.clone()).display().to_string()).collect();
    let msg = format!("{token}\n{}\n", json!({ "open": files }));
    if s.write_all(msg.as_bytes()).is_err() {
        return false;
    }
    let mut answer = String::new();
    let _ = BufReader::new(s).read_line(&mut answer);
    answer.trim() == "ok"
}

/// The listening side, in the window: files handed over arrive on `files`
/// (an empty list: only come to the front).
pub struct Instance {
    pub files: Receiver<Vec<PathBuf>>,
    file: PathBuf,
    text: String,
}

/// Wakes the window when files arrive; set once it exists.
static WAKE: OnceLock<eframe::egui::Context> = OnceLock::new();

pub fn set_context(ctx: &eframe::egui::Context) {
    let _ = WAKE.set(ctx.clone());
}

impl Instance {
    pub fn start() -> std::io::Result<Instance> {
        let listener = TcpListener::bind(("127.0.0.1", 0))?;
        let port = listener.local_addr()?.port();
        let token = Arc::new(crate::live::new_token()?);
        let file = address_file();
        let text = json!({ "port": port, "token": *token, "pid": std::process::id() }).to_string();
        crate::live::write_private(&file, &text)?;
        let (tx, files) = channel();
        std::thread::spawn(move || {
            for s in listener.incoming().flatten() {
                let (tx, token) = (tx.clone(), token.clone());
                std::thread::spawn(move || {
                    let _ = s.set_read_timeout(Some(Duration::from_secs(5)));
                    let mut r = BufReader::new(s.try_clone()?.take(64 * 1024));
                    let mut line = String::new();
                    r.read_line(&mut line)?;
                    if line.trim() != token.as_str() {
                        return Ok::<(), std::io::Error>(());
                    }
                    line.clear();
                    r.read_line(&mut line)?;
                    let v: Value = serde_json::from_str(&line).unwrap_or_default();
                    let paths =
                        v["open"].as_array().map(|a| a.iter().filter_map(|p| p.as_str().map(PathBuf::from)).collect()).unwrap_or_default();
                    let _ = tx.send(paths);
                    if let Some(ctx) = WAKE.get() {
                        ctx.request_repaint();
                    }
                    (&s).write_all(b"ok\n")
                });
            }
        });
        Ok(Instance { files, file, text })
    }
}

impl Drop for Instance {
    fn drop(&mut self) {
        // only our own: a copy started later may have taken the file over
        if std::fs::read_to_string(&self.file).is_ok_and(|t| t == self.text) {
            let _ = std::fs::remove_file(&self.file);
        }
    }
}
