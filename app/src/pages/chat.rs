use crate::api::{get_overview, handoff_retry_codex, handoff_status, handoff_use_api, start_turn, ApprovalView, AssetCard, ChatImage, HandoffView, StreamEvent, ToolActivity};
use crate::pages::assets::{ApprovalCard, AssetTile};
use leptos::prelude::*;

#[derive(Clone)]
struct Msg {
    id: usize,
    user: bool,
    text: RwSignal<String>,
    images: Vec<ChatImage>,
    tools: RwSignal<Vec<ToolActivity>>,
    live: RwSignal<Option<String>>,
    streaming: RwSignal<bool>,
    assets: RwSignal<Vec<AssetCard>>,
    approvals: RwSignal<Vec<ApprovalView>>,
    /// Images for the owner to make in ChatGPT and drop back here.
    handoffs: RwSignal<Vec<HandoffView>>,
}

/// Set when the owner adds a hand-off image, so the chat can tell the agent.
#[derive(Clone, Copy)]
struct HandoffAdded(RwSignal<Option<String>>);

impl Msg {
    fn new(id: usize, user: bool, text: String) -> Self {
        Self { id, user, images: vec![], text: RwSignal::new(text), tools: RwSignal::new(vec![]), live: RwSignal::new(None), streaming: RwSignal::new(!user), assets: RwSignal::new(vec![]), approvals: RwSignal::new(vec![]), handoffs: RwSignal::new(vec![]) }
    }
}

/// The chat in progress. The workspace keeps it, so moving to Assets and back
/// finds the conversation where it was (and a reply keeps streaming into it
/// meanwhile). "New chat" starts over.
#[derive(Clone, Copy)]
pub struct ChatSession {
    messages: RwSignal<Vec<Msg>>,
    conversation: RwSignal<Option<String>>,
    busy: RwSignal<bool>,
    current_turn: RwSignal<Option<String>>,
    draft: RwSignal<String>,
    next_id: StoredValue<usize>,
    /// Bumped by "New chat": a reply still finishing from before leaves the new chat alone.
    generation: StoredValue<u32>,
    /// This conversation's owner, a child of the workspace's: its messages
    /// outlive the chat page, and "New chat" disposes of them all at once.
    /// (Never hold the workspace's own owner here: stored in its own arena, that
    /// strong reference would keep the workspace alive forever.)
    owner: StoredValue<Option<Owner>>,
}

impl ChatSession {
    /// Make it under the component that should keep it (the workspace).
    pub fn new() -> Self {
        Self {
            messages: RwSignal::new(vec![]),
            conversation: RwSignal::new(None),
            busy: RwSignal::new(false),
            current_turn: RwSignal::new(None),
            draft: RwSignal::new(String::new()),
            next_id: StoredValue::new(0),
            generation: StoredValue::new(0),
            owner: StoredValue::new(Owner::current().map(|o| o.child())),
        }
    }

    /// "New chat": an empty thread. A reply still streaming from the old one
    /// carries on server-side and stays in that conversation.
    pub fn reset(&self) {
        self.generation.update_value(|g| *g += 1);
        self.messages.set(vec![]);
        // Free the old thread's signals; a reply still streaming into them just stops showing.
        let fresh = self.owner.with_value(|o| o.as_ref().and_then(Owner::parent)).map(|p| p.child());
        if let Some(old) = std::mem::replace(&mut *self.owner.write_value(), fresh) {
            // After the thread has re-rendered without them (effects run as microtasks).
            #[cfg(feature = "hydrate")]
            set_timeout(move || old.cleanup(), std::time::Duration::ZERO);
            #[cfg(not(feature = "hydrate"))]
            old.cleanup();
        }
        self.conversation.set(None);
        self.busy.set(false);
        self.current_turn.set(None);
        self.draft.set(String::new());
    }

    /// Called as the chat page closes. A signal only forgets a closed page's
    /// effects when it next changes, and these outlive the page and rarely change,
    /// so each visit to Chat would leave its subscriptions behind (a few KB per
    /// visit, never freed). Nudging them drops the dead ones; nothing else
    /// subscribes to them, so nothing re-runs.
    fn release_page(&self) {
        let _ = self.messages.try_with_untracked(|ms| {
            for m in ms {
                m.text.notify();
                m.tools.notify();
                m.live.notify();
                m.streaming.notify();
                m.assets.notify();
                m.approvals.notify();
                m.handoffs.notify();
            }
        });
        self.messages.notify();
        self.conversation.notify();
        self.busy.notify();
        self.current_turn.notify();
        self.draft.notify();
    }

    fn make<T>(&self, f: impl FnOnce() -> T) -> T {
        match self.owner.get_value() {
            Some(o) => o.with(f),
            None => f(),
        }
    }
}

impl Default for ChatSession {
    fn default() -> Self {
        Self::new()
    }
}

const ACCEPT_IMAGES: &str = "image/png,image/jpeg,image/webp,image/gif";

struct PendingImage {
    id: usize,
    name: String,
    preview: String,
    #[cfg(feature = "hydrate")]
    file: web_sys::File,
}

#[cfg(feature = "hydrate")]
impl Drop for PendingImage {
    fn drop(&mut self) {
        let _ = web_sys::Url::revoke_object_url(&self.preview);
    }
}

#[cfg(feature = "hydrate")]
fn add_images(
    queued: RwSignal<Vec<PendingImage>, LocalStorage>, next_image: StoredValue<usize>,
    error: RwSignal<Option<String>>, files: Vec<web_sys::File>,
) {
    error.set(None);
    queued.update(|images| {
        for file in files {
            if images.len() >= crate::api::MAX_CHAT_IMAGES {
                error.set(Some("Attach up to four images per message.".into()));
                break;
            }
            let mime = file.type_();
            if !mime.is_empty() && !ACCEPT_IMAGES.split(',').any(|supported| supported == mime) {
                error.set(Some("Choose a PNG, JPEG, WebP, or GIF image.".into()));
                continue;
            }
            if file.size() > crate::api::MAX_CHAT_IMAGE_BYTES as f64 {
                error.set(Some("Images can be up to 10 MB each.".into()));
                continue;
            }
            let Ok(preview) = web_sys::Url::create_object_url_with_blob(&file) else {
                error.set(Some("Couldn't preview the image.".into()));
                continue;
            };
            let id = next_image.get_value();
            next_image.set_value(id + 1);
            images.push(PendingImage { id, name: file.name(), preview, file });
        }
    });
}

#[component]
pub fn ChatPage() -> impl IntoView {
    let overview = Resource::new(|| (), |_| get_overview());
    let session = use_context::<ChatSession>().unwrap_or_default();
    let ChatSession { messages, conversation, busy, current_turn, draft, next_id, generation, .. } = session;
    // `/?ask=…` (from an empty Assets filter, say) starts the composer with the request.
    let asked = leptos_router::hooks::use_query_map().with_untracked(|q| q.get("ask")).unwrap_or_default();
    // `/?tweak=<asset id>` or `/?tweak=brand` (the Tweak buttons): changes to something
    // already made, in plain words. Stays on until the owner closes it.
    let tweak_target = leptos_router::hooks::use_query_map().with_untracked(|q| q.get("tweak")).filter(|t| !t.is_empty());
    let arrived_asking = !asked.is_empty() || tweak_target.is_some();
    if !asked.is_empty() {
        draft.set(asked);
    }
    let tweak = RwSignal::new(tweak_target.clone());
    provide_context(crate::pages::assets::TweakTarget(tweak));
    let tweak_card = Resource::new(move || tweak.get(), |t| async move {
        match t {
            Some(id) if id != "brand" => crate::api::get_asset_card(id).await.ok(),
            _ => None,
        }
    });
    Effect::new(move |_| {
        #[cfg(feature = "hydrate")]
        if arrived_asking {
            // After the page has painted, so nothing else takes focus back.
            set_timeout(|| {
                if let Some(el) = web_sys::window().and_then(|w| w.document()).and_then(|d| d.get_element_by_id("composer-input")) {
                    use leptos::wasm_bindgen::JsCast;
                    if let Ok(t) = el.dyn_into::<web_sys::HtmlElement>() {
                        let _ = t.focus();
                    }
                }
            }, std::time::Duration::from_millis(120));
        }
        #[cfg(not(feature = "hydrate"))]
        let _ = arrived_asking;
    });
    let added = RwSignal::new(None::<String>);
    provide_context(HandoffAdded(added));

    // Browser files aren't Send, so the browser keeps them in local storage. The server
    // must not: a local signal panics when the render drops it on another thread.
    #[cfg(feature = "hydrate")]
    let queued = RwSignal::new_local(Vec::<PendingImage>::new());
    #[cfg(not(feature = "hydrate"))]
    let queued = RwSignal::new(Vec::<PendingImage>::new());
    #[cfg(feature = "hydrate")]
    let next_image = StoredValue::new(0usize);
    let sending = RwSignal::new(false);
    let attachment_error = RwSignal::new(None::<String>);
    let dragging = RwSignal::new(false);
    let file_input = NodeRef::<leptos::html::Input>::new();

    // Voice input (desktop window only). The mic records only between two clicks;
    // the words land in the draft and go nowhere until the owner presses Send.
    let speech = RwSignal::new(crate::api::SpeechInput::default());
    let mic = RwSignal::new(Mic::Idle);
    let mic_secs = RwSignal::new(0.0f64);
    let mic_level = RwSignal::new(0.0f64);
    let mic_note = RwSignal::new(None::<String>);
    let mic_gen = StoredValue::new(0u32);
    // The words last dictated into the draft: a turn sent with them still in it
    // is read back aloud.
    let dictated = StoredValue::new(String::new());
    // Haru live voice (app window only): (shown, usable, why not).
    let haru_info = RwSignal::new((false, false, String::new()));
    let haru = RwSignal::new(HaruState::Off);
    // What was said, newest last: (the owner?, words).
    let captions = RwSignal::new(Vec::<(bool, String)>::new());
    // The owner's words since the last hand-off: what goes to the AI.
    let asked = RwSignal::new(String::new());
    // The next reply is read aloud (Haru is muted while it is).
    let haru_read = StoredValue::new(false);
    Effect::new(move |_| {
        #[cfg(feature = "hydrate")]
        leptos::task::spawn_local(async move {
            if let Ok(s) = crate::api::get_speech_input().await {
                let _ = speech.try_set(s);
            }
            if let Ok(h) = crate::api::haru_status().await {
                let _ = haru_info.try_set(h);
            }
        });
    });
    on_cleanup(move || {
        session.release_page();
        #[cfg(feature = "hydrate")]
        {
            crate::client::voice::cancel();
            crate::client::voice::stop_speaking();
            crate::client::haru::stop();
        }
    });
    let mic_finish = move || {
        #[cfg(feature = "hydrate")]
        {
            if mic.get_untracked() != Mic::Listening {
                return;
            }
            mic.set(Mic::Transcribing);
            let mine = mic_gen.get_value();
            leptos::task::spawn_local(async move {
                let result = crate::client::voice::finish().await;
                if mic_gen.try_get_value() != Some(mine) {
                    return;
                }
                mic.set(Mic::Idle);
                match result {
                    Ok(text) if text.is_empty() => mic_note.set(Some("Didn't catch any words. Try again a little closer to the mic.".into())),
                    Ok(text) => {
                        let text_copy = text.clone();
                        draft.update(|d| {
                            if d.trim().is_empty() {
                                *d = text;
                            } else {
                                if !d.ends_with(char::is_whitespace) {
                                    d.push(' ');
                                }
                                d.push_str(&text);
                            }
                        });
                        dictated.set_value(text_copy);
                        focus_composer();
                    }
                    Err(e) => mic_note.set(Some(e)),
                }
            });
        }
    };
    let mic_click = move |_| {
        mic_note.set(None);
        match mic.get_untracked() {
            Mic::Idle => {
                if let Some(reason) = speech.with_untracked(|s| (!s.available).then(|| s.reason.clone())) {
                    mic_note.set(Some(if reason.is_empty() { "Voice isn't available here.".into() } else { reason }));
                } else {
                    #[cfg(feature = "hydrate")]
                    {
                        mic_gen.update_value(|g| *g += 1);
                        let mine = mic_gen.get_value();
                        mic.set(Mic::Opening);
                        mic_secs.set(0.0);
                        mic_level.set(0.0);
                        let max = crate::client::voice::max_seconds();
                        leptos::task::spawn_local(async move {
                            let tick = move |level: f64, secs: f64| {
                                if mic_gen.try_get_value() != Some(mine) {
                                    return;
                                }
                                mic_level.set(level);
                                mic_secs.set(secs);
                                if secs >= max {
                                    // Not inside the audio callback: finishing drops it.
                                    leptos::task::spawn_local(async move { mic_finish() });
                                }
                            };
                            let opened = crate::client::voice::start(tick).await;
                            if mic_gen.try_get_value() != Some(mine) {
                                return;
                            }
                            match opened {
                                Ok(()) => mic.set(Mic::Listening),
                                Err(e) => {
                                    mic.set(Mic::Idle);
                                    if e != "Cancelled" {
                                        mic_note.set(Some(e));
                                    }
                                }
                            }
                        });
                    }
                }
            }
            Mic::Listening => mic_finish(),
            Mic::Speaking => {
                #[cfg(feature = "hydrate")]
                crate::client::voice::stop_speaking();
                mic.set(Mic::Idle);
            }
            Mic::Opening | Mic::Transcribing => {}
        }
    };
    let mic_cancel = move |_| {
        mic_gen.update_value(|g| *g += 1);
        #[cfg(feature = "hydrate")]
        crate::client::voice::cancel();
        mic.set(Mic::Idle);
        mic_note.set(Some("Recording discarded.".into()));
    };

    let submit = move |text: String, manual: bool| {
        let text = text.trim().to_string();
        let has_images = manual && queued.with_untracked(|items| !items.is_empty());
        if (text.is_empty() && !has_images) || busy.get_untracked() {
            return;
        }
        busy.set(true);
        if manual {
            sending.set(true);
            attachment_error.set(None);
        }
        // A dictated draft sent as it stands: read the reply aloud when it's done.
        let read_back = (manual && dictated.with_value(|w| !w.is_empty() && text.contains(w.as_str()))) || std::mem::take(&mut *haru_read.write_value());

        let tweaking = tweak.get_untracked();
        let gen = generation.get_value();
        // Still the same chat (no "New chat" since this turn started)?
        let ours = move || generation.try_get_value() == Some(gen);
        leptos::task::spawn_local(async move {
            let conv = conversation.get_untracked();
            let result = async {
                #[cfg(feature = "hydrate")]
                if has_images {
                    let files = queued.with_untracked(|items| items.iter().map(|image| image.file.clone()).collect());
                    return crate::client::send_chat_images(conv, text.clone(), files, tweaking.clone()).await;
                }
                start_turn(conv, text.clone(), tweaking.clone()).await.map_err(|e| e.to_string().replace("error running server function: ", ""))
            }.await;
            // The page may have closed meanwhile (the owner moved to Assets): its own
            // signals are gone then, so only try them.
            if manual {
                let _ = sending.try_set(false);
            }
            match result {
                Ok(ticket) => {
                    if manual {
                        draft.set(String::new());
                        let _ = queued.try_update(Vec::clear);
                        let _ = dictated.try_update_value(|d| d.clear());
                    }
                    let id = next_id.get_value();
                    next_id.set_value(id + 2);
                    if !ours() {
                        return;
                    }
                    let mut message = session.make(|| Msg::new(id, true, text));
                    message.images = ticket.images;
                    let reply = session.make(|| Msg::new(id + 1, false, String::new()));
                    messages.update(|m| m.extend([message, reply.clone()]));
                    conversation.set(Some(ticket.conversation_id));
                    current_turn.set(Some(ticket.turn_id.clone()));
                    crate::client::open_stream(&ticket.turn_id, move |ev| match ev {
                        StreamEvent::TextDelta { text } => reply.text.update(|t| t.push_str(&text)),
                        StreamEvent::ToolStarted { name } => reply.live.set(Some(format!("Using {}…", name.replace('_', " ")))),
                        StreamEvent::ToolFinished { name, summary, is_error } => {
                            reply.live.set(None);
                            reply.tools.update(|t| t.push(ToolActivity { name, summary: summary.chars().take(240).collect(), is_error }));
                        }
                        StreamEvent::ApprovalRequired { tool, summary } => {
                            reply.tools.update(|t| t.push(ToolActivity { name: format!("Needs your OK · {tool}"), summary, is_error: false }))
                        }
                        StreamEvent::Error { message } => reply.text.update(|t| t.push_str(&format!("\n\n_{message}_"))),
                        StreamEvent::Done => {
                            reply.streaming.set(false);
                            reply.live.set(None);
                            if ours() {
                                busy.set(false);
                                current_turn.set(None);
                            }
                            if read_back {
                                read_aloud(&reply, mic);
                            }
                        }
                        StreamEvent::Assets { items } => reply.assets.update(|a| a.extend(items)),
                        StreamEvent::Approvals { items } => reply.approvals.update(|a| a.extend(items)),
                        StreamEvent::Handoffs { items } => reply.handoffs.update(|h| h.extend(items)),
                        StreamEvent::Usage {} => {}
                    });
                }
                Err(e) => {
                    let _ = attachment_error.try_set(Some(e));
                    if ours() {
                        busy.set(false);
                    }
                }
            }
        });
    };

    // Haru: hand the owner's words to the connected AI as an ordinary turn.
    let hand_off = move || {
        let words = asked.get_untracked();
        if words.trim().is_empty() || busy.get_untracked() {
            return;
        }
        asked.set(String::new());
        haru_read.set_value(true);
        submit(spoken_request(&words), false);
        // Haru hears that it's handled, so it moves on instead of asking again.
        #[cfg(feature = "hydrate")]
        crate::client::haru::tell("Okay, I've sent that to Juggernaught and it's working on it now. That one's handled.");
    };
    let haru_toggle = move |_| {
        #[cfg(feature = "hydrate")]
        {
            if haru.get_untracked() != HaruState::Off {
                crate::client::haru::stop();
                haru.set(HaruState::Off);
                return;
            }
            captions.set(vec![]);
            asked.set(String::new());
            haru.set(HaruState::Starting("Opening the mic…".into()));
            leptos::task::spawn_local(async move {
                let started = crate::client::haru::start(move |ev| {
                    let text = ev["text"].as_str().unwrap_or_default().trim().to_string();
                    match ev["type"].as_str().unwrap_or_default() {
                        "status" => haru.set(HaruState::Starting(ev["message"].as_str().unwrap_or("Starting Haru…").to_string())),
                        "hello" => haru.set(HaruState::Live),
                        "haru" if !text.is_empty() => captions.update(|c| {
                            // Haru's words arrive a few at a time: grow its current line.
                            match c.last_mut() {
                                Some((false, line)) => {
                                    line.push(' ');
                                    line.push_str(&text);
                                }
                                _ => c.push((false, text)),
                            }
                            let n = c.len();
                            if n > 8 {
                                c.drain(..n - 8);
                            }
                        }),
                        "heard" if !text.is_empty() => {
                            captions.update(|c| {
                                c.push((true, text.clone()));
                                let n = c.len();
                                if n > 8 {
                                    c.drain(..n - 8);
                                }
                            });
                            if is_go_ahead(&text) {
                                asked.update(|a| {
                                    if !a.is_empty() {
                                        a.push(' ');
                                    }
                                    a.push_str(&text);
                                });
                                hand_off();
                            } else {
                                asked.update(|a| {
                                    if !a.is_empty() {
                                        a.push(' ');
                                    }
                                    a.push_str(&text);
                                });
                            }
                        }
                        "error" => {
                            crate::client::haru::stop();
                            haru.set(HaruState::Off);
                            mic_note.set(Some(ev["message"].as_str().unwrap_or("Haru stopped.").to_string()));
                        }
                        "closed" => haru.set(HaruState::Off),
                        _ => {}
                    }
                })
                .await;
                if let Err(e) = started {
                    haru.set(HaruState::Off);
                    if e != "Cancelled" {
                        mic_note.set(Some(e));
                    }
                }
            });
        }
    };

    // The owner added an image from ChatGPT: let the agent carry on with it.
    // (`submit` makes its messages under the chat session's owner, so nothing it
    // creates belongs to this effect. Don't capture `Owner::current()` here: an
    // effect holding its page's owner is a cycle that leaks the whole page.)
    Effect::new(move |_| {
        if let Some(text) = added.get().filter(|_| !busy.get()) {
            added.set(None);
            submit(text, false);
        }
    });

    // Server renders a neutral greeting; the browser swaps in time-of-day (no hydration mismatch).
    let greet = RwSignal::new("Welcome back.");
    Effect::new(move |_| greet.set(greeting()));

    let empty = move || messages.with(|m| m.is_empty());

    view! {
        <section class="chat" class:is-empty=empty>
            // The section plate opens every chat: the greeting while it's empty, a slim
            // "Chat" plate once the conversation starts.
            <div class="hero-greeting">
                <Show when=empty fallback=|| view! {
                    <div class="plate slim"><span class="plate-no" aria-hidden="true">"1"</span><h1>"Chat"</h1></div>
                }>
                    <div class="plate"><span class="plate-no" aria-hidden="true">"1"</span><h1 class="greeting">{move || greet.get()}</h1>
                        <crate::icons::Icon name="chat" size=120 stroke=1.25 class="plate-art"/>
                    </div>
                </Show>
            </div>

            <div class="thread" role="log" aria-live="polite" aria-busy=move || busy.get().to_string()>
                <For each=move || messages.get() key=|m| m.id let:m>
                    <Message msg=m/>
                </For>
            </div>
            <Show when=empty>
                <Parade draft=draft/>
            </Show>

            <div class="dock">
                // The question sits right above the suggestions and composer that answer it.
                <Show when=empty>
                    <p class="sub">
                        <Suspense fallback=|| "What are we making today?">
                            {move || Suspend::new(async move {
                                match overview.await {
                                    Ok(o) if o.business != "Juggernaught" => format!("What are we making for {} today?", o.business),
                                    _ => "What are we making today?".to_string(),
                                }
                            })}
                        </Suspense>
                    </p>
                </Show>
                <Suspense fallback=|| ()>
                    {move || Suspend::new(async move {
                        let suggestions = overview.await.map(|o| o.suggestions).unwrap_or_default();
                        view! {
                            <Show when=empty>
                                <div class="suggestions">
                                    {suggestions.clone().into_iter().enumerate().map(|(i, s)| {
                                        let label = s.clone();
                                        let pict = crate::icons::icon_for_words(&s);
                                        view! { <button class="chip" style=format!("--i:{i}") on:click=move |_| submit(label.clone(), true)><crate::icons::Icon name=pict size=16/>{s}</button> }
                                    }).collect_view()}
                                </div>
                            </Show>
                        }
                    })}
                </Suspense>
                {move || (haru.get() != HaruState::Off).then(|| view! {
                    <section class="haru-panel" aria-label="Voice conversation with Haru">
                        <header class="haru-head">
                            <span class="haru-dot" class:live=move || haru.get() == HaruState::Live aria-hidden="true"></span>
                            <strong>"Haru"</strong>
                            <span class="hint">{move || match haru.get() {
                                HaruState::Starting(m) => m,
                                _ => "Conversation only: Haru talks things through. Say “go ahead” and your AI does the work.".to_string(),
                            }}</span>
                        </header>
                        <ol class="haru-captions" aria-live="polite">
                            {move || captions.get().into_iter().map(|(you, words)| view! {
                                <li class:you=you><span class="who">{if you { "You" } else { "Haru" }}</span>{words}</li>
                            }).collect_view()}
                        </ol>
                        <div class="haru-ask">
                            <p class="hint">{move || if asked.with(|a| a.trim().is_empty()) {
                                "What you say is transcribed on this Mac. Your words, not Haru's, go to your AI.".to_string()
                            } else {
                                format!("Ready to send: “{}”", asked.get())
                            }}</p>
                            <div class="row-actions">
                                <button type="button" class="btn ghost small" disabled=move || asked.with(|a| a.is_empty()) on:click=move |_| asked.set(String::new())>"Clear"</button>
                                <button type="button" class="btn primary small" disabled=move || asked.with(|a| a.trim().is_empty()) || busy.get() on:click=move |_| hand_off()>
                                    <crate::icons::Icon name="send" size=14/>"Ask Juggernaught"</button>
                            </div>
                        </div>
                    </section>
                })}
                <form class="composer" class:dragging=move || dragging.get()
                    on:submit=move |ev| { ev.prevent_default(); submit(draft.get_untracked(), true); }
                    on:dragover=move |ev| { ev.prevent_default(); if !sending.get_untracked() { dragging.set(true); } }
                    on:dragleave=move |_| dragging.set(false)
                    on:drop=move |ev| {
                        ev.prevent_default();
                        dragging.set(false);
                        #[cfg(feature = "hydrate")]
                        if !sending.get_untracked() {
                            let files = crate::client::chat_files(&ev.into());
                            if files.is_empty() {
                                attachment_error.set(Some("Drop an image file or paste the copied image.".into()));
                            } else {
                                add_images(queued, next_image, attachment_error, files);
                            }
                        }
                    }
                    on:paste=move |ev| {
                        #[cfg(feature = "hydrate")]
                        if !sending.get_untracked() {
                            let files = crate::client::chat_files(&leptos::wasm_bindgen::JsValue::from(ev.clone()));
                            if !files.is_empty() {
                                ev.prevent_default();
                                add_images(queued, next_image, attachment_error, files);
                            }
                        }
                        let _ = ev;
                    }>
                    <Show when=move || queued.with(|images| !images.is_empty())>
                        <ul class="composer-images" aria-label="Images to send">
                            <For each=move || queued.with(|images| images.iter().map(|i| (i.id, i.name.clone(), i.preview.clone())).collect::<Vec<_>>())
                                key=|i| i.0 let:item>
                                <li>
                                    <img src=item.2 alt=item.1.clone() title=item.1.clone()/>
                                    <button type="button" aria-label=format!("Remove {}", item.1)
                                        disabled=move || sending.get()
                                        on:click=move |_| {
                                            queued.update(|images| images.retain(|i| i.id != item.0));
                                            attachment_error.set(None);
                                        }><crate::icons::Icon name="close" size=14/></button>
                                </li>
                            </For>
                        </ul>
                    </Show>
                    {move || tweak.get().map(|t| {
                        let brand = t == "brand";
                        view! {
                            <div class="tweak-bar" role="status">
                                <Suspense fallback=|| ()>
                                    {move || tweak_card.get().flatten().and_then(|c| c.preview_url.clone()).map(|p| view! { <img src=p alt=""/> })}
                                </Suspense>
                                <crate::icons::Icon name="sparkle" size=16/>
                                <span class="tweak-what">
                                    <strong>"Tweaking "</strong>
                                    <Suspense fallback=|| view! { <span>"…"</span> }>
                                        {move || if brand {
                                            "your brand standards".to_string()
                                        } else {
                                            tweak_card.get().flatten().map(|c| format!("“{}”", c.title)).unwrap_or_else(|| "this asset".into())
                                        }}
                                    </Suspense>
                                    <small>{if brand { "Say what to change: colours, fonts, voice, imagery, audience. It's saved as a new version you can undo." } else { "Say what to change. The original stays until you approve the new version." }}</small>
                                </span>
                                <button type="button" class="tweak-x" aria-label="Stop tweaking" title="Stop tweaking" on:click=move |_| tweak.set(None)><crate::icons::Icon name="close" size=14/></button>
                            </div>
                        }
                    })}
                    <label for="composer-input" class="sr-only">"Message Juggernaught"</label>
                    <textarea
                        id="composer-input"
                        rows="1"
                        readonly=move || sending.get()
                        placeholder=move || match tweak.get().as_deref() {
                            Some("brand") => "Make the green a bit deeper, and never say “solutions”",
                            Some(_) => "Bigger logo, warmer colours, shorter headline…",
                            None => "Ask for a logo, a post, a page, a poster…",
                        }
                        prop:value=move || draft.get()
                        on:input=move |ev| {
                            let value = event_target_value(&ev);
                            if dictated.with_value(|w| !w.is_empty() && !value.contains(w.as_str())) {
                                dictated.set_value(String::new());
                            }
                            draft.set(value);
                        }
                        on:keydown=move |ev: leptos::ev::KeyboardEvent| {
                            if ev.key() == "Enter" && !ev.shift_key() && !ev.is_composing() {
                                ev.prevent_default();
                                submit(draft.get_untracked(), true);
                            }
                        }
                    ></textarea>
                    <div class="composer-bar">
                        <input node_ref=file_input type="file" hidden multiple accept=ACCEPT_IMAGES
                            on:change=move |ev| {
                                #[cfg(feature = "hydrate")]
                                {
                                    let files = crate::client::chat_files(&ev.into());
                                    if let Some(input) = file_input.get() { input.set_value(""); }
                                    if !files.is_empty() { add_images(queued, next_image, attachment_error, files); }
                                }
                                #[cfg(not(feature = "hydrate"))]
                                let _ = ev;
                            }/>
                        <button type="button" class="icon-btn" aria-label="Attach images" title="Attach images"
                            disabled=move || sending.get() on:click=move |_| {
                                if let Some(input) = file_input.get() { input.click(); }
                            }><crate::icons::Icon name="attach" size=20/></button>
                        <Show when=move || speech.with(|s| s.native)>
                            <button type="button" class="icon-btn mic" class:on=move || mic.get() == Mic::Listening
                                style=move || format!("--lvl:{:.2}", if mic.get() == Mic::Listening { mic_level.get() } else { 0.0 })
                                aria-pressed=move || (mic.get() == Mic::Listening).to_string()
                                aria-label=move || mic_label(mic.get()) title=move || mic_label(mic.get())
                                disabled=move || sending.get() || matches!(mic.get(), Mic::Opening | Mic::Transcribing)
                                on:click=mic_click>
                                {move || if matches!(mic.get(), Mic::Listening | Mic::Speaking) {
                                    view! { <crate::icons::Icon name="stop" size=20/> }.into_any()
                                } else {
                                    view! { <crate::icons::Icon name="mic" size=20/> }.into_any()
                                }}
                            </button>
                            <Show when=move || matches!(mic.get(), Mic::Opening | Mic::Listening | Mic::Transcribing)>
                                <button type="button" class="icon-btn" aria-label="Discard recording" title="Discard recording" on:click=mic_cancel>
                                    <crate::icons::Icon name="close" size=18/>
                                </button>
                            </Show>
                        </Show>
                        <Show when=move || haru_info.with(|h| h.0)>
                            <button type="button" class="haru-btn" class:on=move || haru.get() != HaruState::Off
                                aria-pressed=move || (haru.get() != HaruState::Off).to_string()
                                disabled=move || !haru_info.with(|h| h.1) || mic.get() != Mic::Idle
                                title=move || haru_info.with(|h| if h.1 { "Talk with Haru: a voice conversation; say “go ahead” and your AI does the work".to_string() } else { h.2.clone() })
                                on:click=haru_toggle>
                                <crate::icons::Icon name="phone" size=16/>
                                {move || if haru.get() == HaruState::Off { "Talk with Haru" } else { "End" }}
                            </button>
                        </Show>
                        <span class="composer-status" role="status">{move || {
                            if sending.get() && queued.with(|i| !i.is_empty()) {
                                return "Uploading images…";
                            }
                            match mic.get() {
                                Mic::Opening => "Opening the mic…",
                                Mic::Listening => "Listening. Press stop when you're done.",
                                Mic::Transcribing => "Turning your words into text…",
                                Mic::Speaking => "Reading the reply aloud…",
                                Mic::Idle => "",
                            }
                        }}</span>
                        <Show when=move || mic.get() == Mic::Listening>
                            <span class="mic-clock" aria-hidden="true">{move || clock(mic_secs.get())}</span>
                        </Show>
                        {move || match current_turn.get().filter(|_| busy.get()) {
                            Some(turn) => view! {
                                <button type="button" class="send stop" aria-label="Stop the reply" title="Stop: what's written and made so far is kept"
                                    on:click=move |_| { let t = turn.clone(); leptos::task::spawn_local(async move { let _ = crate::api::cancel_turn(t).await; }); }>
                                    <crate::icons::Icon name="stop" size=18/></button>
                            }.into_any(),
                            None => view! {
                                <button type="submit" class="send" aria-label="Send"
                                    disabled=move || busy.get() || (draft.with(|d| d.trim().is_empty()) && queued.with(|i| i.is_empty()))><crate::icons::Icon name="send" size=20/></button>
                            }.into_any(),
                        }}
                    </div>
                </form>
                {move || attachment_error.get().map(|error| view! { <p class="composer-error" role="alert">{error}</p> })}
                {move || mic_note.get().map(|note| view! { <p class="composer-note" role="status">{note}</p> })}
                <p class="fineprint">"Drafts are checked against your brand before they are final. Publishing always asks first."</p>
            </div>
        </section>
    }
}

/// Where voice input is: the mic is open only while `Listening`.
/// Haru live voice in the composer.
#[derive(Clone, Debug, PartialEq, Eq)]
#[cfg_attr(not(feature = "hydrate"), allow(dead_code))]
enum HaruState {
    Off,
    /// Opening the mic / loading the model; the words say which.
    Starting(String),
    Live,
}

/// The owner told Haru to hand over: "go ahead", "do it", "send it/that",
/// "make it happen", or addressing Juggernaught, Claude or Codex by name.
#[cfg_attr(not(feature = "hydrate"), allow(dead_code))]
fn is_go_ahead(heard: &str) -> bool {
    let h = heard.to_lowercase();
    ["go ahead", "do it", "send it", "send that", "make it happen", "get started", "juggernaut", "claude", "codex"].iter().any(|c| h.contains(c))
}

/// What reaches the AI: the owner's own words from the voice conversation.
#[cfg_attr(not(feature = "hydrate"), allow(dead_code))]
fn spoken_request(words: &str) -> String {
    format!("Spoken request (I said this aloud in a voice conversation; transcribed on this Mac, so allow for a misheard word): \"{}\"", words.trim())
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[cfg_attr(not(feature = "hydrate"), allow(dead_code))]
enum Mic {
    Idle,
    Opening,
    Listening,
    Transcribing,
    Speaking,
}

fn mic_label(m: Mic) -> &'static str {
    match m {
        Mic::Idle => "Speak instead of typing",
        Mic::Opening => "Opening the mic…",
        Mic::Listening => "Stop and turn into text",
        Mic::Transcribing => "Turning your words into text…",
        Mic::Speaking => "Stop reading aloud",
    }
}

fn clock(secs: f64) -> String {
    let s = secs.max(0.0) as u64;
    format!("{}:{:02}", s / 60, s % 60)
}

#[cfg(feature = "hydrate")]
fn focus_composer() {
    if let Some(el) = web_sys::window().and_then(|w| w.document()).and_then(|d| d.get_element_by_id("composer-input")) {
        use leptos::wasm_bindgen::JsCast;
        if let Ok(t) = el.dyn_into::<web_sys::HtmlElement>() {
            let _ = t.focus();
        }
    }
}

/// Read a finished reply aloud, unless the mic is in use (it never listens while
/// the app speaks; the next recording needs a fresh click).
fn read_aloud(reply: &Msg, mic: RwSignal<Mic>) {
    #[cfg(feature = "hydrate")]
    {
        // The chat page may have closed while the reply finished.
        if mic.try_get_untracked() != Some(Mic::Idle) || !crate::client::voice::can_speak() {
            return;
        }
        let waiting = reply.approvals.with_untracked(|a| a.len()) + reply.tools.with_untracked(|t| t.iter().filter(|t| t.name.starts_with("Needs your OK")).count());
        let words = spoken_reply(&reply.text.get_untracked(), waiting > 0);
        let _ = mic.try_set(Mic::Speaking);
        leptos::task::spawn_local(async move {
            // Haru (if talking) stays quiet while the result is read.
            crate::client::haru::mute(true);
            crate::client::voice::speak(&words).await;
            crate::client::haru::mute(false);
            crate::client::haru::tell(if waiting > 0 { "Juggernaught has that ready, it just needs my okay on screen." } else { "Juggernaught finished that one, it's on screen now." });
            if mic.try_get_untracked() == Some(Mic::Speaking) {
                let _ = mic.try_set(Mic::Idle);
            }
        });
    }
    #[cfg(not(feature = "hydrate"))]
    let _ = (reply, mic);
}

/// A reply as plain sentences for the system voice: no markdown, code or web
/// addresses, at most a minute or so, and the approval state said out loud.
#[cfg_attr(not(feature = "hydrate"), allow(dead_code))]
fn spoken_reply(markdown: &str, needs_approval: bool) -> String {
    const MAX: usize = 900;
    let mut out = String::new();
    let mut in_code = false;
    for line in markdown.lines() {
        let t = line.trim();
        if t.starts_with("```") {
            if !in_code {
                out.push_str(" The code is on screen. ");
            }
            in_code = !in_code;
            continue;
        }
        if in_code || t.is_empty() || t.chars().all(|c| matches!(c, '-' | '|' | ':' | ' ' | '*' | '_')) {
            out.push(' ');
            continue;
        }
        let t = t.trim_start_matches(|c: char| c == '#' || c == '>' || c.is_whitespace());
        let t = t.strip_prefix("- ").or_else(|| t.strip_prefix("* ")).unwrap_or(t);
        out.push_str(t);
        out.push_str(if t.ends_with(['.', '!', '?', ':']) { " " } else { ". " });
    }
    // Links: keep the words, drop the address; drop images and bare addresses.
    let mut plain = String::with_capacity(out.len());
    let mut rest = out.as_str();
    while let Some(i) = rest.find(['[', '!', 'h']) {
        let (head, tail) = rest.split_at(i);
        plain.push_str(head);
        if let Some(after) = tail.strip_prefix("![").and_then(|a| a.split_once("](")).and_then(|(_, b)| b.split_once(')')) {
            rest = after.1;
        } else if let Some((text, after)) = tail.strip_prefix('[').and_then(|a| a.split_once("](")).and_then(|(t, b)| b.split_once(')').map(|(_, r)| (t, r))) {
            plain.push_str(text);
            rest = after;
        } else if tail.starts_with("http://") || tail.starts_with("https://") {
            plain.push_str("a link");
            rest = tail.trim_start_matches(|c: char| !c.is_whitespace());
        } else {
            let mut chars = tail.chars();
            plain.extend(chars.next());
            rest = chars.as_str();
        }
    }
    plain.push_str(rest);
    let mut words: String = plain.chars().filter(|c| !matches!(c, '*' | '_' | '`' | '~' | '|')).collect::<String>().split_whitespace().collect::<Vec<_>>().join(" ");
    if words.chars().count() > MAX {
        let cut: String = words.chars().take(MAX).collect();
        let end = cut.rfind(['.', '!', '?']).map(|i| i + 1).unwrap_or(cut.len());
        words = format!("{} The rest is on screen.", cut[..end].trim());
    }
    if words.is_empty() {
        words = "The reply is on screen.".into();
    }
    if needs_approval {
        words.push_str(" Something is waiting for your OK in the chat before it runs.");
    }
    words
}

#[component]
fn Message(msg: Msg) -> impl IntoView {
    if msg.user {
        let images = (!msg.images.is_empty()).then(|| view! {
            <div class="message-images">
                {msg.images.into_iter().map(|image| {
                    let url = format!("/files/chat-image/{}", image.id);
                    let preview = url.clone();
                    let title = image.name.clone();
                    view! { <a href=url target="_blank" rel="noopener" data-lightbox="" data-title=title.clone() title=title>
                        <img src=preview alt=image.name loading="lazy"/>
                    </a> }
                }).collect_view()}
            </div>
        });
        return view! {
            <div class="msg user"><div class="bubble">{images}{move || msg.text.get()}</div></div>
        }.into_any();
    }
    let Msg { text, tools, live, streaming, assets, approvals, handoffs, .. } = msg;
    let waiting = move || streaming.get() && text.with(|t| t.is_empty()) && tools.with(|t| t.is_empty());
    view! {
        <div class="msg assistant" class:streaming=move || streaming.get()>
            <div class="body">
                <Show when=move || !tools.with(|t| t.is_empty())>
                    <ul class="tools">
                        <For each=move || { tools.get().into_iter().enumerate().collect::<Vec<_>>() } key=|(i, _)| *i let:item>
                            <li class="tool" class:err=item.1.is_error><span class="tool-name">{item.1.name.clone()}</span><span class="tool-sum">{item.1.summary.clone()}</span></li>
                        </For>
                    </ul>
                </Show>
                {move || live.get().map(|l| view! { <p class="live">{l}</p> })}
                <Show when=waiting fallback=move || view! { <div class="text md" inner_html=move || crate::markdown::render(&text.get())></div> }>
                    <span class="dots" role="img" aria-label="Working"><i></i><i></i><i></i></span>
                </Show>
                <Show when=move || !handoffs.with(|h| h.is_empty())>
                    <div class="chat-handoffs">
                        <For each=move || handoffs.get() key=|h| h.id.clone() let:h>
                            <HandoffCard item=h assets=assets/>
                        </For>
                    </div>
                </Show>
                <Show when=move || !approvals.with(|a| a.is_empty())>
                    <div class="chat-approvals">
                        <For each=move || approvals.get() key=|a| a.id.clone() let:a>
                            <ApprovalCard item=a/>
                        </For>
                    </div>
                </Show>
                <Show when=move || !assets.with(|a| a.is_empty())>
                    <div class="chat-assets">
                        <For each=move || assets.get() key=|a| a.id.clone() let:card>
                            <AssetTile card=card/>
                        </For>
                    </div>
                </Show>
            </div>
        </div>
    }
    .into_any()
}

/// One image request. With Codex signed in it's made automatically (the card waits
/// and fills itself in); otherwise, or if that fails, the owner makes it in ChatGPT
/// and drops it back here.
#[component]
fn HandoffCard(item: HandoffView, assets: RwSignal<Vec<AssetCard>>) -> impl IntoView {
    let added = use_context::<HandoffAdded>();
    let done = RwSignal::new(item.status == "done");
    let making = RwSignal::new(item.status == "making");
    let working = RwSignal::new(None::<&'static str>);
    let msg = RwSignal::new(item.note.clone().map(|n| format!("Couldn't make it automatically: {n}")));
    let over = RwSignal::new(false);
    let copied = RwSignal::new(false);
    let (id, title, prompt, url, api, codex) = (item.id.clone(), item.title.clone(), item.prompt.clone(), item.open_url.clone(), item.api_key_set, item.codex_ready);
    let refs = StoredValue::new(item.refs.clone());
    let finish = move |v: HandoffView| {
        working.set(None);
        making.set(false);
        if done.try_get_untracked() != Some(false) {
            return;
        }
        done.set(true);
        if let Some(a) = v.asset.clone() {
            let name = a.title.clone();
            let aid = a.id.clone();
            assets.update(|x| x.push(a));
            if let Some(HandoffAdded(s)) = added {
                s.set(Some(format!("The image from ChatGPT for “{name}” is ready. It's in Assets now (asset {aid}), and in this chat's folder as {}.", v.file.clone().unwrap_or_default())));
            }
        }
    };
    // While Codex works, check every few seconds until the image lands or it gives up.
    let watch = {
        let id = id.clone();
        move || {
            let id = id.clone();
            leptos::task::spawn_local(async move {
                let mut misses = 0;
                loop {
                    #[cfg(feature = "hydrate")]
                    crate::client::sleep_ms(3000).await;
                    match handoff_status(id.clone()).await {
                        Ok(v) if v.status == "making" => misses = 0,
                        Ok(v) if v.status == "done" => return finish(v),
                        Ok(v) => {
                            making.set(false);
                            msg.set(Some(format!("Couldn't make it automatically: {}", v.note.unwrap_or_else(|| "unknown error".into()))));
                            return;
                        }
                        Err(_) if misses < 20 => misses += 1,
                        Err(e) => {
                            making.set(false);
                            msg.set(Some(e.to_string().replace("error running server function: ", "")));
                            return;
                        }
                    }
                    // Done, or the card left the page (the owner moved on): stop watching.
                    if done.try_get_untracked() != Some(false) {
                        return;
                    }
                }
            });
        }
    };
    if making.get_untracked() {
        watch();
    }
    let take = {
        let id = id.clone();
        move |ev: leptos::wasm_bindgen::JsValue| {
            #[cfg(feature = "hydrate")]
            {
                match crate::client::image_in(&ev) {
                    Ok(Some(file)) => {
                        let id = id.clone();
                        working.set(Some("Adding your image…"));
                        msg.set(None);
                        leptos::task::spawn_local(async move {
                            match crate::client::upload_handoff(&id, &file).await {
                                Ok(v) => finish(v),
                                Err(e) => {
                                    working.set(None);
                                    msg.set(Some(e));
                                }
                            }
                        });
                    }
                    Ok(None) => msg.set(Some("That wasn't an image. Drop or paste the picture itself.".into())),
                    Err(_) => msg.set(Some("Your browser only passed the image's web address. In ChatGPT, right-click the image → Copy Image, then click here and paste (⌘V). Or download it and drop the file.".into())),
                }
            }
            #[cfg(not(feature = "hydrate"))]
            let _ = (ev, &id);
        }
    };
    let (t1, t2, t3) = (take.clone(), take.clone(), take);
    let prompt_copy = prompt.clone();
    let open_copy = prompt.clone();
    let use_api = {
        let id = id.clone();
        move |_| {
            let id = id.clone();
            working.set(Some("Making it with your API key…"));
            msg.set(None);
            leptos::task::spawn_local(async move {
                match handoff_use_api(id).await {
                    Ok(v) => finish(v),
                    Err(e) => {
                        working.set(None);
                        msg.set(Some(e.to_string().replace("error running server function: ", "")));
                    }
                }
            });
        }
    };
    let retry = {
        let id = id.clone();
        let watch = watch.clone();
        move |_| {
            let (id, watch) = (id.clone(), watch.clone());
            msg.set(None);
            leptos::task::spawn_local(async move {
                match handoff_retry_codex(id).await {
                    Ok(_) => {
                        making.set(true);
                        watch();
                    }
                    Err(e) => msg.set(Some(e.to_string().replace("error running server function: ", ""))),
                }
            });
        }
    };
    let input_id = format!("handoff-file-{id}");
    view! {
        <div class="handoff" class:done=move || done.get()>
            {move || {
                if done.get() {
                    return view! { <p class="handoff-done ok-line">"Added to Assets"</p> }.into_any();
                }
                if making.get() {
                    return view! {
                        <div class="handoff-head" role="status">
                            <span class="handoff-badge" aria-hidden="true">"GPT"</span>
                            <div>
                                <strong><span class="spinner"></span>{format!("Making “{title}” in your ChatGPT…")}</strong>
                                <p>"Usually under a minute. It shows up here and in Assets by itself; you can keep chatting or close this tab."</p>
                            </div>
                        </div>
                    }.into_any();
                }
                let (t1, t2, t3) = (t1.clone(), t2.clone(), t3.clone());
                let (open_copy, prompt_copy) = (open_copy.clone(), prompt_copy.clone());
                view! {
                    <div class="handoff-head">
                        <span class="handoff-badge" aria-hidden="true">"GPT"</span>
                        <div>
                            <strong>{format!("Make “{title}” in ChatGPT")}</strong>
                            <p>"1 · Open ChatGPT (the prompt is filled in and copied).  2 · Send it.  3 · Bring the image back here."</p>
                        </div>
                    </div>
                    <div class="row-actions">
                        {codex.then(|| view! { <button class="btn primary" type="button" on:click=retry.clone()>"Try again automatically"</button> })}
                        <a class=if codex { "btn ghost" } else { "btn primary" } href=url.clone() target="_blank" rel="noopener noreferrer" on:click=move |_| crate::client::copy(&open_copy)>"Open in ChatGPT ↗"</a>
                        <button class="btn ghost" type="button" on:click=move |_| { crate::client::copy(&prompt_copy); copied.set(true); }>{move || if copied.get() { "Copied" } else { "Copy prompt" }}</button>
                        {api.then(|| view! { <button class="btn ghost" type="button" disabled=move || working.get().is_some() on:click=use_api.clone()>"Use my API key"</button> })}
                    </div>
                    <details class="handoff-prompt"><summary>"See the prompt"</summary><p>{prompt.clone()}</p></details>
                    {(!refs.with_value(Vec::is_empty)).then(|| view! {
                        <div class="handoff-refs">
                            <p class="hint">"Attach these in ChatGPT too, in this order, so it matches your style:"</p>
                            <ul>
                                {refs.get_value().into_iter().enumerate().map(|(i, (t, u))| {
                                    let (label, tip, href) = (format!("{} · {t}", i + 1), format!("Download “{t}”"), u.clone());
                                    view! {
                                        <li><a href=href download="" rel="external" title=tip>
                                            <img src=u alt=t loading="lazy"/><span>{label}</span>
                                        </a></li>
                                    }
                                }).collect_view()}
                            </ul>
                        </div>
                    })}
                    <label class="dropzone" class:over=move || over.get() for=input_id.clone() tabindex="0"
                        on:dragover=move |ev: leptos::ev::DragEvent| { ev.prevent_default(); over.set(true); }
                        on:dragleave=move |_| over.set(false)
                        on:drop=move |ev: leptos::ev::DragEvent| { ev.prevent_default(); over.set(false); t1(leptos::wasm_bindgen::JsValue::from(ev)); }
                        on:paste=move |ev: leptos::ev::ClipboardEvent| { ev.prevent_default(); t2(leptos::wasm_bindgen::JsValue::from(ev)); }>
                        {move || match working.get() {
                            Some(w) => view! { <span><span class="spinner"></span>{w}</span> }.into_any(),
                            None => view! { <span><strong>"Drop the image here"</strong>" or click to choose it · paste with ⌘V"</span> }.into_any(),
                        }}
                    </label>
                    <input id=input_id.clone() class="sr-only" type="file" accept="image/png,image/jpeg,image/webp,image/gif" on:change=move |ev: leptos::ev::Event| t3(leptos::wasm_bindgen::JsValue::from(ev))/>
                }.into_any()
            }}
            {move || msg.get().filter(|_| !done.get()).map(|m| view! { <p class="hint err" role="alert">{m}</p> })}
        </div>
    }
}

fn greeting() -> &'static str {
    #[cfg(feature = "hydrate")]
    {
        let h = js_sys::Date::new_0().get_hours();
        return match h {
            5..=11 => "Good morning.",
            12..=17 => "Good afternoon.",
            _ => "Good evening.",
        };
    }
    #[allow(unreachable_code)]
    "Welcome back."
}

/// The empty chat's row of things Juggernaught makes. They idle; as the owner types,
/// the one their words point at steps forward. Clicking one starts that request.
#[component]
fn Parade(draft: RwSignal<String>) -> impl IntoView {
    const KINDS: [(&str, &str, &str); 9] = [
        ("logo", "Logos", "Make me a logo"),
        ("card", "Cards", "Design a business card"),
        ("mail", "Signatures", "Make my email signature"),
        ("social", "Posts", "Make a social post for Instagram"),
        ("website", "Website", "Build my website"),
        ("image", "Images", "Make an image for my homepage"),
        ("iconset", "Icons", "Make an icon set for my services"),
        ("doc", "Flyers", "Make a one-page flyer"),
        ("video", "Videos", "Make a short video"),
    ];
    let guess = move || draft.with(|d| if d.trim().len() < 3 { "" } else { crate::icons::icon_for_words(d) });
    view! {
        <div class="parade" class:guessing=move || { let g = guess(); !g.is_empty() && g != "sparkle" }>
            {KINDS.into_iter().enumerate().map(|(i, (icon, label, ask))| view! {
                <button type="button" class="parade-item" class:lit=move || guess() == icon style=format!("--i:{i}")
                    aria-label=format!("{label}: {ask}") on:click=move |_| {
                        draft.set(ask.to_string());
                        #[cfg(feature = "hydrate")]
                        if let Some(el) = web_sys::window().and_then(|w| w.document()).and_then(|d| d.get_element_by_id("composer-input")) {
                            use leptos::wasm_bindgen::JsCast;
                            if let Ok(t) = el.dyn_into::<web_sys::HtmlElement>() { let _ = t.focus(); }
                        }
                    }>
                    <crate::icons::Icon name=icon size=44 stroke=1.5/>
                    <span>{label}</span>
                </button>
            }).collect_view()}
        </div>
    }
}

#[cfg(test)]
mod haru_tests {
    use super::*;

    #[test]
    fn go_ahead_cues_and_the_request_sent() {
        for said in ["OK, go ahead", "do it", "send that to Claude", "Juggernaut, make it happen"] {
            assert!(is_go_ahead(said), "{said}");
        }
        for said in ["make it bright green", "who is it for", "I'll think about it"] {
            assert!(!is_go_ahead(said), "{said}");
        }
        let r = spoken_request("  a flyer for Saturday go ahead ");
        assert!(r.contains("\"a flyer for Saturday go ahead\"") && r.contains("transcribed on this Mac"));
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn replies_are_read_as_plain_sentences() {
        let md = "## Done\n\nI made **three** posters. See [the board](/assets?x=1) or https://example.com/x.\n\n```html\n<b>hi</b>\n```\n- one\n- two";
        let s = spoken_reply(md, false);
        assert_eq!(s, "Done. I made three posters. See the board or a link The code is on screen. one. two.");
        assert!(spoken_reply("", false).contains("on screen"));
        assert!(spoken_reply("Published!", true).ends_with("waiting for your OK in the chat before it runs."));
        let long = "This is a sentence. ".repeat(100);
        let cut = spoken_reply(&long, false);
        assert!(cut.chars().count() < 960 && cut.ends_with("The rest is on screen."), "{cut}");
    }

    #[test]
    fn clock_reads_minutes() {
        assert_eq!(clock(0.4), "0:00");
        assert_eq!(clock(75.9), "1:15");
    }
}
