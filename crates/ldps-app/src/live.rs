//! The live link: `--mcp` (an MCP server for AI agents, in `mcp.rs`) reaches the
//! open window through it, off unless the user lets agents in (Settings, or
//! `--allow-agents` for one run). Made after Kinebrick Studio's.
//!
//! The window listens on `127.0.0.1` at a random port; the port and a token
//! are in `live.json` in the settings folder, which only this user can read.
//! One JSON message a line: the token first, then requests ([`Op`]), each
//! answered `{"ok": ...}` or `{"error": "..."}`. Requests go to the frame
//! loop through a channel, and the listener asks for a repaint so a window
//! that is not drawing picks them up.

use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use std::io::{self, BufRead, BufReader, Read, Write};
use std::net::{IpAddr, Ipv4Addr, Shutdown, SocketAddr, TcpListener, TcpStream};
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::mpsc::{Receiver, Sender, channel};
use std::sync::{Arc, Mutex};
use std::time::Duration;

/// The longest line the window reads (a picture in a reply is not limited).
const MAX_REQUEST: u64 = 256 * 1024;
/// How long a connection may take to give its token.
const AUTH_WAIT: Duration = Duration::from_secs(5);
/// How long `--mcp` waits for an answer: a dialog may hold the frame loop.
const ANSWER_WAIT: Duration = Duration::from_secs(120);

/// Where something is, for the input tools: a point in 3D (in the
/// coordinates of the file being edited, as the 3D view draws it), a point
/// in the window (in points), or a line in the text.
#[derive(Debug, Clone, Default, Serialize, Deserialize, schemars::JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct At {
    /// A point in the 3D view's model coordinates `[x, y, z]`: those of the
    /// file being edited (a subfile's own, with one open).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub world: Option<[f64; 3]>,
    /// With `world`: the point is in the part's coordinates instead.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub part: bool,
    /// A point in the window, in points from its top left `[x, y]`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub screen: Option<[f32; 2]>,
    /// A line in the text, numbered as the editor shows it (from 1).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub line: Option<usize>,
    /// With `line`: the unfolded subfile the line is in (its name in the
    /// part, `s/123s01.dat`); without, the lines of the file shown.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub file: Option<String>,
    /// With `line`: the character in it (from 1); else its start.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub column: Option<usize>,
}

/// Modifier keys held during a gesture.
#[derive(Debug, Clone, Copy, Default, Serialize, Deserialize, schemars::JsonSchema)]
pub struct Mods {
    #[serde(default)]
    pub ctrl: bool,
    #[serde(default)]
    pub shift: bool,
    #[serde(default)]
    pub alt: bool,
}

/// One thing done with the mouse or the keyboard.
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(tag = "gesture", rename_all = "snake_case")]
pub enum Gesture {
    Click { at: At, button: String, mods: Mods, double: bool },
    Drag { from: At, to: At, button: String, mods: Mods },
    Hover { at: At },
    Scroll { at: At, lines: f32 },
    Key { key: String, mods: Mods, repeat: u32 },
    Type { text: String },
}

/// Edits to the lines of the file being edited (numbered from 1).
#[derive(Debug, Clone, Serialize, Deserialize, schemars::JsonSchema)]
#[serde(tag = "edit", rename_all = "snake_case")]
pub enum LineEdit {
    /// Line `line` becomes `text`.
    Set { line: usize, text: String },
    /// `lines` go in after line `after` (0: at the top).
    Insert { after: usize, lines: Vec<String> },
    /// `count` lines go, from line `line`.
    Delete { line: usize, count: usize },
}

/// What an agent can ask of the window.
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(tag = "op", rename_all = "snake_case")]
pub enum Op {
    Status,
    /// The text as the editor shows it (unfolded subfiles in it), lines
    /// `from..=to` (from 1).
    Text {
        from: usize,
        to: usize,
    },
    Problems {
        selected_only: bool,
    },
    History,
    /// A picture: `window`, `view` (the 3D view) or `text`.
    Picture {
        area: String,
        max_width: u32,
    },
    Input {
        gestures: Vec<Gesture>,
    },
    Select {
        lines: Vec<usize>,
        vertices: Vec<[f64; 3]>,
        add: bool,
    },
    SetMode {
        mode: Option<String>,
        inline_edit: Option<bool>,
        xray: Option<bool>,
    },
    EditLines {
        edits: Vec<LineEdit>,
        label: String,
    },
    Undo {
        redo: bool,
    },
    Open {
        file: String,
    },
    Save {
        file: Option<String>,
        replace: bool,
    },
}

/// A request on its way to the frame loop, and where its answer goes.
#[derive(Debug)]
pub struct Request {
    pub op: Op,
    pub reply: Sender<Result<Value, String>>,
}

#[derive(Serialize, Deserialize)]
struct Address {
    port: u16,
    token: String,
}

/// The command that adds this app's MCP server to Claude Code.
pub fn agent_command() -> String {
    let exe = std::env::current_exe().map_or_else(|_| "ldps-app".to_string(), |p| p.display().to_string());
    format!("claude mcp add ldraw-part-studio --scope user -- \"{exe}\" --mcp")
}

/// The file with the port and token; `LDPS_LIVE_FILE` moves it (tests).
fn address_file() -> PathBuf {
    std::env::var_os("LDPS_LIVE_FILE").map_or_else(|| crate::settings::config_dir().join("live.json"), PathBuf::from)
}

/// Readable by this user alone: `%APPDATA%` is on Windows, the mode elsewhere.
pub(crate) fn write_private(path: &std::path::Path, text: &str) -> io::Result<()> {
    if let Some(dir) = path.parent() {
        std::fs::create_dir_all(dir)?;
    }
    let _ = std::fs::remove_file(path);
    let mut o = std::fs::OpenOptions::new();
    o.write(true).create_new(true);
    #[cfg(unix)]
    std::os::unix::fs::OpenOptionsExt::mode(&mut o, 0o600);
    o.open(path)?.write_all(text.as_bytes())
}

pub(crate) fn new_token() -> io::Result<String> {
    let mut bytes = [0u8; 32];
    getrandom::fill(&mut bytes).map_err(|e| io::Error::other(e.to_string()))?;
    Ok(bytes.iter().map(|b| format!("{b:02x}")).collect())
}

/// The listening side, in the window. Dropping it closes every connection.
pub struct Live {
    addr: SocketAddr,
    file: PathBuf,
    text: String,
    stop: Arc<AtomicBool>,
    peers: Arc<Mutex<Vec<TcpStream>>>,
    connected: Arc<AtomicUsize>,
    /// Requests for the frame loop.
    pub requests: Receiver<Request>,
}

impl Live {
    /// Listens, and writes the address file. `wake` asks for a frame.
    pub fn start(wake: impl Fn() + Send + Sync + 'static) -> io::Result<Self> {
        let listener = TcpListener::bind((Ipv4Addr::LOCALHOST, 0))?;
        let addr = listener.local_addr()?;
        let token = new_token()?;
        let file = address_file();
        let text = serde_json::to_string(&Address { port: addr.port(), token: token.clone() }).map_err(io::Error::other)?;
        write_private(&file, &text)?;
        let (tx, requests) = channel();
        let live = Self { addr, file, text, stop: Arc::default(), peers: Arc::default(), connected: Arc::default(), requests };
        let (stop, peers, connected, wake) = (live.stop.clone(), live.peers.clone(), live.connected.clone(), Arc::new(wake));
        std::thread::spawn(move || {
            for stream in listener.incoming().flatten() {
                if stop.load(Ordering::Relaxed) {
                    break;
                }
                let (token, tx, peers, connected, wake) = (token.clone(), tx.clone(), peers.clone(), connected.clone(), wake.clone());
                std::thread::spawn(move || {
                    if let Err(e) = serve(stream, &token, &tx, &peers, &connected, &*wake) {
                        eprintln!("live link: {e}");
                    }
                });
            }
        });
        Ok(live)
    }

    /// Agents connected now.
    pub fn connected(&self) -> usize {
        self.connected.load(Ordering::Relaxed)
    }
}

impl Drop for Live {
    fn drop(&mut self) {
        self.stop.store(true, Ordering::Relaxed);
        // Wakes the thread waiting in `accept`.
        let _ = TcpStream::connect_timeout(&self.addr, Duration::from_millis(200));
        if let Ok(peers) = self.peers.lock() {
            for p in peers.iter() {
                let _ = p.shutdown(Shutdown::Both);
            }
        }
        // Only its own: another window may have written it since.
        if std::fs::read_to_string(&self.file).is_ok_and(|t| t == self.text) {
            let _ = std::fs::remove_file(&self.file);
        }
    }
}

/// One line, at most [`MAX_REQUEST`] long; `None` at the end or past it.
fn read_line(reader: &mut BufReader<TcpStream>) -> io::Result<Option<String>> {
    let mut line = String::new();
    reader.by_ref().take(MAX_REQUEST).read_line(&mut line)?;
    Ok(line.ends_with('\n').then_some(line))
}

fn serve(
    stream: TcpStream,
    token: &str,
    tx: &Sender<Request>,
    peers: &Mutex<Vec<TcpStream>>,
    connected: &AtomicUsize,
    wake: &(dyn Fn() + Send + Sync),
) -> io::Result<()> {
    stream.set_read_timeout(Some(AUTH_WAIT))?;
    let mut writer = stream.try_clone()?;
    let mut reader = BufReader::new(stream.try_clone()?);
    let Some(line) = read_line(&mut reader)? else { return Ok(()) };
    if serde_json::from_str::<Value>(&line).ok().as_ref().and_then(|v| v["token"].as_str()) != Some(token) {
        return Ok(());
    }
    // On every handle: on Windows a clone keeps the timeout it was made with.
    stream.set_read_timeout(None)?;
    reader.get_ref().set_read_timeout(None)?;
    if let Ok(mut p) = peers.lock() {
        p.push(stream);
    }
    writeln!(writer, "{}", json!({"ok": true}))?;
    connected.fetch_add(1, Ordering::Relaxed);
    wake();
    let served = (|| {
        while let Some(line) = read_line(&mut reader)? {
            let answer = match serde_json::from_str::<Op>(&line) {
                Err(e) => Err(format!("bad request: {e}")),
                Ok(op) => {
                    let (reply, rx) = channel();
                    if tx.send(Request { op, reply }).is_err() {
                        Err("the window is closing".to_string())
                    } else {
                        wake();
                        rx.recv().unwrap_or_else(|_| Err("the window dropped the request".into()))
                    }
                }
            };
            let line = match answer {
                Ok(v) => json!({"ok": v}),
                Err(e) => json!({"error": e}),
            };
            writeln!(writer, "{line}")?;
        }
        Ok(())
    })();
    connected.fetch_sub(1, Ordering::Relaxed);
    wake();
    served
}

/// The other side, in `--mcp`.
pub struct Client {
    writer: TcpStream,
    reader: BufReader<TcpStream>,
}

pub const CLOSED: &str =
    "LDraw Part Studio is not open with agents allowed. Open it and turn on Settings > AI agents (or start it with --allow-agents).";

impl Client {
    pub fn connect() -> Result<Self, String> {
        let a: Address = serde_json::from_str(&std::fs::read_to_string(address_file()).map_err(|_| CLOSED)?).map_err(|_| CLOSED)?;
        let at = SocketAddr::new(IpAddr::V4(Ipv4Addr::LOCALHOST), a.port);
        let stream = TcpStream::connect_timeout(&at, Duration::from_secs(2)).map_err(|_| CLOSED)?;
        stream.set_read_timeout(Some(ANSWER_WAIT)).map_err(|e| e.to_string())?;
        let mut c = Self { writer: stream.try_clone().map_err(|e| e.to_string())?, reader: BufReader::new(stream) };
        writeln!(c.writer, "{}", json!({"token": a.token})).map_err(|e| e.to_string())?;
        c.read().map_err(|_| "the window refused the token in its own file".to_string())?;
        Ok(c)
    }

    fn read(&mut self) -> io::Result<Value> {
        let mut line = String::new();
        if self.reader.read_line(&mut line)? == 0 {
            return Err(io::ErrorKind::UnexpectedEof.into());
        }
        serde_json::from_str(&line).map_err(io::Error::other)
    }

    /// The window's answer. The outer error means the connection is gone.
    pub fn call(&mut self, op: &Op) -> io::Result<Result<Value, String>> {
        writeln!(self.writer, "{}", serde_json::to_string(op).map_err(io::Error::other)?)?;
        let mut v = self.read()?;
        Ok(match v["error"].as_str() {
            Some(e) => Err(e.to_string()),
            None => Ok(v["ok"].take()),
        })
    }
}
