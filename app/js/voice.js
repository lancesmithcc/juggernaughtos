// Voice input for the desktop app (Haru, first slice).
// Records the mic only between a deliberate start and stop, as 16 kHz mono WAV,
// and sends it to this Mac's own server for on-device transcription. The text
// comes back for the chat box; nothing here starts a turn. Replies are read
// aloud with the system's on-device voices.

const MAX_SECONDS = 120;
const RATE = 16000;
let rec = null;      // the recording in progress
let gen = 0;         // bumps on every start/cancel, so late results are ignored
let abort = null;    // the transcription request in flight
let utterance = null; // kept so WebKit doesn't drop it before it ends

export function voiceMaxSeconds() {
  return MAX_SECONDS;
}

// Opens the mic and starts recording. `onTick(level 0..1, seconds)` runs as audio
// arrives. Rejects with the error's name (NotAllowedError, NotFoundError, …).
export async function voiceStart(onTick) {
  voiceCancel();
  const mine = ++gen;
  if (!navigator.mediaDevices || !navigator.mediaDevices.getUserMedia) throw "Unsupported";
  let stream;
  try {
    stream = await navigator.mediaDevices.getUserMedia({
      audio: { channelCount: 1, echoCancellation: true, noiseSuppression: true, autoGainControl: true },
    });
  } catch (e) {
    throw (e && e.name) || "Error";
  }
  // From here on, any failure closes the mic again.
  const r = { stream, ctx: null, src: null, node: null, chunks: [], samples: 0, rate: RATE };
  rec = r;
  try {
    if (mine !== gen) throw "Cancelled";
    const Ctx = window.AudioContext || window.webkitAudioContext;
    r.ctx = new Ctx();
    r.rate = r.ctx.sampleRate;
    const budget = MAX_SECONDS * r.rate;
    r.src = r.ctx.createMediaStreamSource(stream);
    // ScriptProcessor is old but needs no extra module file; it only runs while
    // connected to the output, and writes silence there.
    r.node = r.ctx.createScriptProcessor(4096, 1, 1);
    r.node.onaudioprocess = (e) => {
      if (rec !== r || r.samples >= budget) return;
      const d = e.inputBuffer.getChannelData(0).subarray(0, budget - r.samples);
      r.chunks.push(new Float32Array(d));
      r.samples += d.length;
      let sum = 0;
      for (let i = 0; i < d.length; i++) sum += d[i] * d[i];
      try {
        onTick(Math.min(1, Math.sqrt(sum / Math.max(1, d.length)) * 5), r.samples / r.rate);
      } catch {}
    };
    r.src.connect(r.node);
    r.node.connect(r.ctx.destination);
    if (r.ctx.state === "suspended") {
      await Promise.race([r.ctx.resume(), new Promise((_, no) => setTimeout(() => no("Error"), 3000))]);
    }
    if (mine !== gen || rec !== r) throw "Cancelled";
  } catch (e) {
    if (rec === r) rec = null;
    release(r);
    throw typeof e === "string" ? e : "Error";
  }
}

function release(r) {
  if (!r) return;
  try { if (r.node) { r.node.onaudioprocess = null; r.node.disconnect(); } if (r.src) r.src.disconnect(); } catch {}
  r.stream.getTracks().forEach((t) => t.stop());
  if (r.ctx) r.ctx.close().catch(() => {});
}

// Stops recording, closes the mic and transcribes. Resolves to a JSON string:
// {"ok":true,"text":"…"} or {"ok":false,"error":"…"}.
export async function voiceFinish() {
  const r = rec;
  rec = null;
  release(r);
  if (!r) return JSON.stringify({ ok: false, error: "Nothing was recorded." });
  const mine = gen;
  if (r.samples / r.rate < 0.35) return JSON.stringify({ ok: true, text: "" });
  const wav = encodeWav(downsample(r.chunks, r.samples, r.rate).subarray(0, MAX_SECONDS * RATE));
  r.chunks = [];
  const mineAbort = new AbortController();
  abort = mineAbort;
  try {
    const res = await fetch("/native/voice/transcribe", {
      method: "POST",
      credentials: "same-origin",
      headers: { "Content-Type": "audio/wav", "X-Jugg-Voice": "1" },
      body: wav,
      signal: mineAbort.signal,
    });
    const text = await res.text();
    if (mine !== gen) return JSON.stringify({ ok: false, error: "Cancelled" });
    let body = {};
    try { body = JSON.parse(text); } catch {}
    if (res.ok) return JSON.stringify({ ok: true, text: body.text || "" });
    return JSON.stringify({ ok: false, error: body.error || "Couldn't transcribe that recording." });
  } catch (e) {
    if (mine !== gen) return JSON.stringify({ ok: false, error: "Cancelled" });
    return JSON.stringify({ ok: false, error: "Couldn't reach voice input: " + (e && e.message ? e.message : e) });
  } finally {
    if (abort === mineAbort) abort = null;
  }
}

// Throws away the recording (or the transcription in flight) and closes the mic.
export function voiceCancel() {
  gen++;
  const r = rec;
  rec = null;
  release(r);
  if (abort) abort.abort();
  abort = null;
}

// Box-average to 16 kHz: enough for speech, and it keeps aliasing down.
function downsample(chunks, total, rate) {
  const all = new Float32Array(total);
  let o = 0;
  for (const c of chunks) { all.set(c, o); o += c.length; }
  if (rate === RATE) return all;
  const ratio = rate / RATE;
  const out = new Float32Array(Math.floor(total / ratio));
  for (let i = 0; i < out.length; i++) {
    const a = Math.floor(i * ratio), b = Math.min(total, Math.floor((i + 1) * ratio));
    let sum = 0;
    for (let j = a; j < b; j++) sum += all[j];
    out[i] = b > a ? sum / (b - a) : 0;
  }
  return out;
}

function encodeWav(samples) {
  const buf = new ArrayBuffer(44 + samples.length * 2);
  const v = new DataView(buf);
  const text = (o, s) => { for (let i = 0; i < s.length; i++) v.setUint8(o + i, s.charCodeAt(i)); };
  text(0, "RIFF"); v.setUint32(4, 36 + samples.length * 2, true); text(8, "WAVE");
  text(12, "fmt "); v.setUint32(16, 16, true); v.setUint16(20, 1, true); v.setUint16(22, 1, true);
  v.setUint32(24, RATE, true); v.setUint32(28, RATE * 2, true); v.setUint16(32, 2, true); v.setUint16(34, 16, true);
  text(36, "data"); v.setUint32(40, samples.length * 2, true);
  for (let i = 0; i < samples.length; i++) {
    const s = Math.max(-1, Math.min(1, samples[i]));
    v.setInt16(44 + i * 2, s < 0 ? s * 0x8000 : s * 0x7fff, true);
  }
  return new Blob([buf], { type: "audio/wav" });
}

export function canSpeak() {
  return typeof window.speechSynthesis !== "undefined" && typeof window.SpeechSynthesisUtterance !== "undefined";
}

// Reads `text` aloud; resolves when it finishes or is stopped. Uses this Mac's own
// Kokoro voice (the same natural voice as Haru) through the app's server, and the
// system voice only if that isn't available.
let playing = null; // { ctx, src } of the Kokoro reading in progress
let speakGen = 0;

export async function speak(text) {
  stopSpeaking();
  const mine = ++speakGen;
  try {
    const r = await fetch("/native/speak", {
      method: "POST",
      headers: { "Content-Type": "application/json", "X-Jugg-Voice": "1" },
      body: JSON.stringify({ text }),
    });
    if (!r.ok) throw new Error("no local voice");
    const buf = await r.arrayBuffer();
    if (mine !== speakGen) return false;
    const Ctx = window.AudioContext || window.webkitAudioContext;
    const ctx = new Ctx();
    const audio = await ctx.decodeAudioData(buf);
    if (mine !== speakGen) {
      ctx.close();
      return false;
    }
    return await new Promise((resolve) => {
      const src = ctx.createBufferSource();
      src.buffer = audio;
      src.connect(ctx.destination);
      playing = { ctx, src, resolve };
      src.onended = () => {
        if (playing && playing.src === src) playing = null;
        ctx.close().catch(() => {});
        resolve(true);
      };
      src.start();
    });
  } catch {
    if (mine !== speakGen) return false;
    return systemSpeak(text);
  }
}

function systemSpeak(text) {
  return new Promise((resolve) => {
    if (!canSpeak()) return resolve(false);
    window.speechSynthesis.cancel();
    const u = new SpeechSynthesisUtterance(text);
    utterance = u;
    u.onend = () => { if (utterance === u) utterance = null; resolve(true); };
    u.onerror = () => { if (utterance === u) utterance = null; resolve(false); };
    window.speechSynthesis.speak(u);
  });
}

export function stopSpeaking() {
  speakGen++;
  utterance = null;
  if (canSpeak()) window.speechSynthesis.cancel();
  const p = playing;
  playing = null;
  if (p) {
    try { p.src.stop(); } catch {}
    p.ctx.close().catch(() => {});
    p.resolve(false);
  }
}
