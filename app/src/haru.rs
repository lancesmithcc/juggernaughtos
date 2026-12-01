//! Haru-4B live voice in the desktop window.
//!
//! Haru is a full-duplex speech model: it hears the owner and answers in its own
//! words. It can't run tools, can't voice another model's text and doesn't
//! transcribe the owner, so it is the conversation, not the agent:
//!
//! * The window streams the mic (48 kHz float32) over `/native/haru` to this
//!   server, which feeds Haru's local socket server (`haru_mlx.native`, a Python
//!   sidecar started on demand) and plays Haru's frames back.
//! * The same mic audio is cut into utterances and transcribed on this Mac with
//!   whisper (`crate::speech`), so the owner's own words are known. Words that are
//!   just Haru's voice coming back through the speakers are dropped.
//! * When the owner says "go ahead" (or presses Ask Juggernaught), their words,
//!   never Haru's, go to the connected intelligence as an ordinary chat turn:
//!   tools, approvals and Assets work exactly as typed chat.
//!
//! Native window only (session + native cookie); nothing here is reachable from a
//! browser or the public site. Audio and text are never stored or logged.

use crate::server::{session_user, AppState};
use axum::extract::ws::{Message, WebSocket, WebSocketUpgrade};
use axum::extract::State;
use axum::http::{HeaderMap, StatusCode};
use axum::response::{IntoResponse, Response};
use serde_json::{json, Value};
use std::path::{Path, PathBuf};
use std::time::Duration;
use tokio::io::{AsyncBufReadExt, AsyncReadExt, AsyncWriteExt};

const AUDIO: u8 = 0x01;
const START: u8 = 0x02;
const PREPARE: u8 = 0x03;
const HELLO: u8 = 0x10;
const FRAME: u8 = 0x11;
const TEXT: u8 = 0x12;
const ERROR: u8 = 0x14;
const READY: u8 = 0x15;
/// Longest message we accept from the sidecar (a frame is ~26 KB; ASSETS a few KB).
const MAX_MESSAGE: usize = 4 * 1024 * 1024;
/// Loading 10 GB of weights and timing a step can take a while on first start.
const START_TIMEOUT: Duration = Duration::from_secs(300);

/// Where Haru lives: `JUGG_HARU_DIR`, else `haru/` beside the workspace data.
pub fn dir(cfg: &jugg_core::Config) -> PathBuf {
    if let Some(d) = std::env::var_os("JUGG_HARU_DIR") {
        return d.into();
    }
    cfg.data_dir.parent().unwrap_or(&cfg.data_dir).join("haru")
}

fn python(dir: &Path) -> PathBuf {
    dir.join("venv/bin/python")
}

/// The model's weights in the Hugging Face cache under `dir/hf`, if fully downloaded.
fn weights(dir: &Path) -> Option<PathBuf> {
    let snaps = dir.join("hf/hub/models--higurashi-ai--Haru-4B/snapshots");
    std::fs::read_dir(snaps).ok()?.filter_map(|e| e.ok()).map(|e| e.path().join("model.safetensors")).find(|p| {
        // A symlink into blobs/; a partial download has no snapshot link yet.
        std::fs::metadata(p).map(|m| m.len() > 5_000_000_000).unwrap_or(false)
    })
}

/// The voice Haru speaks with: `voice.wav` (or .flac) in its folder, if any.
fn voice(dir: &Path) -> Option<PathBuf> {
    ["voice.wav", "voice.flac"].iter().map(|n| dir.join(n)).find(|p| p.is_file())
}

/// Whether Haru can run here, and if not, why (shown to the owner).
pub fn status(cfg: &jugg_core::Config) -> Result<(), String> {
    if !cfg!(all(target_os = "macos", target_arch = "aarch64")) {
        return Err("Haru runs on Apple silicon Macs.".into());
    }
    let d = dir(cfg);
    if !python(&d).is_file() || !d.join("venv/lib").exists() {
        return Err(format!("Haru isn't installed. It needs about 12 GB: its runtime and the Haru-4B model in {}.", d.display()));
    }
    if weights(&d).is_none() {
        return Err("The Haru-4B model is still downloading (about 10.6 GB). Try again when it's done.".into());
    }
    Ok(())
}

/// Unload Haru (about 10 GB) when no voice conversation has used it for this long.
const IDLE_STOP: Duration = Duration::from_secs(10 * 60);

/// Runs the sidecar and ends it when this app goes away. Statics are never
/// dropped at exit, so `kill_on_drop` alone left a 10 GB Python process behind
/// after every session (and after a crash). The watchdog holds the read end of
/// a pipe only this process writes to: when the app quits or dies the pipe
/// closes, `read` returns, and the sidecar is stopped.
const WATCHDOG: &str = r#"exec 3<&0 0</dev/null
"$1" -m haru_mlx.native --socket "$2" &
c=$!
( read _ <&3; kill "$c" 2>/dev/null ) &
r=$!
exec 3<&-
wait "$c"; s=$?
kill "$r" 2>/dev/null
rm -f "$2"
exit $s"#;

/// The running sidecar: the watchdog shell, its pipe (closing it stops Haru),
/// and the socket.
struct Sidecar {
    child: tokio::process::Child,
    _alive: tokio::process::ChildStdin,
    sock: PathBuf,
}

static SIDECAR: tokio::sync::Mutex<Option<Sidecar>> = tokio::sync::Mutex::const_new(None);
/// Voice conversations using Haru right now, and a count of every one started
/// (an idle stop only fires if nothing started meanwhile).
static IN_USE: std::sync::atomic::AtomicUsize = std::sync::atomic::AtomicUsize::new(0);
static SESSIONS: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);

/// Stop the sidecar (closing its pipe lets the watchdog end Python cleanly).
async fn stop_sidecar(why: &str) {
    if let Some(mut s) = SIDECAR.lock().await.take() {
        drop(s._alive);
        if tokio::time::timeout(Duration::from_secs(10), s.child.wait()).await.is_err() {
            let _ = s.child.kill().await;
        }
        let _ = std::fs::remove_file(&s.sock);
        tracing::info!(why, "haru stopped");
    }
}

/// One voice conversation is using Haru; when the last one ends and nothing new
/// starts for [`IDLE_STOP`], Haru is unloaded.
struct InUse;

impl InUse {
    fn new() -> Self {
        IN_USE.fetch_add(1, std::sync::atomic::Ordering::SeqCst);
        SESSIONS.fetch_add(1, std::sync::atomic::Ordering::SeqCst);
        InUse
    }
}

impl Drop for InUse {
    fn drop(&mut self) {
        use std::sync::atomic::Ordering::SeqCst;
        if IN_USE.fetch_sub(1, SeqCst) != 1 {
            return;
        }
        let seen = SESSIONS.load(SeqCst);
        if let Ok(rt) = tokio::runtime::Handle::try_current() {
            rt.spawn(async move {
                tokio::time::sleep(IDLE_STOP).await;
                if IN_USE.load(SeqCst) == 0 && SESSIONS.load(SeqCst) == seen {
                    stop_sidecar("idle").await;
                }
            });
        }
    }
}

/// Sockets left in the temp folder by sidecars of app runs that are gone.
fn sweep_stale_sockets() {
    let Ok(rd) = std::fs::read_dir(std::env::temp_dir()) else { return };
    let me = std::process::id();
    for e in rd.flatten() {
        let name = e.file_name().to_string_lossy().into_owned();
        let Some(pid) = name.strip_prefix("jugg-haru-").and_then(|n| n.strip_suffix(".sock")).and_then(|p| p.parse::<u32>().ok()) else { continue };
        // Signal 0 only asks whether the process exists.
        let alive = pid == me || std::process::Command::new("/bin/kill").args(["-0", &pid.to_string()]).stderr(std::process::Stdio::null()).status().is_ok_and(|s| s.success());
        if !alive {
            let _ = std::fs::remove_file(e.path());
        }
    }
}

/// Start Haru's socket server if it isn't running, and return its socket.
async fn ensure_running(cfg: &jugg_core::Config) -> Result<PathBuf, String> {
    status(cfg)?;
    let mut slot = SIDECAR.lock().await;
    if let Some(s) = slot.as_mut() {
        if s.child.try_wait().ok().flatten().is_none() && s.sock.exists() {
            return Ok(s.sock.clone());
        }
    }
    *slot = None;
    sweep_stale_sockets();
    let d = dir(cfg);
    // Short enough for macOS's 104-byte socket path limit.
    let sock = std::env::temp_dir().join(format!("jugg-haru-{}.sock", std::process::id()));
    let mut child = tokio::process::Command::new("/bin/sh")
        .args(["-c", WATCHDOG, "haru-watchdog"])
        .arg(python(&d))
        .arg(&sock)
        .env_clear()
        .env("PATH", "/usr/bin:/bin")
        .env("HOME", &d)
        .env("HF_HOME", d.join("hf"))
        // Installed already: never reach the network from here.
        .env("HF_HUB_OFFLINE", "1")
        .env("HF_HUB_DISABLE_TELEMETRY", "1")
        .env("PYTHONUNBUFFERED", "1")
        .current_dir(&d)
        .stdin(std::process::Stdio::piped())
        .stdout(std::process::Stdio::piped())
        .stderr(std::process::Stdio::null())
        .kill_on_drop(true)
        .spawn()
        .map_err(|e| format!("Couldn't start Haru: {e}"))?;
    let alive = child.stdin.take().ok_or("Couldn't start Haru")?;
    let stdout = child.stdout.take().ok_or("Haru gave no output")?;
    let mut lines = tokio::io::BufReader::new(stdout).lines();
    let ready = tokio::time::timeout(START_TIMEOUT, async {
        while let Ok(Some(line)) = lines.next_line().await {
            if line.contains("[native] ready on") {
                return true;
            }
        }
        false
    })
    .await;
    if !matches!(ready, Ok(true)) {
        drop(alive);
        let _ = tokio::time::timeout(Duration::from_secs(10), child.wait()).await;
        let _ = child.kill().await;
        return Err("Haru didn't start (loading the model failed or took too long).".into());
    }
    // Keep draining its output: a full pipe would stall the sidecar.
    tokio::spawn(async move { while let Ok(Some(_)) = lines.next_line().await {} });
    tracing::info!("haru ready");
    *slot = Some(Sidecar { child, _alive: alive, sock: sock.clone() });
    Ok(sock)
}

/// Haru's character: the voice of this business's studio, which talks things
/// through while Juggernaught does the work. (A base model: this guides it, it
/// doesn't bind it, which is why the window labels Haru as conversation only.)
fn card(b: &jugg_brand::BrandStandards) -> Value {
    let business = if b.name.trim().is_empty() || b.name == "Juggernaught" { "the business".to_string() } else { b.name.trim().to_string() };
    json!({
        "name": "Haru",
        "persona": format!("Haru is the go-between for {business} and Juggernaught, the creative studio that does all the actual work: logos, social posts, flyers, images, videos, website changes. Haru can't make anything itself. Haru's job is to help the owner say clearly what they want, then pass it to Juggernaught. Warm, upbeat and brief: a sentence or two at a time. Haru never claims to have made or changed anything."),
        "backchannel": "mid",
        "relationship": format!("Haru works alongside the owner of {business} every day and hands their requests to Juggernaught."),
        "situation": "The owner talks through what they'd like. Haru asks one or two short questions only if something important is missing (what it's for, what it should say), then says something like \"Sounds good, say go ahead and I'll pass it to Juggernaught.\" When the owner says it has been sent to Juggernaught, that request is done: Haru says something like \"Great, it's on its way\" and moves on to whatever is next without asking about it again. When the owner says Juggernaught finished something, Haru is pleased and asks what's next.",
    })
}

async fn read_msg(r: &mut (impl tokio::io::AsyncRead + Unpin)) -> std::io::Result<(u8, Vec<u8>)> {
    let mut head = [0u8; 5];
    r.read_exact(&mut head).await?;
    let len = u32::from_le_bytes([head[1], head[2], head[3], head[4]]) as usize;
    if len > MAX_MESSAGE {
        return Err(std::io::Error::other("message too large"));
    }
    let mut body = vec![0u8; len];
    r.read_exact(&mut body).await?;
    Ok((head[0], body))
}

fn msg(kind: u8, payload: &[u8]) -> Vec<u8> {
    let mut m = Vec::with_capacity(5 + payload.len());
    m.push(kind);
    m.extend_from_slice(&(payload.len() as u32).to_le_bytes());
    m.extend_from_slice(payload);
    m
}

/// GET /native/haru: the live voice WebSocket (app window only).
pub async fn ws(State(st): State<AppState>, headers: HeaderMap, upgrade: Result<WebSocketUpgrade, axum::extract::ws::rejection::WebSocketUpgradeRejection>) -> Response {
    // The gate runs before anything else, upgrade or not.
    if session_user(&st, &headers).await.is_none() {
        return (StatusCode::UNAUTHORIZED, "Sign in first.").into_response();
    }
    if !crate::native::is_native(&st, &headers) {
        return (StatusCode::FORBIDDEN, "Haru works only in the Juggernaught app.").into_response();
    }
    match upgrade {
        Ok(u) => u.max_message_size(512 * 1024).on_upgrade(move |socket| bridge(st, socket)),
        Err(e) => e.into_response(),
    }
}

async fn send_json(ws: &tokio::sync::Mutex<futures::stream::SplitSink<WebSocket, Message>>, v: Value) -> bool {
    use futures::SinkExt;
    ws.lock().await.send(Message::Text(v.to_string().into())).await.is_ok()
}

async fn bridge(st: AppState, socket: WebSocket) {
    use futures::{SinkExt, StreamExt};
    let (tx, mut rx) = socket.split();
    let tx = std::sync::Arc::new(tokio::sync::Mutex::new(tx));
    let _ = send_json(&tx, json!({ "type": "status", "message": "Starting Haru… (the first start loads the model, up to a minute)" })).await;
    // Held for this conversation; the last one out starts the idle countdown.
    let _in_use = InUse::new();
    let sock = match ensure_running(&st.cfg).await {
        Ok(s) => s,
        Err(e) => {
            let _ = send_json(&tx, json!({ "type": "error", "message": e })).await;
            return;
        }
    };
    let stream = match tokio::net::UnixStream::connect(&sock).await {
        Ok(s) => s,
        Err(e) => {
            let _ = send_json(&tx, json!({ "type": "error", "message": format!("Couldn't reach Haru: {e}") })).await;
            return;
        }
    };
    let (mut hr, hw) = stream.into_split();
    let hw = std::sync::Arc::new(tokio::sync::Mutex::new(hw));
    let brand = st.brand.read().await.clone();
    let d = dir(&st.cfg);
    let mut request = json!({ "card": card(&brand), "language": "en", "speak_first": true });
    if let Some(v) = voice(&d) {
        request["reference_path"] = json!(v.to_string_lossy());
    }
    let body = request.to_string().into_bytes();
    // Start preparing the prompt at once: START then answers quickly.
    if hw.lock().await.write_all(&msg(PREPARE, &body)).await.is_err() {
        let _ = send_json(&tx, json!({ "type": "error", "message": "Haru is busy in another window." })).await;
        return;
    }
    let (heard_tx, heard_rx) = tokio::sync::mpsc::channel::<Vec<f32>>(256);
    // Mic audio goes to Haru only once the conversation is ready (HELLO): audio sent
    // while the prompt is prepared would be replayed in a burst, which garbles the start.
    let live = std::sync::Arc::new(std::sync::atomic::AtomicBool::new(false));
    // Spoken notes Haru hears in place of the mic (48 kHz): "sent to Juggernaught", "done".
    let inject = std::sync::Arc::new(std::sync::Mutex::new(std::collections::VecDeque::<f32>::new()));
    let haru_words = std::sync::Arc::new(std::sync::Mutex::new(std::collections::VecDeque::<(std::time::Instant, String)>::new()));

    // Haru → window: frames as binary, everything else as JSON.
    let (tx2, words2, live2) = (tx.clone(), haru_words.clone(), live.clone());
    let from_haru = tokio::spawn(async move {
        loop {
            let Ok((kind, body)) = read_msg(&mut hr).await else { break };
            let ok = match kind {
                FRAME if body.len() > 8 => tx2.lock().await.send(Message::Binary(body[8..].to_vec().into())).await.is_ok(),
                TEXT => {
                    let text = String::from_utf8_lossy(&body).to_string();
                    if let Ok(mut w) = words2.lock() {
                        w.push_back((std::time::Instant::now(), text.clone()));
                        while w.front().is_some_and(|(t, _)| t.elapsed() > Duration::from_secs(30)) {
                            w.pop_front();
                        }
                    }
                    send_json(&tx2, json!({ "type": "haru", "text": text })).await
                }
                HELLO => {
                    live2.store(true, std::sync::atomic::Ordering::SeqCst);
                    send_json(&tx2, json!({ "type": "hello", "info": serde_json::from_slice::<Value>(&body).unwrap_or_default() })).await
                }
                READY => send_json(&tx2, json!({ "type": "ready", "info": serde_json::from_slice::<Value>(&body).unwrap_or_default() })).await,
                ERROR => send_json(&tx2, json!({ "type": "error", "message": serde_json::from_slice::<Value>(&body).ok().and_then(|v| v["message"].as_str().map(str::to_string)).unwrap_or_else(|| "Haru stopped.".into()) })).await,
                _ => true,
            };
            if !ok {
                break;
            }
        }
        let _ = send_json(&tx2, json!({ "type": "closed" })).await;
    });

    // The owner's words: utterances from the same mic audio, transcribed on this Mac.
    let (st2, tx3, words3) = (st.clone(), tx.clone(), haru_words.clone());
    let listener = tokio::spawn(async move { listen(st2, heard_rx, tx3, words3).await });

    // Window → Haru: the mic, and the start signal.
    let mut started = false;
    while let Some(Ok(m)) = rx.next().await {
        match m {
            Message::Binary(b) if started && live.load(std::sync::atomic::Ordering::SeqCst) => {
                let pcm: Vec<f32> = b.chunks_exact(4).map(|c| f32::from_le_bytes([c[0], c[1], c[2], c[3]])).collect();
                // A note waiting to be heard replaces the mic for its length.
                let to_haru: Vec<f32> = match inject.lock() {
                    Ok(mut q) if !q.is_empty() => pcm.iter().map(|m| q.pop_front().unwrap_or(*m)).collect(),
                    _ => pcm.clone(),
                };
                let bytes: Vec<u8> = to_haru.iter().flat_map(|x| x.to_le_bytes()).collect();
                if hw.lock().await.write_all(&msg(AUDIO, &bytes)).await.is_err() {
                    break;
                }
                let _ = heard_tx.try_send(pcm);
            }
            Message::Text(t) if started => {
                // {"type":"tell","text":…}: a short note Haru hears (spoken locally with Kokoro).
                let v: Value = serde_json::from_str(&t).unwrap_or_default();
                if v["type"] == "tell" {
                    let text: String = v["text"].as_str().unwrap_or_default().chars().take(300).collect();
                    let (inject, haru_dir) = (inject.clone(), dir(&st.cfg));
                    tokio::spawn(async move {
                        if let Ok(wav) = crate::local_voice::speak(Some(haru_dir), &text, Some("af_heart")).await {
                            if let Some((s, rate)) = crate::local_voice::wav_samples(&wav) {
                                let up = resample(&s, rate, 48_000);
                                if let Ok(mut q) = inject.lock() {
                                    q.extend(up);
                                }
                            }
                        }
                    });
                }
            }
            Message::Text(t) if !started && serde_json::from_str::<Value>(&t).ok().is_some_and(|v| v["type"] == "start") => {
                if hw.lock().await.write_all(&msg(START, &body)).await.is_err() {
                    break;
                }
                started = true;
            }
            Message::Close(_) => break,
            _ => {}
        }
    }
    drop(heard_tx);
    from_haru.abort();
    let _ = listener.await;
    let _ = tx.lock().await.close().await;
}

/// Linear resampling (speech only; good enough for a spoken note).
fn resample(s: &[f32], from: u32, to: u32) -> Vec<f32> {
    if s.is_empty() || from == to {
        return s.to_vec();
    }
    let n = (s.len() as u64 * to as u64 / from as u64) as usize;
    (0..n)
        .map(|i| {
            let x = i as f64 * from as f64 / to as f64;
            let k = x.floor() as usize;
            let f = (x - k as f64) as f32;
            let a = s[k.min(s.len() - 1)];
            let b = s[(k + 1).min(s.len() - 1)];
            a + (b - a) * f
        })
        .collect()
}

/// POST /native/speak: text → speech with Kokoro on this Mac (app window only).
pub async fn speak(State(st): State<AppState>, headers: HeaderMap, body: axum::body::Bytes) -> Response {
    if session_user(&st, &headers).await.is_none() {
        return (StatusCode::UNAUTHORIZED, "Sign in first.").into_response();
    }
    if !crate::native::is_native(&st, &headers) || headers.get("x-jugg-voice").and_then(|v| v.to_str().ok()) != Some("1") {
        return (StatusCode::FORBIDDEN, "Speech works only in the Juggernaught app.").into_response();
    }
    let v: Value = serde_json::from_slice(&body).unwrap_or_default();
    let text = v["text"].as_str().unwrap_or_default();
    match crate::local_voice::speak(Some(dir(&st.cfg)), text, Some("af_heart")).await {
        Ok(wav) => ([(axum::http::header::CONTENT_TYPE, "audio/wav"), (axum::http::header::CACHE_CONTROL, "no-store")], wav).into_response(),
        Err(e) => (StatusCode::SERVICE_UNAVAILABLE, e).into_response(),
    }
}

/// Cut the mic stream into utterances and transcribe each one.
async fn listen(
    st: AppState,
    mut audio: tokio::sync::mpsc::Receiver<Vec<f32>>,
    out: std::sync::Arc<tokio::sync::Mutex<futures::stream::SplitSink<WebSocket, Message>>>,
    haru_words: std::sync::Arc<std::sync::Mutex<std::collections::VecDeque<(std::time::Instant, String)>>>,
) {
    let mut vad = Utterances::default();
    while let Some(pcm) = audio.recv().await {
        for utterance in vad.push(&pcm) {
            let wav = wav16(&utterance);
            let (st, out, words) = (st.clone(), out.clone(), haru_words.clone());
            tokio::spawn(async move {
                let Ok(text) = st.speech.transcribe_wav(&wav).await else { return };
                let text = text.trim().to_string();
                if text.is_empty() {
                    return;
                }
                let recent: String = words.lock().map(|w| w.iter().map(|(_, t)| t.as_str()).collect::<Vec<_>>().join(" ")).unwrap_or_default();
                if is_echo(&text, &recent) {
                    return;
                }
                let _ = send_json(&out, json!({ "type": "heard", "text": text })).await;
            });
        }
    }
}

/// Energy-based utterance detection on 48 kHz input, producing 16 kHz utterances.
#[derive(Default)]
struct Utterances {
    /// 16 kHz samples of the utterance being heard.
    current: Vec<f32>,
    speaking: bool,
    speech_ms: u32,
    silence_ms: u32,
    /// A slowly adapting noise floor.
    floor: f32,
    /// Leftover 48 kHz samples (not yet a whole 20 ms block).
    rest: Vec<f32>,
}

impl Utterances {
    const BLOCK: usize = 960; // 20 ms at 48 kHz
    const END_SILENCE_MS: u32 = 700;
    const MIN_SPEECH_MS: u32 = 400;
    const MAX_MS: u32 = 30_000;

    fn push(&mut self, pcm: &[f32]) -> Vec<Vec<f32>> {
        let mut done = Vec::new();
        self.rest.extend_from_slice(pcm);
        let blocks = self.rest.len() / Self::BLOCK;
        for i in 0..blocks {
            let b = &self.rest[i * Self::BLOCK..(i + 1) * Self::BLOCK];
            let rms = (b.iter().map(|x| x * x).sum::<f32>() / b.len() as f32).sqrt();
            if self.floor == 0.0 {
                self.floor = rms.max(0.002);
            }
            let voiced = rms > (self.floor * 3.0).max(0.01);
            if !voiced {
                self.floor = self.floor * 0.995 + rms * 0.005;
            }
            // 48 kHz → 16 kHz: average each group of three.
            let down: Vec<f32> = b.chunks_exact(3).map(|c| (c[0] + c[1] + c[2]) / 3.0).collect();
            if voiced {
                self.speaking = true;
                self.speech_ms += 20;
                self.silence_ms = 0;
            } else if self.speaking {
                self.silence_ms += 20;
            }
            if self.speaking {
                self.current.extend_from_slice(&down);
                let total = self.current.len() as u32 / 16;
                if self.silence_ms >= Self::END_SILENCE_MS || total >= Self::MAX_MS {
                    if self.speech_ms >= Self::MIN_SPEECH_MS {
                        done.push(std::mem::take(&mut self.current));
                    }
                    self.current.clear();
                    self.speaking = false;
                    self.speech_ms = 0;
                    self.silence_ms = 0;
                }
            }
        }
        self.rest.drain(..blocks * Self::BLOCK);
        done
    }
}

/// 16 kHz mono 16-bit WAV, in exactly the shape `speech::check_wav` accepts.
fn wav16(samples: &[f32]) -> Vec<u8> {
    let max = 16_000 * crate::speech::MAX_SECONDS as usize;
    let samples = &samples[..samples.len().min(max)];
    // Pad very short utterances up to the engine's minimum (a quarter second).
    let pad = (16_000usize / 4).saturating_sub(samples.len());
    let data = (samples.len() + pad) * 2;
    let mut w = Vec::with_capacity(44 + data);
    w.extend_from_slice(b"RIFF");
    w.extend_from_slice(&((36 + data) as u32).to_le_bytes());
    w.extend_from_slice(b"WAVEfmt ");
    w.extend_from_slice(&16u32.to_le_bytes());
    w.extend_from_slice(&1u16.to_le_bytes());
    w.extend_from_slice(&1u16.to_le_bytes());
    w.extend_from_slice(&16_000u32.to_le_bytes());
    w.extend_from_slice(&32_000u32.to_le_bytes());
    w.extend_from_slice(&2u16.to_le_bytes());
    w.extend_from_slice(&16u16.to_le_bytes());
    w.extend_from_slice(b"data");
    w.extend_from_slice(&(data as u32).to_le_bytes());
    for s in samples.iter().copied().chain(std::iter::repeat_n(0.0, pad)) {
        w.extend_from_slice(&((s.clamp(-1.0, 1.0) * 32767.0) as i16).to_le_bytes());
    }
    w
}

fn words(s: &str) -> Vec<String> {
    s.split(|c: char| !c.is_alphanumeric() && c != '\'').filter(|w| !w.is_empty()).map(|w| w.to_lowercase()).collect()
}

/// Haru's own voice, picked up by the mic: most of the heard words were just said by Haru.
pub fn is_echo(heard: &str, haru_recent: &str) -> bool {
    let h = words(heard);
    if h.len() < 3 {
        return false;
    }
    let said: std::collections::HashSet<String> = words(haru_recent).into_iter().collect();
    let hits = h.iter().filter(|w| said.contains(*w)).count();
    hits * 10 >= h.len() * 7
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn utterances_are_cut_on_silence() {
        let mut u = Utterances::default();
        let silence = vec![0.0005f32; 48_000];
        let tone: Vec<f32> = (0..48_000).map(|i| (i as f32 * 0.05).sin() * 0.3).collect();
        assert!(u.push(&silence).is_empty());
        assert!(u.push(&tone).is_empty(), "still speaking");
        let done = u.push(&silence);
        assert_eq!(done.len(), 1, "one utterance after the pause");
        assert!(done[0].len() >= 16_000, "about a second at 16 kHz");
        // A click is not an utterance.
        let click = vec![0.3f32; 960 * 5];
        assert!(u.push(&click).is_empty());
        assert!(u.push(&silence).is_empty());
    }

    #[test]
    fn utterance_wav_is_what_whisper_accepts() {
        assert!(crate::speech::check_wav(&wav16(&vec![0.1; 16_000])).is_ok());
        assert!(crate::speech::check_wav(&wav16(&vec![0.1; 100])).is_ok(), "short ones are padded to the minimum");
    }

    /// Only a signed-in app window gets past the gate; a browser session, or no
    /// session, never reaches the model.
    #[tokio::test]
    async fn only_the_app_window_reaches_haru() {
        use axum::body::Body;
        use tower::ServiceExt;
        let dir = tempfile::tempdir().unwrap();
        let mut cfg = jugg_core::Config::dev();
        cfg.data_dir = dir.path().join("data");
        cfg.keys_dir = dir.path().join("keys");
        cfg.tools_dir = dir.path().join("tools");
        cfg.steward_socket = dir.path().join("steward.sock");
        let opts = leptos::config::LeptosOptions::builder().output_name("juggernaught").build();
        let st = AppState::init(cfg, opts).await.unwrap();
        let (owner, _) = crate::server::complete_setup(&st, crate::api::WizardInput { business: "Dilly".into(), owner_email: "a@dilly.ca".into(), ..Default::default() }).await.unwrap();
        let cookie = crate::server::new_session(&st, &owner, "magic_link", &HeaderMap::new()).await.unwrap();
        let app = crate::routes::router(st).layer(axum::extract::connect_info::MockConnectInfo(std::net::SocketAddr::from(([127, 0, 0, 1], 9))));
        let get = |c: Option<&str>| {
            let mut r = axum::http::Request::get("/native/haru").header("host", "localhost:3700");
            if let Some(c) = c {
                r = r.header("cookie", c.split(';').next().unwrap());
            }
            r.body(Body::empty()).unwrap()
        };
        assert_eq!(app.clone().oneshot(get(None)).await.unwrap().status(), StatusCode::UNAUTHORIZED);
        assert_eq!(app.clone().oneshot(get(Some(&cookie))).await.unwrap().status(), StatusCode::FORBIDDEN, "a browser session isn't the app window");
    }

    #[test]
    fn haru_echo_is_dropped_but_the_owner_is_heard() {
        let haru = "Sure, a flyer for Saturday's market sounds great. Who is it for?";
        assert!(is_echo("a flyer for Saturday's market sounds great", haru));
        assert!(!is_echo("make it bright green with the crock on it", haru));
        assert!(!is_echo("go ahead", haru), "short commands always count");
    }
}
