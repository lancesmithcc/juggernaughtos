//! Voice input for the desktop app (Haru, first slice): speech → text, on this Mac.
//!
//! The desktop window records the owner's speech as 16 kHz mono WAV and posts it
//! to `POST /native/voice/transcribe`. Only the native window (see `crate::native`),
//! signed in, may call it; browsers on the same machine get 403. The audio never
//! leaves the machine: a local whisper.cpp (`whisper-cli`) turns it into text,
//! which goes into the chat box for the owner to edit and Send. Nothing here
//! starts a turn, and neither audio nor transcript is stored or logged.
#![cfg(feature = "ssr")]

use crate::server::{session_user, AppState};
use axum::extract::{Request, State};
use axum::http::{HeaderMap, StatusCode};
use axum::response::{IntoResponse, Json, Response};
use serde_json::json;
use std::future::Future;
use std::path::{Path, PathBuf};
use std::pin::Pin;
use std::sync::Arc;
use std::time::Duration;

/// Longest recording accepted (the window stops itself here too).
pub const MAX_SECONDS: u32 = 120;
/// 16 kHz × 16-bit mono for [`MAX_SECONDS`], plus the header.
pub const MAX_BYTES: usize = (MAX_SECONDS as usize) * 16_000 * 2 + 4096;
const TIMEOUT: Duration = Duration::from_secs(90);

/// A speech-to-text engine that runs on this machine.
pub trait Transcribe: Send + Sync {
    fn transcribe<'a>(&'a self, wav: &'a [u8]) -> Pin<Box<dyn Future<Output = Result<String, String>> + Send + 'a>>;
}

/// What the desktop window can do with voice right now.
#[derive(Clone)]
pub struct Speech {
    engine: Result<Arc<dyn Transcribe>, String>,
    /// One transcription at a time: a second request waits its turn.
    gate: Arc<tokio::sync::Semaphore>,
}

impl Speech {
    pub fn new(engine: Arc<dyn Transcribe>) -> Self {
        Self { engine: Ok(engine), gate: Arc::new(tokio::sync::Semaphore::new(1)) }
    }

    pub fn unavailable(reason: impl Into<String>) -> Self {
        Self { engine: Err(reason.into()), gate: Arc::new(tokio::sync::Semaphore::new(1)) }
    }

    /// Find a local whisper.cpp and model (see [`WhisperCli::discover`]).
    pub fn discover(data_dir: &Path) -> Self {
        match WhisperCli::discover(data_dir) {
            Ok(w) => {
                tracing::info!(bin = %w.bin.display(), model = %w.model.display(), "voice input ready");
                Self::new(Arc::new(w))
            }
            Err(e) => {
                tracing::info!(reason = %e, "voice input unavailable");
                Self::unavailable(e)
            }
        }
    }

    /// Transcribe one utterance (16 kHz mono WAV), waiting for the engine if it's busy.
    pub async fn transcribe_wav(&self, wav: &[u8]) -> Result<String, String> {
        let engine = self.engine.as_ref().map_err(Clone::clone)?.clone();
        check_wav(wav).map_err(str::to_string)?;
        let _turn = self.gate.clone().acquire_owned().await.map_err(|e| e.to_string())?;
        engine.transcribe(wav).await
    }

    /// `None` when voice can be used, otherwise why not (shown to the owner).
    pub fn unavailable_reason(&self) -> Option<String> {
        self.engine.as_ref().err().cloned()
    }
}

/// whisper.cpp's command-line tool and a ggml model file.
pub struct WhisperCli {
    pub bin: PathBuf,
    pub model: PathBuf,
}

impl WhisperCli {
    /// `JUGG_WHISPER_CLI` / `JUGG_WHISPER_MODEL` when set. Otherwise `whisper-cli`
    /// from Homebrew or `PATH`, and the first model found in
    /// `<data>/models/whisper/`, then the whisper caches in the home folder
    /// (smaller English models first: they're quickest for short requests).
    pub fn discover(data_dir: &Path) -> Result<Self, String> {
        let bin = match std::env::var_os("JUGG_WHISPER_CLI") {
            Some(p) => Some(PathBuf::from(p)),
            None => find_bin(),
        }
        .filter(|p| p.is_file())
        .ok_or("Voice needs whisper.cpp on this Mac. Install it with `brew install whisper-cpp`, then reopen the app.")?;
        let model = match std::env::var_os("JUGG_WHISPER_MODEL") {
            Some(p) => Some(PathBuf::from(p)).filter(|p| p.is_file()),
            None => find_model(data_dir),
        }
        .ok_or_else(|| format!("Voice needs a whisper model. Put a ggml model (for example ggml-small.en.bin) in {}, then reopen the app.", data_dir.join("models/whisper").display()))?;
        Ok(Self { bin, model })
    }

    fn language(&self) -> &'static str {
        let name = self.model.file_name().and_then(|n| n.to_str()).unwrap_or("");
        if name.contains(".en") { "en" } else { "auto" }
    }
}

fn find_bin() -> Option<PathBuf> {
    // An app opened from the Finder has a short PATH, so look in the usual places first.
    let mut dirs = vec![PathBuf::from("/opt/homebrew/bin"), PathBuf::from("/usr/local/bin")];
    if let Some(path) = std::env::var_os("PATH") {
        dirs.extend(std::env::split_paths(&path));
    }
    dirs.into_iter().map(|d| d.join("whisper-cli")).find(|p| p.is_file())
}

const MODEL_PREFERENCE: [&str; 8] =
    ["ggml-small.en.bin", "ggml-base.en.bin", "ggml-small.bin", "ggml-base.bin", "ggml-medium.en.bin", "ggml-medium.bin", "ggml-large-v3-turbo.bin", "ggml-large-v3.bin"];

fn find_model(data_dir: &Path) -> Option<PathBuf> {
    let mut dirs = vec![data_dir.join("models/whisper")];
    if let Some(home) = std::env::var_os("HOME").map(PathBuf::from) {
        dirs.push(home.join(".cache/whisper"));
        dirs.push(home.join(".cache/hyperframes/whisper/models"));
    }
    for dir in &dirs {
        if let Some(p) = MODEL_PREFERENCE.iter().map(|n| dir.join(n)).find(|p| p.is_file()) {
            return Some(p);
        }
    }
    // Any other ggml model in our own folder.
    let mut other: Vec<PathBuf> = std::fs::read_dir(&dirs[0])
        .ok()?
        .filter_map(|e| e.ok().map(|e| e.path()))
        .filter(|p| p.file_name().and_then(|n| n.to_str()).is_some_and(|n| n.starts_with("ggml-") && n.ends_with(".bin")))
        .collect();
    other.sort();
    other.into_iter().next()
}

impl Transcribe for WhisperCli {
    fn transcribe<'a>(&'a self, wav: &'a [u8]) -> Pin<Box<dyn Future<Output = Result<String, String>> + Send + 'a>> {
        Box::pin(async move {
            let file = TempWav::write(wav).map_err(|e| format!("Couldn't prepare the recording: {e}"))?;
            let threads = std::thread::available_parallelism().map(|n| n.get().min(8)).unwrap_or(4).to_string();
            let child = tokio::process::Command::new(&self.bin)
                .arg("-m")
                .arg(&self.model)
                .arg("-f")
                .arg(&file.0)
                .args(["-l", self.language(), "-t", &threads, "-nt", "-np"])
                .stdin(std::process::Stdio::null())
                .stdout(std::process::Stdio::piped())
                .stderr(std::process::Stdio::piped())
                .kill_on_drop(true)
                .output();
            let out = tokio::time::timeout(TIMEOUT, child)
                .await
                .map_err(|_| "Transcribing took too long. Try a shorter recording.".to_string())?
                .map_err(|e| format!("Couldn't run whisper.cpp: {e}"))?;
            if !out.status.success() {
                let err = String::from_utf8_lossy(&out.stderr);
                tracing::warn!(status = ?out.status, stderr = %err.lines().rev().take(3).collect::<Vec<_>>().join(" | "), "whisper-cli failed");
                return Err("Couldn't transcribe that recording.".into());
            }
            Ok(clean(&String::from_utf8_lossy(&out.stdout)))
        })
    }
}

/// The recording on disk for whisper-cli (owner-only, removed when dropped).
struct TempWav(PathBuf);

impl TempWav {
    fn write(wav: &[u8]) -> std::io::Result<Self> {
        use std::io::Write;
        let name: String = jugg_crypto::random_bytes::<12>().iter().map(|b| format!("{b:02x}")).collect();
        let path = std::env::temp_dir().join(format!("jugg-voice-{name}.wav"));
        let mut opts = std::fs::OpenOptions::new();
        opts.write(true).create_new(true);
        #[cfg(unix)]
        std::os::unix::fs::OpenOptionsExt::mode(&mut opts, 0o600);
        let guard = Self(path);
        opts.open(&guard.0)?.write_all(wav)?;
        Ok(guard)
    }
}

impl Drop for TempWav {
    fn drop(&mut self) {
        let _ = std::fs::remove_file(&self.0);
    }
}

/// whisper's text without its markers for silence and noise (`[BLANK_AUDIO]`,
/// `(music)`, `[ Silence ]`), on one line.
pub fn clean(raw: &str) -> String {
    let mut out = String::with_capacity(raw.len());
    let mut depth = 0u32;
    for c in raw.chars() {
        match c {
            '[' | '(' => depth += 1,
            ']' | ')' if depth > 0 => depth -= 1,
            _ if depth == 0 => out.push(if c.is_whitespace() { ' ' } else { c }),
            _ => {}
        }
    }
    out.split_whitespace().collect::<Vec<_>>().join(" ")
}

/// Accept only exactly what the window records (js/voice.js): the plain 44-byte
/// RIFF/WAVE header, PCM, mono, 16 kHz, 16-bit, sizes that add up, some audio
/// and no more than [`MAX_SECONDS`].
pub fn check_wav(b: &[u8]) -> Result<(), &'static str> {
    const BAD: &str = "That recording isn't in the expected format.";
    if b.len() < 44 {
        return Err(BAD);
    }
    let u32_at = |o: usize| u32::from_le_bytes([b[o], b[o + 1], b[o + 2], b[o + 3]]) as usize;
    let u16_at = |o: usize| u16::from_le_bytes([b[o], b[o + 1]]);
    let data = b.len() - 44;
    let header_ok = &b[0..4] == b"RIFF"
        && u32_at(4) == b.len() - 8
        && &b[8..16] == b"WAVEfmt "
        && u32_at(16) == 16
        && u16_at(20) == 1
        && u16_at(22) == 1
        && u32_at(24) == 16_000
        && u32_at(28) == 32_000
        && u16_at(32) == 2
        && u16_at(34) == 16
        && &b[36..40] == b"data"
        && u32_at(40) == data
        && data.is_multiple_of(2);
    if !header_ok {
        return Err(BAD);
    }
    if data < 16_000 / 4 * 2 {
        return Err("That recording was too short. Hold the mic a little longer.");
    }
    if data > MAX_SECONDS as usize * 32_000 {
        return Err("That recording is too long.");
    }
    Ok(())
}

fn problem(status: StatusCode, message: impl Into<String>) -> Response {
    (status, Json(json!({ "error": message.into() }))).into_response()
}

/// `POST /native/voice/transcribe` (body: audio/wav) → `{"text": "…"}`. Every
/// check runs before the body is read, so nobody else can make us buffer audio.
pub async fn transcribe(State(st): State<AppState>, headers: HeaderMap, req: Request) -> Response {
    if session_user(&st, &headers).await.is_none() {
        return problem(StatusCode::UNAUTHORIZED, "Sign in to use voice.");
    }
    if !crate::native::is_native(&st, &headers) {
        return problem(StatusCode::FORBIDDEN, "Voice works only in the Juggernaught app.");
    }
    // A cross-site form can't send this header, and the admin allows no CORS.
    if headers.get("x-jugg-voice").and_then(|v| v.to_str().ok()) != Some("1") {
        return problem(StatusCode::FORBIDDEN, "Use the mic button in the chat.");
    }
    let engine = match &st.speech.engine {
        Ok(e) => e.clone(),
        Err(reason) => return problem(StatusCode::SERVICE_UNAVAILABLE, reason.clone()),
    };
    // One recording at a time: a second waits for nobody and holds no audio.
    let Ok(_turn) = st.speech.gate.clone().try_acquire_owned() else {
        return problem(StatusCode::TOO_MANY_REQUESTS, "Still transcribing the last recording. Try again in a moment.");
    };
    let body = match axum::body::to_bytes(req.into_body(), MAX_BYTES).await {
        Ok(b) => b,
        Err(_) => return problem(StatusCode::PAYLOAD_TOO_LARGE, "That recording is too long."),
    };
    if let Err(e) = check_wav(&body) {
        return problem(StatusCode::UNPROCESSABLE_ENTITY, e);
    }
    match engine.transcribe(&body).await {
        Ok(text) => Json(json!({ "text": text })).into_response(),
        Err(e) => problem(StatusCode::BAD_GATEWAY, e),
    }
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;

    /// 16 kHz mono 16-bit PCM of `samples` zeros.
    pub fn wav(samples: usize) -> Vec<u8> {
        let data = (samples * 2) as u32;
        let mut v = Vec::with_capacity(44 + data as usize);
        v.extend_from_slice(b"RIFF");
        v.extend_from_slice(&(36 + data).to_le_bytes());
        v.extend_from_slice(b"WAVEfmt ");
        v.extend_from_slice(&16u32.to_le_bytes());
        v.extend_from_slice(&1u16.to_le_bytes());
        v.extend_from_slice(&1u16.to_le_bytes());
        v.extend_from_slice(&16_000u32.to_le_bytes());
        v.extend_from_slice(&32_000u32.to_le_bytes());
        v.extend_from_slice(&2u16.to_le_bytes());
        v.extend_from_slice(&16u16.to_le_bytes());
        v.extend_from_slice(b"data");
        v.extend_from_slice(&data.to_le_bytes());
        v.resize(44 + data as usize, 0);
        v
    }

    #[test]
    fn wav_checks() {
        assert!(check_wav(&wav(16_000)).is_ok());
        assert!(check_wav(&wav(100)).is_err(), "too short");
        assert!(check_wav(&wav(16_000 * (MAX_SECONDS as usize + 1))).is_err(), "too long");
        let mut stereo = wav(16_000);
        stereo[22] = 2;
        assert!(check_wav(&stereo).is_err());
        let mut rate = wav(16_000);
        rate[24..28].copy_from_slice(&44_100u32.to_le_bytes());
        assert!(check_wav(&rate).is_err());
        let mut truncated = wav(16_000);
        truncated.truncate(30_000);
        assert!(check_wav(&truncated).is_err(), "sizes must add up");
        let mut odd = wav(16_000);
        odd.push(0);
        assert!(check_wav(&odd).is_err());
        assert!(check_wav(b"RIFF....WAVEjunk").is_err());
        assert!(check_wav(&[0u8; 10]).is_err());
    }

    struct Fake;
    impl Transcribe for Fake {
        fn transcribe<'a>(&'a self, wav: &'a [u8]) -> Pin<Box<dyn Future<Output = Result<String, String>> + Send + 'a>> {
            Box::pin(async move { Ok(format!("heard {} bytes", wav.len())) })
        }
    }

    /// The whole router: only a signed-in native window, with the header and a
    /// valid recording, reaches the engine.
    #[tokio::test]
    async fn transcribe_only_for_signed_in_native_window() {
        use axum::body::Body;
        use axum::extract::connect_info::MockConnectInfo;
        use axum::http::{header, Request};
        use tower::ServiceExt;

        let dir = tempfile::tempdir().unwrap();
        let mut cfg = jugg_core::Config::desktop("127.0.0.1:9".into());
        cfg.data_dir = dir.path().join("data");
        cfg.keys_dir = dir.path().join("keys");
        cfg.tools_dir = dir.path().join("tools");
        cfg.steward_socket = dir.path().join("steward.sock");
        let opts = leptos::config::LeptosOptions::builder().output_name("juggernaught").build();
        let mut st = AppState::init(cfg, opts).await.expect("state");
        let (gate, token) = crate::native::NativeHost::new();
        st.native = Some(gate.clone());
        st.speech = Speech::new(Arc::new(Fake));
        let owner = jugg_auth::create_user(&st.pool, &st.ring, "owner@example.com", jugg_core::Role::Owner).await.unwrap();
        let session = crate::server::new_session(&st, &owner, "totp", &HeaderMap::new()).await.unwrap();
        let session = session.split(';').next().unwrap().to_string();
        let app = crate::routes::router(st.clone()).layer(MockConnectInfo(std::net::SocketAddr::from(([127, 0, 0, 1], 9))));

        let claim = app.clone().oneshot(Request::get(format!("/native/claim?t={token}")).header(header::HOST, "localhost:9").body(Body::empty()).unwrap()).await.unwrap();
        let native = claim.headers().get(header::SET_COOKIE).unwrap().to_str().unwrap().split(';').next().unwrap().to_string();

        let post = |cookie: String, voice_header: bool, body: Vec<u8>| {
            let mut r = Request::post("/native/voice/transcribe").header(header::HOST, "localhost:9").header(header::CONTENT_TYPE, "audio/wav");
            if !cookie.is_empty() {
                r = r.header(header::COOKIE, cookie);
            }
            if voice_header {
                r = r.header("x-jugg-voice", "1");
            }
            r.body(Body::from(body)).unwrap()
        };
        let status = |r: Response| r.status();
        let ok = wav(16_000);

        assert_eq!(status(app.clone().oneshot(post(String::new(), true, ok.clone())).await.unwrap()), StatusCode::UNAUTHORIZED);
        assert_eq!(status(app.clone().oneshot(post(native.clone(), true, ok.clone())).await.unwrap()), StatusCode::UNAUTHORIZED, "native cookie is not a sign-in");
        assert_eq!(status(app.clone().oneshot(post(session.clone(), true, ok.clone())).await.unwrap()), StatusCode::FORBIDDEN, "browser session");
        let both = format!("{session}; {native}");
        assert_eq!(status(app.clone().oneshot(post(both.clone(), false, ok.clone())).await.unwrap()), StatusCode::FORBIDDEN, "no voice header");
        assert_eq!(status(app.clone().oneshot(post(both.clone(), true, wav(100))).await.unwrap()), StatusCode::UNPROCESSABLE_ENTITY);
        let too_big = vec![0u8; MAX_BYTES + 1];
        assert_eq!(status(app.clone().oneshot(post(both.clone(), true, too_big)).await.unwrap()), StatusCode::PAYLOAD_TOO_LARGE);

        let res = app.clone().oneshot(post(both.clone(), true, ok.clone())).await.unwrap();
        assert_eq!(res.status(), StatusCode::OK);
        let body = axum::body::to_bytes(res.into_body(), 1 << 16).await.unwrap();
        let v: serde_json::Value = serde_json::from_slice(&body).unwrap();
        assert_eq!(v["text"], format!("heard {} bytes", ok.len()));

        // No engine: the window gets the reason, not a crash.
        let mut st2 = st.clone();
        st2.speech = Speech::unavailable("No model.");
        let app2 = crate::routes::router(st2).layer(MockConnectInfo(std::net::SocketAddr::from(([127, 0, 0, 1], 9))));
        let res = app2.oneshot(post(both, true, ok)).await.unwrap();
        assert_eq!(res.status(), StatusCode::SERVICE_UNAVAILABLE);
    }

    /// The real engine on this Mac: `JUGG_TEST_WAV=… cargo test -p juggernaught --lib real_whisper -- --ignored`.
    #[tokio::test]
    #[ignore]
    async fn real_whisper() {
        let wav = std::fs::read(std::env::var("JUGG_TEST_WAV").expect("JUGG_TEST_WAV")).unwrap();
        check_wav(&wav).expect("window's WAV format");
        let w = WhisperCli::discover(Path::new("/nonexistent")).expect("whisper-cli and a model");
        let text = w.transcribe(&wav).await.unwrap();
        println!("{} → {text}", w.model.display());
        assert!(!text.is_empty());
    }

    #[test]
    fn whisper_markers_are_dropped() {
        assert_eq!(clean(" [BLANK_AUDIO]\n"), "");
        assert_eq!(clean(" Make me a poster (music) for the\n spring sale. [ Silence ]"), "Make me a poster for the spring sale.");
    }
}
