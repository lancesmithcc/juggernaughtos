// Haru live voice for the desktop app (see app/src/haru.rs).
// Streams the mic (48 kHz float32 mono) to this Mac's own server, which runs the
// Haru-4B model and transcribes the owner on-device, and plays Haru's voice back.
// Nothing here starts a chat turn: the page does that when the owner says
// "go ahead" or presses Ask Juggernaught.

const RATE = 48000;
let live = null; // the session in progress
let gen = 0;

// Starts a session. `onEvent(json)` gets {type: status|hello|ready|haru|heard|error|closed}
// and {type: "level", value} for the mic meter. Rejects with an error name.
export async function haruStart(onEvent) {
  haruStop();
  const mine = ++gen;
  if (!navigator.mediaDevices || !navigator.mediaDevices.getUserMedia) throw "Unsupported";
  let stream;
  try {
    // Echo cancellation keeps Haru's own voice out of what we transcribe.
    stream = await navigator.mediaDevices.getUserMedia({
      audio: { channelCount: 1, echoCancellation: true, noiseSuppression: true, autoGainControl: true },
    });
  } catch (e) {
    throw (e && e.name) || "Error";
  }
  if (mine !== gen) {
    stream.getTracks().forEach((t) => t.stop());
    throw "Cancelled";
  }
  const Ctx = window.AudioContext || window.webkitAudioContext;
  const ctx = new Ctx();
  const s = { stream, ctx, ws: null, queue: [], queued: 0, playing: false, muted: false, src: null, mic: null, out: null };
  live = s;
  const ratio = ctx.sampleRate / RATE; // device samples per model sample

  // Playback: Haru's 48 kHz frames, resampled to the device rate on the fly.
  s.out = ctx.createScriptProcessor(2048, 1, 1);
  let pos = 0; // fractional read position in queue[0]
  s.out.onaudioprocess = (e) => {
    const o = e.outputBuffer.getChannelData(0);
    // Wait for ~3 frames before starting, so a late step doesn't click.
    if (!s.playing && s.queued >= RATE * 0.4) s.playing = true;
    for (let i = 0; i < o.length; i++) {
      if (!s.playing || !s.queue.length) {
        o[i] = 0;
        if (s.playing && !s.queue.length) s.playing = false;
        continue;
      }
      const cur = s.queue[0];
      const k = Math.floor(pos);
      o[i] = s.muted ? 0 : cur[k];
      pos += 1 / ratio;
      if (pos >= cur.length) {
        pos -= cur.length;
        s.queued -= cur.length;
        s.queue.shift();
      }
    }
  };
  s.out.connect(ctx.destination);

  // Capture: device rate -> 48 kHz, sent as little-endian float32.
  s.src = ctx.createMediaStreamSource(stream);
  s.mic = ctx.createScriptProcessor(2048, 1, 1);
  let carry = 0;
  s.mic.onaudioprocess = (e) => {
    const d = e.inputBuffer.getChannelData(0);
    let sum = 0;
    for (let i = 0; i < d.length; i++) sum += d[i] * d[i];
    try {
      onEvent({ type: "level", value: Math.min(1, Math.sqrt(sum / d.length) * 5) });
    } catch {}
    if (!s.ws || s.ws.readyState !== 1 || !s.started) return;
    const n = Math.floor((d.length - carry) / ratio);
    const out = new Float32Array(Math.max(0, n));
    for (let i = 0; i < out.length; i++) out[i] = d[Math.min(d.length - 1, Math.floor(carry + i * ratio))];
    carry = carry + out.length * ratio - d.length;
    if (carry < 0) carry = 0;
    s.ws.send(out.buffer);
  };
  s.src.connect(s.mic);
  s.mic.connect(ctx.destination); // must be connected to run; it writes silence
  if (ctx.state === "suspended") await ctx.resume();

  const proto = location.protocol === "https:" ? "wss:" : "ws:";
  s.ws = new WebSocket(`${proto}//${location.host}/native/haru`);
  s.ws.binaryType = "arraybuffer";
  s.ws.onopen = () => {
    if (live !== s) return;
    s.ws.send(JSON.stringify({ type: "start" }));
    s.started = true;
  };
  s.ws.onmessage = (m) => {
    if (live !== s) return;
    if (typeof m.data === "string") {
      try {
        onEvent(JSON.parse(m.data));
      } catch {}
      return;
    }
    const f = new Float32Array(m.data);
    s.queue.push(f);
    s.queued += f.length;
    // Never let latency pile up: drop the oldest audio past ~1.5 s.
    while (s.queued > RATE * 1.5 && s.queue.length > 1) s.queued -= s.queue.shift().length;
  };
  s.ws.onclose = () => {
    if (live === s) {
      try {
        onEvent({ type: "closed" });
      } catch {}
      haruStop();
    }
  };
}

// A short note Haru hears (spoken on this Mac), e.g. "I've sent that to Juggernaught".
export function haruTell(text) {
  if (live && live.ws && live.ws.readyState === 1) live.ws.send(JSON.stringify({ type: "tell", text }));
}

// Silences Haru's voice (while a result is read aloud) without ending the session.
export function haruMute(on) {
  if (live) live.muted = !!on;
}

export function haruActive() {
  return !!live;
}

// Ends the session: closes the socket and the mic.
export function haruStop() {
  gen++;
  const s = live;
  live = null;
  if (!s) return;
  try {
    s.ws && s.ws.close();
  } catch {}
  try {
    s.mic && s.mic.disconnect();
    s.src && s.src.disconnect();
    s.out && s.out.disconnect();
  } catch {}
  s.stream.getTracks().forEach((t) => t.stop());
  s.ctx.close().catch(() => {});
}
