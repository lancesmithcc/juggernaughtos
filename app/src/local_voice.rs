//! Kokoro text-to-speech on this machine (never a hosted service): voiceovers for
//! videos and ads, natural readback in the app window, and the short updates Haru
//! hears when work is handed to the AI.
//!
//! A Python with the `kokoro` package is found once (`JUGG_KOKORO_PYTHON`, Haru's
//! environment, pyenv, Homebrew), then one worker process stays up and takes one
//! sentence batch at a time over stdin, so only the first request pays for loading
//! the model.

use std::path::PathBuf;
use std::time::Duration;
use tokio::io::{AsyncBufReadExt, AsyncWriteExt};

/// The worker: JSON lines in ({text, voice, speed, out}), JSON lines out.
const WORKER: &str = r#"
import json, sys
import numpy as np
import soundfile as sf
from kokoro import KPipeline
pipes = {}
print(json.dumps({"ready": True}), flush=True)
for line in sys.stdin:
    try:
        r = json.loads(line)
        voice = r.get("voice") or "af_heart"
        lang = voice[0] if voice[:1] in "abefhijpz" else "a"
        if lang not in pipes:
            pipes[lang] = KPipeline(lang_code=lang)
        chunks = [a for _, _, a in pipes[lang](r["text"], voice=voice, speed=float(r.get("speed", 1.0)))]
        if not chunks:
            raise ValueError("no audio")
        audio = np.concatenate([np.asarray(c) for c in chunks])
        sf.write(r["out"], audio, 24000, subtype="PCM_16")
        print(json.dumps({"ok": True, "seconds": len(audio) / 24000}), flush=True)
    except Exception as e:
        print(json.dumps({"ok": False, "error": str(e)[:300]}), flush=True)
"#;

/// Longest text spoken in one request.
pub const MAX_CHARS: usize = 5000;

struct Worker {
    child: tokio::process::Child,
    stdin: tokio::process::ChildStdin,
    lines: tokio::io::Lines<tokio::io::BufReader<tokio::process::ChildStdout>>,
}

static PYTHON: tokio::sync::OnceCell<Option<PathBuf>> = tokio::sync::OnceCell::const_new();
static WORKER_SLOT: tokio::sync::Mutex<Option<Worker>> = tokio::sync::Mutex::const_new(None);

fn candidates(haru_dir: Option<PathBuf>) -> Vec<PathBuf> {
    let mut c = Vec::new();
    if let Some(p) = std::env::var_os("JUGG_KOKORO_PYTHON") {
        c.push(PathBuf::from(p));
    }
    if let Some(d) = haru_dir {
        c.push(d.join("venv/bin/python"));
    }
    if let Some(home) = std::env::var_os("HOME").map(PathBuf::from) {
        if let Ok(rd) = std::fs::read_dir(home.join(".pyenv/versions")) {
            let mut v: Vec<PathBuf> = rd.filter_map(|e| e.ok()).map(|e| e.path().join("bin/python3")).collect();
            v.sort();
            v.reverse();
            c.extend(v);
        }
    }
    c.extend(["/opt/homebrew/bin/python3", "/usr/local/bin/python3"].map(PathBuf::from));
    c.into_iter().filter(|p| p.is_file()).collect()
}

/// A Python that can `import kokoro`, found once.
async fn python(haru_dir: Option<PathBuf>) -> Option<PathBuf> {
    PYTHON
        .get_or_init(|| async move {
            for p in candidates(haru_dir) {
                let ok = tokio::time::timeout(
                    Duration::from_secs(60),
                    tokio::process::Command::new(&p).args(["-c", "import kokoro, soundfile"]).stdout(std::process::Stdio::null()).stderr(std::process::Stdio::null()).kill_on_drop(true).status(),
                )
                .await;
                if matches!(ok, Ok(Ok(s)) if s.success()) {
                    tracing::info!(python = %p.display(), "local voice (Kokoro) ready");
                    return Some(p);
                }
            }
            tracing::info!("local voice unavailable: no Python with the kokoro package");
            None
        })
        .await
        .clone()
}

/// Why local voice can't be used, if it can't (checks once).
pub async fn available(haru_dir: Option<PathBuf>) -> Result<(), String> {
    python(haru_dir).await.map(|_| ()).ok_or_else(|| "Kokoro isn't installed on this Mac (pip install kokoro soundfile into Python 3.10+).".into())
}

/// Speak `text` with a Kokoro voice (`af_heart` if none). Returns 24 kHz mono 16-bit WAV.
pub async fn speak(haru_dir: Option<PathBuf>, text: &str, voice: Option<&str>) -> Result<Vec<u8>, String> {
    let text: String = text.trim().chars().filter(|c| !c.is_control() || *c == '\n').take(MAX_CHARS).collect();
    if text.is_empty() {
        return Err("nothing to say".into());
    }
    let voice = voice.filter(|v| v.len() <= 20 && v.chars().all(|c| c.is_ascii_alphanumeric() || c == '_')).unwrap_or("af_heart").to_string();
    let py = python(haru_dir).await.ok_or("Kokoro isn't installed on this Mac.")?;
    let mut slot = WORKER_SLOT.lock().await;
    if slot.as_mut().is_none_or(|w| w.child.try_wait().ok().flatten().is_some()) {
        *slot = Some(start(&py).await?);
    }
    let w = slot.as_mut().ok_or("voice worker unavailable")?;
    let out = std::env::temp_dir().join(format!("jugg-voice-{}.wav", jugg_core::new_id()));
    let line = serde_json::json!({ "text": text, "voice": voice, "out": out }).to_string() + "\n";
    let reply = async {
        w.stdin.write_all(line.as_bytes()).await.map_err(|e| e.to_string())?;
        w.stdin.flush().await.map_err(|e| e.to_string())?;
        // Kokoro prints warnings to stdout too: the answer is the next JSON line.
        loop {
            let line = w.lines.next_line().await.map_err(|e| e.to_string())?.ok_or_else(|| "the voice worker stopped".to_string())?;
            if serde_json::from_str::<serde_json::Value>(&line).is_ok_and(|v| v.get("ok").is_some()) {
                return Ok::<String, String>(line);
            }
        }
    };
    let reply = match tokio::time::timeout(Duration::from_secs(180), reply).await {
        Ok(r) => r,
        Err(_) => Err("speaking took too long".into()),
    };
    let reply = match reply {
        Ok(r) => r,
        Err(e) => {
            *slot = None; // start fresh next time
            return Err(e);
        }
    };
    let v: serde_json::Value = serde_json::from_str(&reply).map_err(|_| "the voice worker sent something unexpected".to_string())?;
    if v["ok"] != true {
        let _ = std::fs::remove_file(&out);
        return Err(format!("Kokoro couldn't speak that: {}", v["error"].as_str().unwrap_or("unknown error")));
    }
    let wav = std::fs::read(&out).map_err(|e| e.to_string());
    let _ = std::fs::remove_file(&out);
    wav
}

async fn start(py: &PathBuf) -> Result<Worker, String> {
    let mut child = tokio::process::Command::new(py)
        .args(["-u", "-c", WORKER])
        .stdin(std::process::Stdio::piped())
        .stdout(std::process::Stdio::piped())
        .stderr(std::process::Stdio::null())
        .kill_on_drop(true)
        .spawn()
        .map_err(|e| format!("couldn't start Kokoro: {e}"))?;
    let stdin = child.stdin.take().ok_or("no stdin")?;
    let mut lines = tokio::io::BufReader::new(child.stdout.take().ok_or("no stdout")?).lines();
    let ready = tokio::time::timeout(Duration::from_secs(120), async {
        while let Ok(Some(l)) = lines.next_line().await {
            if l.contains("\"ready\"") {
                return true;
            }
        }
        false
    })
    .await;
    if !matches!(ready, Ok(true)) {
        return Err("Kokoro didn't start".into());
    }
    Ok(Worker { child, stdin, lines })
}

/// Mono 16-bit WAV → float samples and their rate.
pub fn wav_samples(wav: &[u8]) -> Option<(Vec<f32>, u32)> {
    if wav.len() < 44 || &wav[0..4] != b"RIFF" || &wav[8..12] != b"WAVE" {
        return None;
    }
    // Walk the chunks for fmt and data (writers may add others).
    let (mut pos, mut rate, mut bits, mut channels) = (12usize, 0u32, 0u16, 0u16);
    while pos + 8 <= wav.len() {
        let id = &wav[pos..pos + 4];
        let len = u32::from_le_bytes([wav[pos + 4], wav[pos + 5], wav[pos + 6], wav[pos + 7]]) as usize;
        let body = pos + 8;
        if id == b"fmt " && body + 16 <= wav.len() {
            channels = u16::from_le_bytes([wav[body + 2], wav[body + 3]]);
            rate = u32::from_le_bytes([wav[body + 4], wav[body + 5], wav[body + 6], wav[body + 7]]);
            bits = u16::from_le_bytes([wav[body + 14], wav[body + 15]]);
        } else if id == b"data" {
            if bits != 16 || channels != 1 || rate == 0 {
                return None;
            }
            let end = (body + len).min(wav.len());
            let s = wav[body..end].chunks_exact(2).map(|c| i16::from_le_bytes([c[0], c[1]]) as f32 / 32768.0).collect();
            return Some((s, rate));
        }
        pos = body + len + (len & 1);
    }
    None
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Runs the real Kokoro on this machine (needs a Python with kokoro).
    #[tokio::test]
    #[ignore]
    async fn real_kokoro() {
        let t = std::time::Instant::now();
        let wav = speak(None, "Juggernaught finished that one, it's on screen now.", None).await.unwrap();
        let first = t.elapsed();
        let (s, rate) = wav_samples(&wav).unwrap();
        assert_eq!(rate, 24_000);
        assert!(s.len() > 24_000, "about two seconds of speech");
        let t = std::time::Instant::now();
        speak(None, "And a second sentence is quick.", None).await.unwrap();
        eprintln!("first {first:?} (loads the model), second {:?}", t.elapsed());
    }

    #[test]
    fn reads_mono_16bit_wav() {
        let mut w = Vec::new();
        w.extend_from_slice(b"RIFF");
        w.extend_from_slice(&(36u32 + 4).to_le_bytes());
        w.extend_from_slice(b"WAVEfmt ");
        w.extend_from_slice(&16u32.to_le_bytes());
        w.extend_from_slice(&1u16.to_le_bytes());
        w.extend_from_slice(&1u16.to_le_bytes());
        w.extend_from_slice(&24_000u32.to_le_bytes());
        w.extend_from_slice(&48_000u32.to_le_bytes());
        w.extend_from_slice(&2u16.to_le_bytes());
        w.extend_from_slice(&16u16.to_le_bytes());
        w.extend_from_slice(b"data");
        w.extend_from_slice(&4u32.to_le_bytes());
        w.extend_from_slice(&16384i16.to_le_bytes());
        w.extend_from_slice(&(-16384i16).to_le_bytes());
        let (s, rate) = wav_samples(&w).unwrap();
        assert_eq!(rate, 24_000);
        assert_eq!(s, vec![0.5, -0.5]);
        assert!(wav_samples(b"nope").is_none());
    }
}
