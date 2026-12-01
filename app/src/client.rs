//! Browser-only glue: passkey ceremonies (js/passkey.js) and the chat event stream.
//! On the server these are no-ops so components compile for SSR too.

use crate::api::StreamEvent;

#[cfg(feature = "hydrate")]
mod js {
    use wasm_bindgen::prelude::*;
    #[wasm_bindgen(module = "/js/passkey.js")]
    extern "C" {
        #[wasm_bindgen(js_name = passkeyRegister)]
        pub fn passkey_register(label: &str) -> js_sys::Promise;
        #[wasm_bindgen(js_name = passkeyLogin)]
        pub fn passkey_login(any_device: bool) -> js_sys::Promise;
        #[wasm_bindgen(js_name = passkeyHere)]
        pub fn passkey_here() -> bool;
    }
    #[wasm_bindgen(module = "/js/voice.js")]
    extern "C" {
        #[wasm_bindgen(js_name = voiceStart)]
        pub fn voice_start(on_tick: &js_sys::Function) -> js_sys::Promise;
        #[wasm_bindgen(js_name = voiceFinish)]
        pub fn voice_finish() -> js_sys::Promise;
        #[wasm_bindgen(js_name = voiceCancel)]
        pub fn voice_cancel();
        #[wasm_bindgen(js_name = voiceMaxSeconds)]
        pub fn voice_max_seconds() -> f64;
        #[wasm_bindgen(js_name = canSpeak)]
        pub fn can_speak() -> bool;
        #[wasm_bindgen(js_name = speak)]
        pub fn speak(text: &str) -> js_sys::Promise;
        #[wasm_bindgen(js_name = stopSpeaking)]
        pub fn stop_speaking();
    }
    #[wasm_bindgen(module = "/js/haru.js")]
    extern "C" {
        #[wasm_bindgen(js_name = haruStart)]
        pub fn haru_start(on_event: &js_sys::Function) -> js_sys::Promise;
        #[wasm_bindgen(js_name = haruStop)]
        pub fn haru_stop();
        #[wasm_bindgen(js_name = haruMute)]
        pub fn haru_mute(on: bool);
        #[wasm_bindgen(js_name = haruTell)]
        pub fn haru_tell(text: &str);
    }
    #[wasm_bindgen(module = "/js/handoff.js")]
    extern "C" {
        #[wasm_bindgen(js_name = imageFromEvent)]
        pub fn image_from_event(ev: &JsValue) -> JsValue;
        #[wasm_bindgen(js_name = droppedUrl)]
        pub fn dropped_url(ev: &JsValue) -> String;
        #[wasm_bindgen(js_name = uploadHandoff)]
        pub fn upload_handoff(id: &str, file: &JsValue) -> js_sys::Promise;
        #[wasm_bindgen(js_name = uploadDiscoveryRef)]
        pub fn upload_discovery_ref(id: &str, file: &JsValue) -> js_sys::Promise;
        #[wasm_bindgen(js_name = filesFromEvent)]
        pub fn files_from_event(ev: &JsValue) -> js_sys::Array;
        #[wasm_bindgen(js_name = sendChatImages)]
        pub fn send_chat_images(conversation: &str, text: &str, files: js_sys::Array, tweak: &str) -> js_sys::Promise;
        #[wasm_bindgen(js_name = copyText)]
        pub fn copy_text(text: &str) -> js_sys::Promise;
    }
}

/// An image file the owner dropped, pasted or picked (`None` if there isn't one).
/// When a drop carried only a web address, `Err` holds it.
#[cfg(feature = "hydrate")]
pub fn image_in(ev: &wasm_bindgen::JsValue) -> Result<Option<wasm_bindgen::JsValue>, String> {
    let f = js::image_from_event(ev);
    if f.is_null() || f.is_undefined() {
        let url = js::dropped_url(ev);
        return if url.is_empty() { Ok(None) } else { Err(url) };
    }
    Ok(Some(f))
}

/// Wait in the browser without blocking (for polling).
#[cfg(feature = "hydrate")]
pub async fn sleep_ms(ms: i32) {
    let p = js_sys::Promise::new(&mut |resolve, _| {
        if let Some(w) = web_sys::window() {
            let _ = w.set_timeout_with_callback_and_timeout_and_arguments_0(&resolve, ms);
        }
    });
    let _ = wasm_bindgen_futures::JsFuture::from(p).await;
}

/// Upload the owner's image for a hand-off. Ok(view) or a message to show.
#[cfg(feature = "hydrate")]
pub async fn upload_handoff(id: &str, file: &wasm_bindgen::JsValue) -> Result<crate::api::HandoffView, String> {
    upload_result(js::upload_handoff(id, file)).await
}

/// Upload one design reference for a brand discovery.
#[cfg(feature = "hydrate")]
pub async fn upload_discovery_ref(discovery: &str, file: &wasm_bindgen::JsValue) -> Result<crate::api::RefView, String> {
    upload_result(js::upload_discovery_ref(discovery, file)).await
}

#[cfg(feature = "hydrate")]
pub fn chat_files(ev: &wasm_bindgen::JsValue) -> Vec<web_sys::File> {
    use wasm_bindgen::JsCast;
    js::files_from_event(ev).iter().filter_map(|file| file.dyn_into().ok()).collect()
}

#[cfg(feature = "hydrate")]
pub async fn send_chat_images(conversation: Option<String>, text: String, files: Vec<web_sys::File>, tweak: Option<String>) -> Result<crate::api::TurnTicket, String> {
    upload_result(js::send_chat_images(
        conversation.as_deref().unwrap_or_default(), &text, files.into_iter().collect(), tweak.as_deref().unwrap_or_default(),
    )).await
}

#[cfg(feature = "hydrate")]
async fn upload_result<T: serde::de::DeserializeOwned>(request: js_sys::Promise) -> Result<T, String> {
    let raw = wasm_bindgen_futures::JsFuture::from(request).await.ok().and_then(|v| v.as_string()).unwrap_or_default();
    let v: serde_json::Value = serde_json::from_str(&raw).map_err(|_| "Upload failed.".to_string())?;
    if v["ok"] == true {
        serde_json::from_str(v["json"].as_str().unwrap_or_default()).map_err(|_| "Upload failed.".to_string())
    } else {
        Err(v["error"].as_str().unwrap_or("Upload failed.").to_string())
    }
}

/// Copy text to the clipboard (best effort).
pub fn copy(text: &str) {
    #[cfg(feature = "hydrate")]
    {
        let p = js::copy_text(text);
        leptos::task::spawn_local(async move {
            let _ = wasm_bindgen_futures::JsFuture::from(p).await;
        });
    }
    let _ = text;
}

/// Returns "ok" or a message to show.
pub async fn register_passkey(label: String) -> String {
    #[cfg(feature = "hydrate")]
    {
        return wasm_bindgen_futures::JsFuture::from(js::passkey_register(&label)).await.ok().and_then(|v| v.as_string()).unwrap_or_else(|| "Passkey setup failed.".into());
    }
    #[allow(unreachable_code)]
    {
        let _ = label;
        "unavailable".into()
    }
}

/// `any_device`: also offer passkeys this browser doesn't hold (phone QR code).
pub async fn login_passkey(any_device: bool) -> String {
    #[cfg(feature = "hydrate")]
    {
        return wasm_bindgen_futures::JsFuture::from(js::passkey_login(any_device)).await.ok().and_then(|v| v.as_string()).unwrap_or_else(|| "Passkey sign-in failed.".into());
    }
    #[allow(unreachable_code)]
    {
        let _ = any_device;
        "unavailable".into()
    }
}

/// This browser made or used a Juggernaught passkey before.
pub fn passkey_here() -> bool {
    #[cfg(feature = "hydrate")]
    {
        return js::passkey_here();
    }
    #[allow(unreachable_code)]
    true
}

/// Full page load to `path` (picks up a fresh session cookie everywhere).
pub fn go(path: &str) {
    #[cfg(feature = "hydrate")]
    if let Some(w) = web_sys::window() {
        let _ = w.location().assign(path);
    }
    let _ = path;
}

/// Open the SSE stream for a chat turn. `on_event` runs for every event;
/// the stream closes itself on `Done` or on a connection error.
pub fn open_stream(turn_id: &str, on_event: impl Fn(StreamEvent) + 'static) {
    #[cfg(feature = "hydrate")]
    {
        use std::rc::Rc;
        use wasm_bindgen::{closure::Closure, JsCast};
        let Ok(es) = web_sys::EventSource::new(&format!("/api/chat/stream/{turn_id}")) else {
            on_event(StreamEvent::Error { message: "Couldn't open the connection.".into() });
            on_event(StreamEvent::Done);
            return;
        };
        type Handlers = (Closure<dyn FnMut(web_sys::MessageEvent)>, Closure<dyn FnMut(web_sys::Event)>);
        let es = Rc::new(es);
        let on_event = Rc::new(on_event);
        // The callbacks live until the turn ends, then are freed (not leaked per
        // turn). They can't be dropped while one of them is running, so the
        // release waits a tick.
        let held: Rc<std::cell::RefCell<Option<Handlers>>> = Rc::default();
        let finish = {
            let (es, held) = (es.clone(), held.clone());
            move || {
                es.close();
                es.set_onmessage(None);
                es.set_onerror(None);
                let held = held.clone();
                leptos::task::spawn_local(async move {
                    held.borrow_mut().take();
                });
            }
        };
        let (fin_m, cb_m) = (finish.clone(), on_event.clone());
        let onmessage = Closure::<dyn FnMut(web_sys::MessageEvent)>::new(move |e: web_sys::MessageEvent| {
            let Some(data) = e.data().as_string() else { return };
            let ev: StreamEvent = serde_json::from_str(&data).unwrap_or(StreamEvent::Usage {});
            let done = matches!(ev, StreamEvent::Done);
            cb_m(ev);
            if done {
                fin_m();
            }
        });
        let (es_e, cb_e) = (es.clone(), on_event.clone());
        let onerror = Closure::<dyn FnMut(web_sys::Event)>::new(move |_| {
            // EventSource would auto-reconnect; a turn is single-use, so stop instead.
            if es_e.ready_state() != web_sys::EventSource::CLOSED {
                finish();
                cb_e(StreamEvent::Error { message: "Connection lost.".into() });
                cb_e(StreamEvent::Done);
            }
        });
        es.set_onmessage(Some(onmessage.as_ref().unchecked_ref()));
        es.set_onerror(Some(onerror.as_ref().unchecked_ref()));
        *held.borrow_mut() = Some((onmessage, onerror));
    }
    #[cfg(not(feature = "hydrate"))]
    {
        let _ = (turn_id, on_event);
    }
}

/// Haru live voice (desktop window only; see js/haru.js and `crate::haru`).
#[cfg(feature = "hydrate")]
pub mod haru {
    use super::js;
    use wasm_bindgen::prelude::*;

    thread_local! {
        static EVENTS: std::cell::RefCell<Option<Closure<dyn FnMut(JsValue)>>> = const { std::cell::RefCell::new(None) };
    }

    /// Open the mic and talk with Haru. `on_event` gets each message as JSON.
    /// `Err` is a sentence for the owner.
    pub async fn start(mut on_event: impl FnMut(serde_json::Value) + 'static) -> Result<(), String> {
        let cb = Closure::<dyn FnMut(JsValue)>::new(move |v: JsValue| {
            let text = js_sys::JSON::stringify(&v).ok().and_then(|s| s.as_string()).unwrap_or_default();
            if let Ok(v) = serde_json::from_str(&text) {
                on_event(v);
            }
        });
        let promise = js::haru_start(cb.as_ref().unchecked_ref());
        EVENTS.with(|t| *t.borrow_mut() = Some(cb));
        wasm_bindgen_futures::JsFuture::from(promise).await.map(|_| ()).map_err(|e| match e.as_string().as_deref() {
            Some("NotAllowedError") | Some("SecurityError") => "Microphone access is off. Turn it on for Juggernaught in System Settings › Privacy & Security › Microphone.".into(),
            Some("NotFoundError") | Some("OverconstrainedError") => "No microphone found. Plug one in and try again.".into(),
            Some("Cancelled") => "Cancelled".into(),
            _ => "Couldn't open the microphone.".into(),
        })
    }

    pub fn stop() {
        js::haru_stop();
        EVENTS.with(|t| t.borrow_mut().take());
    }

    /// Silence Haru (while a result is read aloud) without ending the conversation.
    pub fn mute(on: bool) {
        js::haru_mute(on);
    }

    /// A short spoken note Haru hears (it knows what was handed off or finished).
    pub fn tell(text: &str) {
        js::haru_tell(text);
    }
}

/// Voice input (desktop window only; see js/voice.js and `crate::speech`).
#[cfg(feature = "hydrate")]
pub mod voice {
    use super::js;
    use wasm_bindgen::prelude::*;

    thread_local! {
        static TICK: std::cell::RefCell<Option<Closure<dyn FnMut(f64, f64)>>> = const { std::cell::RefCell::new(None) };
    }

    pub fn max_seconds() -> f64 {
        js::voice_max_seconds()
    }

    /// Open the mic and record. `on_tick(level 0..1, seconds)` runs as audio arrives.
    /// `Err` is a sentence for the owner.
    pub async fn start(on_tick: impl FnMut(f64, f64) + 'static) -> Result<(), String> {
        let cb = Closure::<dyn FnMut(f64, f64)>::new(on_tick);
        let promise = js::voice_start(cb.as_ref().unchecked_ref());
        TICK.with(|t| *t.borrow_mut() = Some(cb));
        match wasm_bindgen_futures::JsFuture::from(promise).await {
            Ok(_) => Ok(()),
            Err(e) => Err(match e.as_string().as_deref() {
                Some("NotAllowedError") | Some("SecurityError") => {
                    "Microphone access is off. Turn it on for Juggernaught in System Settings › Privacy & Security › Microphone.".into()
                }
                Some("NotFoundError") | Some("OverconstrainedError") => "No microphone found. Plug one in and try again.".into(),
                Some("NotReadableError") | Some("AbortError") => "The microphone is busy or stopped working. Try again.".into(),
                Some("Unsupported") => "This window can't record audio.".into(),
                Some("Cancelled") => "Cancelled".into(),
                _ => "Couldn't open the microphone.".into(),
            }),
        }
    }

    /// Stop recording, close the mic and transcribe on this Mac.
    pub async fn finish() -> Result<String, String> {
        TICK.with(|t| t.borrow_mut().take());
        let raw = wasm_bindgen_futures::JsFuture::from(js::voice_finish()).await.ok().and_then(|v| v.as_string()).unwrap_or_default();
        let v: serde_json::Value = serde_json::from_str(&raw).map_err(|_| "Couldn't transcribe that recording.".to_string())?;
        if v["ok"] == true {
            Ok(v["text"].as_str().unwrap_or_default().trim().to_string())
        } else {
            Err(v["error"].as_str().unwrap_or("Couldn't transcribe that recording.").to_string())
        }
    }

    /// Throw the recording (or transcription in flight) away and close the mic.
    pub fn cancel() {
        js::voice_cancel();
        TICK.with(|t| t.borrow_mut().take());
    }

    pub fn can_speak() -> bool {
        js::can_speak()
    }

    /// Read `text` aloud with the system's on-device voice; returns when done or stopped.
    pub async fn speak(text: &str) {
        let _ = wasm_bindgen_futures::JsFuture::from(js::speak(text)).await;
    }

    pub fn stop_speaking() {
        js::stop_speaking();
    }
}
