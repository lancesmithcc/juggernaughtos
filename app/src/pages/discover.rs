//! Brand discovery: a quick interview on levers, cards and tappable answers (the
//! opening questions are fixed; the rest are written by the AI for this business),
//! then five logo directions with the reasons they fit, feedback rounds, and one
//! click to make a direction the brand.

use crate::api::{
    get_providers, accept_discovery, discovery_feedback, discovery_questions, discovery_start_info, draw_discovery_marks, get_discovery, rate, start_discovery, DirectionView, DiscoveryAnswers,
    DiscoveryView, MarkView, RefView, StepView,
};
use crate::icons::Icon;
use crate::sfx::{self, Sfx};
use leptos::prelude::*;
use leptos_router::hooks::use_query_map;
use std::collections::BTreeMap;
use std::time::Duration;

fn clean(e: ServerFnError) -> String {
    e.to_string().replace("error running server function: ", "")
}

fn icon_name(s: &str) -> &'static str {
    // Icon names come from the server's step data; map onto the static set.
    const KNOWN: [&str; 30] = [
        "chat", "assets", "website", "brand", "security", "settings", "golive", "logo", "card", "mail", "social", "video", "image", "doc", "page", "grid", "sparkle", "check",
        "stamp", "globe", "key", "lock", "phone", "warning", "bolt", "eye", "inbox", "wrench", "server", "send",
    ];
    KNOWN.iter().find(|k| **k == s).copied().unwrap_or("sparkle")
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum Phase {
    /// No AI connected yet: connect it first (questions, strategy and logos use it).
    Connect,
    Intro,
    Step(usize),
    /// The AI is writing the tailored questions.
    Thinking,
    Avoid,
    /// Optional: images they like or want to emulate, with notes.
    References,
    Making,
    Reveal,
    Done,
}

#[component]
pub fn DiscoverPage() -> impl IntoView {
    let info = Resource::new(|| (), |_| discovery_start_info());
    let query = use_query_map();
    let rebrand = query.with_untracked(|q| q.get("new").is_some());
    // A logo tweak (from chat or the Brand page): five new takes on the current logo.
    if let Some(ask) = query.with_untracked(|q| q.get("tweak")) {
        return view! {
            <div class="discover">
                <crate::app::ThemeSwitch allowed=true/>
                <TweakRound request=ask/>
            </div>
        }
        .into_any();
    }
    view! {
        <div class="discover">
            // Before a brand exists, light or dark is the owner's choice.
            <crate::app::ThemeSwitch allowed=true/>
            <Suspense fallback=|| view! { <div class="disc-loading"><span class="dots" aria-label="Loading"><i></i><i></i><i></i></span></div> }>
                {move || Suspend::new(async move {
                    match info.await {
                        Ok((_, _, _, _, true)) if !rebrand => view! {
                            <div class="disc-card disc-intro">
                                <p class="disc-eyebrow">"Your brand is set"</p>
                                <h1 class="disc-title">"You already have a brand"</h1>
                                <p class="disc-lede">"Tweak the logo, colours or type any time from your Brand page or in chat. A Full Re-Brand starts over with a new interview, new logos, colours and type."</p>
                                <div class="disc-actions">
                                    <a class="btn ghost" href="/discover?new=1" rel="external">"Full Re-Brand"</a>
                                    <a class="btn primary" href="/brand">"Back to my brand"</a>
                                </div>
                            </div>
                        }.into_any(),
                        Ok((steps, name, what, latest, _)) => view! { <Discovery steps=steps name=name what=what latest=latest/> }.into_any(),
                        Err(e) => view! {
                            <div class="disc-card disc-intro">
                                <h1 class="disc-title">"Sign in to discover your brand"</h1>
                                <p class="disc-lede">{clean(e)}</p>
                                <a class="btn primary" href="/login">"Sign in"</a>
                            </div>
                        }.into_any(),
                    }
                })}
            </Suspense>
        </div>
    }
    .into_any()
}

/// Five new takes on the current logo, in the same deck as discovery.
#[component]
fn TweakRound(request: String) -> impl IntoView {
    let ask = RwSignal::new(request.clone());
    let disc = RwSignal::new(None::<DiscoveryView>);
    let phase = RwSignal::new(if request.trim().is_empty() { Phase::Intro } else { Phase::Making });
    let error = RwSignal::new(None::<String>);
    let start = move || {
        error.set(None);
        phase.set(Phase::Making);
        sfx::play(Sfx::Next);
        let r = ask.get_untracked();
        leptos::task::spawn_local(async move {
            match crate::api::start_logo_tweak(r).await {
                Ok(d) => {
                    disc.set(Some(d));
                    sfx::play(Sfx::Reveal);
                    phase.set(Phase::Reveal);
                }
                Err(e) => {
                    error.set(Some(clean(e)));
                    phase.set(Phase::Intro);
                }
            }
        });
    };
    if !request.trim().is_empty() {
        Effect::new(move |prev: Option<()>| {
            if prev.is_none() {
                start();
            }
        });
    }
    view! {
        <div class="disc-shell" class:revealed=move || matches!(phase.get(), Phase::Reveal | Phase::Done)>
            <header class="disc-top">
                <a class="disc-back" href="/brand"><Icon name="back" size=16/>"Back to my brand"</a>
            </header>
            {move || match phase.get() {
                Phase::Making => view! {
                    <section class="disc-card disc-making" role="status" aria-live="polite">
                        <div class="press" aria-hidden="true"><i></i><i></i><i></i><i></i><i></i></div>
                        <h1 class="disc-title">"Sketching five new takes…"</h1>
                        <p class="disc-lede">"GPT Image draws each one from your current logo and your note. They land in the deck as they finish."</p>
                    </section>
                }.into_any(),
                Phase::Reveal => view! { <Reveal disc=disc phase=phase/> }.into_any(),
                Phase::Done => view! { <Done disc=disc/> }.into_any(),
                _ => view! {
                    <section class="disc-card disc-intro" aria-labelledby="tw-h">
                        <p class="disc-eyebrow">"Tweak the logo"</p>
                        <h1 id="tw-h" class="disc-title">"What should change?"</h1>
                        <p class="disc-lede">"Five new takes on your current logo, drawn by GPT Image. Swipe through them and keep the one you like, or keep what you have."</p>
                        <div class="fields">
                            <label>"Your note"
                                <textarea rows="2" maxlength="300" placeholder="Bolder letters, less detail in the crock, more green"
                                    prop:value=move || ask.get() on:input=move |ev| ask.set(event_target_value(&ev))></textarea>
                            </label>
                        </div>
                        {move || error.get().map(|e| view! { <p class="error" role="alert">{e}</p> })}
                        <div class="disc-actions">
                            <a class="btn ghost" href="/brand">"Keep my logo"</a>
                            <button type="button" class="btn primary" on:click=move |_| start()>"Show me five"<Icon name="sparkle" size=16/></button>
                        </div>
                    </section>
                }.into_any(),
            }}
        </div>
    }
}

#[component]
fn SoundToggle() -> impl IntoView {
    let on = RwSignal::new(true);
    Effect::new(move |_| on.set(sfx::enabled()));
    view! {
        <button type="button" class="disc-sound" aria-pressed=move || on.get().to_string()
            title=move || if on.get() { "Sound on (click to mute)" } else { "Sound off (click to unmute)" }
            on:click=move |_| { let v = !on.get_untracked(); sfx::set_enabled(v); on.set(v); if v { sfx::play(Sfx::Coin); } }>
            <span class="sr-only">"Sound effects"</span>
            <svg viewBox="0 0 24 24" width="18" height="18" aria-hidden="true" fill="none" stroke="currentColor" stroke-width="2" stroke-linecap="square">
                <path d="M4 9h4l5-4v14l-5-4H4z"/>
                {move || if on.get() { view! { <path d="M16.5 8.5a5 5 0 0 1 0 7M19 6a8.5 8.5 0 0 1 0 12"/> }.into_any() } else { view! { <path d="M16 9l6 6M22 9l-6 6"/> }.into_any() }}
            </svg>
        </button>
    }
}

#[component]
fn Discovery(steps: Vec<StepView>, name: String, what: String, latest: Option<String>) -> impl IntoView {
    let query = use_query_map();
    let fresh = query.with_untracked(|q| q.get("new").is_some());
    // Opening questions first; the rest arrive once the AI has read them.
    let seed_len = steps.len();
    let steps = RwSignal::new(steps);
    let tailored = RwSignal::new(false);
    let interview = RwSignal::new(None::<String>);
    let source = RwSignal::new(String::new());
    let phase = RwSignal::new(Phase::Intro);
    let name = RwSignal::new(name);
    let what = RwSignal::new(what);
    let location = RwSignal::new(String::new());
    let folder = RwSignal::new(String::new());
    let avoid = RwSignal::new(String::new());
    let refs = RwSignal::new(Vec::<RefView>::new());
    let refs_note = RwSignal::new(String::new());
    let levers = RwSignal::new(BTreeMap::<String, i8>::new());
    let picks = RwSignal::new(BTreeMap::<String, String>::new());
    let texts = RwSignal::new(BTreeMap::<String, String>::new());
    let disc = RwSignal::new(None::<DiscoveryView>);
    let error = RwSignal::new(None::<String>);
    let resume = StoredValue::new(latest.filter(|_| !fresh));
    // Until the tailored questions exist, the lights promise about seven more.
    let total = move || steps.with(|s| s.len()) + if tailored.get() { 0 } else { 7 };

    let go = move |p: Phase, s: Sfx| {
        sfx::play(s);
        error.set(None);
        phase.set(p);
    };
    let answers = move || DiscoveryAnswers {
        name: name.get_untracked(),
        what: what.get_untracked(),
        levers: levers.get_untracked().into_iter().collect(),
        picks: picks.get_untracked().into_iter().collect(),
        text: texts.get_untracked().into_iter().filter(|(_, v)| !v.trim().is_empty()).collect(),
        avoid: avoid.get_untracked(),
        refs: refs.get_untracked().into_iter().map(|r| (r.id, r.note)).collect(),
        refs_note: refs_note.get_untracked(),
        location: location.get_untracked(),
    };
    let write_questions = move || {
        go(Phase::Thinking, Sfx::Next);
        let a = answers();
        leptos::task::spawn_local(async move {
            match discovery_questions(a).await {
                Ok((id, more, src)) => {
                    interview.set(Some(id));
                    source.set(src);
                    steps.update(|s| {
                        s.truncate(seed_len);
                        s.extend(more);
                    });
                    tailored.set(true);
                    go(Phase::Step(seed_len), Sfx::Coin);
                }
                Err(e) => {
                    error.set(Some(clean(e)));
                    phase.set(Phase::Step(seed_len - 1));
                }
            }
        });
    };
    let forward = move |i: usize| {
        let n = steps.with_untracked(|s| s.len());
        if i + 1 < n {
            go(Phase::Step(i + 1), Sfx::Next);
        } else if !tailored.get_untracked() {
            write_questions();
        } else {
            go(Phase::Avoid, Sfx::Next);
        }
    };
    let back = move |i: usize| go(if i == 0 { Phase::Intro } else { Phase::Step(i - 1) }, Sfx::Back);

    // Step one is connecting the owner's AI: it writes the questions for this
    // business, the strategy and the colours, and draws the logos.
    Effect::new(move |_| {
        leptos::task::spawn_local(async move {
            if let Ok(p) = get_providers().await {
                if !p.ready && phase.try_get_untracked() == Some(Phase::Intro) {
                    phase.set(Phase::Connect);
                }
            }
        });
    });
    let checking = RwSignal::new(false);
    let connected = move || {
        checking.set(true);
        error.set(None);
        leptos::task::spawn_local(async move {
            let r = get_providers().await;
            checking.set(false);
            match r {
                Ok(p) if p.ready => go(Phase::Intro, Sfx::Coin),
                Ok(p) => error.set(Some(format!("Not connected yet: {}. Pick one above and press Save and test.", p.status))),
                Err(e) => error.set(Some(clean(e))),
            }
        });
    };

    let submit = move || {
        go(Phase::Making, Sfx::Next);
        let (iid, a) = (interview.get_untracked(), answers());
        leptos::task::spawn_local(async move {
            match start_discovery(iid, a).await {
                Ok(d) => {
                    disc.set(Some(d));
                    go(Phase::Reveal, Sfx::Reveal);
                }
                Err(e) => {
                    error.set(Some(clean(e)));
                    phase.set(Phase::References);
                }
            }
        });
    };
    let open_latest = move || {
        let Some(id) = resume.get_value() else { return };
        go(Phase::Making, Sfx::Next);
        leptos::task::spawn_local(async move {
            match get_discovery(id).await {
                Ok(d) => {
                    disc.set(Some(d));
                    go(Phase::Reveal, Sfx::Reveal);
                }
                Err(e) => {
                    error.set(Some(clean(e)));
                    phase.set(Phase::Intro);
                }
            }
        });
    };

    // Enter = next, Escape = back, on the interview screens (text boxes handle their own).
    let on_key = move |ev: leptos::ev::KeyboardEvent| {
        let tag = ev.target().and_then(|t| leptos::wasm_bindgen::JsCast::dyn_into::<leptos::web_sys::Element>(t).ok()).map(|e| e.tag_name()).unwrap_or_default();
        if tag == "TEXTAREA" || tag == "INPUT" || tag == "BUTTON" {
            return;
        }
        match (ev.key().as_str(), phase.get_untracked()) {
            ("Enter", Phase::Step(i)) => forward(i),
            ("Escape", Phase::Step(i)) => back(i),
            _ => {}
        }
    };

    view! {
        <div class="disc-shell" on:keydown=on_key class:revealed=move || matches!(phase.get(), Phase::Reveal | Phase::Done)>
            <header class="disc-top">
                <a class="disc-exit" href="/brand" aria-label="Back to the workspace"><img src="/juggernaught.svg" alt="" width="28" height="28"/></a>
                <ol class="disc-lights" aria-label="Progress">
                    {move || (0..total()).map(|i| view! {
                        <li class:lit=move || match phase.get() { Phase::Step(n) => n > i, Phase::Intro | Phase::Connect => false, Phase::Thinking => { i < seed_len }, _ => true }
                            class:now=move || phase.get() == Phase::Step(i)
                            class:tbd=move || { !tailored.get() && i >= seed_len }></li>
                    }).collect_view()}
                </ol>
                <SoundToggle/>
            </header>

            {move || match phase.get() {
                Phase::Connect => view! {
                    <section class="disc-card disc-intro disc-connect" aria-labelledby="disc-h">
                        <p class="disc-eyebrow">"Step 1 · Connect your AI"</p>
                        <h1 id="disc-h" class="disc-title">"First, connect your AI"</h1>
                        <p class="disc-lede">"Juggernaught runs on your own AI subscription. It writes the questions for your business, turns your answers into a strategy, picks colours that suit your customers and draws your logos. Choose one and press Save and test."</p>
                        <crate::pages::panels::Intelligence/>
                        <p class="hint">"Logos are drawn with GPT Image through your ChatGPT plan. Sign Codex in once (Settings › Image generation) and they're drawn automatically."</p>
                        {move || error.get().map(|e| view! { <p class="error" role="alert">{e}</p> })}
                        <div class="disc-actions">
                            <button type="button" class="btn ghost" on:click=move |_| go(Phase::Intro, Sfx::Next)>"Skip for now"</button>
                            <button type="button" class="btn primary disc-go" disabled=move || checking.get() on:click=move |_| connected()>
                                {move || if checking.get() { "Checking…" } else { "Continue" }}<Icon name="next" size=16/>
                            </button>
                        </div>
                    </section>
                }.into_any(),
                Phase::Intro => view! {
                    <section class="disc-card disc-intro" aria-labelledby="disc-h">
                        <p class="disc-eyebrow">"Brand discovery · about 2 minutes"</p>
                        <h1 id="disc-h" class="disc-title">"Let's find your brand"</h1>
                        <p class="disc-lede">"First, who you serve and who you're up against. Then a handful of questions written for your business alone. Then five logo directions to react to."</p>
                        <div class="fields">
                            <label>"Business name"
                                <input placeholder="Acme Bakery" prop:value=move || name.get() on:input=move |ev| name.set(event_target_value(&ev))/>
                            </label>
                            <label>"What do you do, in a sentence?"
                                <textarea rows="2" placeholder="Small-batch sourdough and pastries, baked every morning downtown."
                                    prop:value=move || what.get() on:input=move |ev| what.set(event_target_value(&ev))></textarea>
                            </label>
                            <label>"Where are you based?"
                                <input placeholder="Victoria, BC · or online, across Canada" maxlength="120" autocomplete="address-level2"
                                    prop:value=move || location.get() on:input=move |ev| location.set(event_target_value(&ev))/>
                                <span class="hint">"We look up your competitors there, so your brand stands apart from them."</span>
                            </label>
                            <WorkingFolder business=Signal::derive(move || name.get()) path=folder autosave=true/>
                        </div>
                        {move || error.get().map(|e| view! { <p class="error" role="alert">{e}</p> })}
                        <div class="disc-actions">
                            {resume.get_value().is_some().then(|| view! {
                                <button type="button" class="btn ghost" on:click=move |_| open_latest()>"Back to my last directions"</button>
                            })}
                            <button type="button" class="btn primary disc-go" disabled=move || name.with(|n| n.trim().is_empty())
                                on:click=move |_| {
                                    // The folder shown is the one used (saved even if never edited).
                                    let f = folder.get_untracked();
                                    if !f.trim().is_empty() {
                                        leptos::task::spawn_local(async move { let _ = crate::api::set_working_folder(f).await; });
                                    }
                                    go(Phase::Step(0), Sfx::Next)
                                }>"Start"<Icon name="next" size=16/></button>
                        </div>
                    </section>
                }.into_any(),
                Phase::Step(i) => {
                    let Some(step) = steps.with_untracked(|s| s.get(i).cloned()) else { return ().into_any() };
                    let n = format!("{:02} / {:02}", i + 1, total());
                    let written = i >= seed_len && source.get_untracked() == "ai";
                    let answered = {
                        let id = step.id.clone();
                        let kind = step.kind.clone();
                        move || match kind.as_str() {
                            "pick" => picks.with(|m| m.contains_key(&id)),
                            "text" => texts.with(|m| m.get(&id).is_some_and(|t| !t.trim().is_empty())),
                            _ => true,
                        }
                    };
                    let why = step.why.clone();
                    view! {
                        <section class="disc-card disc-step" class:tailored=written aria-labelledby="disc-q">
                            <p class="disc-eyebrow">{n}{written.then(|| view! { <span class="disc-tailor"><Icon name="sparkle" size=12/>{move || format!("Written for {}", name.get())}</span> })}</p>
                            <h1 id="disc-q" class="disc-title">{step.ask.clone()}</h1>
                            {match step.kind.as_str() {
                                "lever" => view! { <Lever step=step.clone() levers=levers/> }.into_any(),
                                "text" => view! { <Say step=step.clone() texts=texts on_next=Callback::new(move |_| forward(i))/> }.into_any(),
                                _ => view! { <Picks step=step.clone() picks=picks on_pick=Callback::new(move |_| {
                                    set_timeout(move || if phase.try_get_untracked() == Some(Phase::Step(i)) { forward(i) }, Duration::from_millis(380));
                                })/> }.into_any(),
                            }}
                            {(!why.is_empty()).then(|| view! { <p class="disc-why"><span aria-hidden="true">"↳"</span>{why.clone()}</p> })}
                            {move || error.get().map(|e| view! { <p class="error" role="alert">{e}</p> })}
                            <div class="disc-actions">
                                <button type="button" class="btn ghost" on:click=move |_| back(i)><Icon name="back" size=16/>"Back"</button>
                                <button type="button" class="btn primary disc-go" on:click=move |_| forward(i)>
                                    {move || if answered() { "Next" } else { "Skip" }}<Icon name="next" size=16/>
                                </button>
                            </div>
                        </section>
                    }.into_any()
                }
                Phase::Thinking => view! {
                    <section class="disc-card disc-making disc-thinking" role="status" aria-live="polite">
                        <div class="quill" aria-hidden="true"><i></i><i></i><i></i><i></i><i></i><i></i></div>
                        <h1 class="disc-title">{move || format!("Writing questions for {}…", name.get())}</h1>
                        <p class="disc-lede ticker" aria-hidden="true">
                            <span style="--k:0">"Reading your answers"</span>
                            <span style="--k:1">"Picturing your best customer"</span>
                            <span style="--k:2">"Sizing up the alternative"</span>
                            <span style="--k:3">"Finding what only you can answer"</span>
                        </p>
                        <p class="sr-only">"Writing the rest of the interview for your business. This takes a few seconds."</p>
                    </section>
                }.into_any(),
                Phase::Avoid => view! {
                    <section class="disc-card disc-step" aria-labelledby="disc-q">
                        <p class="disc-eyebrow">"Almost done · optional"</p>
                        <h1 id="disc-q" class="disc-title">"Anything we should stay away from?"</h1>
                        <div class="fields">
                            <label>"Colours, symbols, styles you don't want"
                                <input placeholder="No mountains, nothing pink" prop:value=move || avoid.get() on:input=move |ev| avoid.set(event_target_value(&ev))/>
                            </label>
                        </div>
                        {move || error.get().map(|e| view! { <p class="error" role="alert">{e}</p> })}
                        <div class="disc-actions">
                            <button type="button" class="btn ghost" on:click=move |_| go(Phase::Step(steps.with_untracked(|s| s.len()) - 1), Sfx::Back)><Icon name="back" size=16/>"Back"</button>
                            <button type="button" class="btn primary" on:click=move |_| go(Phase::References, Sfx::Next)>"Next"<Icon name="next" size=16/></button>
                        </div>
                    </section>
                }.into_any(),
                Phase::References => view! {
                    <References interview=interview refs=refs note=refs_note error=error
                        on_back=Callback::new(move |_| go(Phase::Avoid, Sfx::Back)) on_go=Callback::new(move |_| submit())/>
                }.into_any(),
                Phase::Making => view! {
                    <section class="disc-card disc-making" role="status" aria-live="polite">
                        <div class="press" aria-hidden="true"><i></i><i></i><i></i><i></i><i></i></div>
                        <h1 class="disc-title">"Inking five directions…"</h1>
                        <p class="disc-lede ticker" aria-hidden="true">
                            <span style="--k:0">"Writing your positioning"</span>
                            <span style="--k:1">"Finding five ideas for the mark"</span>
                            <span style="--k:2">"Setting type, mixing colours"</span>
                            <span style="--k:3">"Drawing logos"</span>
                        </p>
                        <p class="sr-only">"Making five directions from your answers. This takes up to a minute."</p>
                    </section>
                }.into_any(),
                Phase::Reveal => view! { <Reveal disc=disc phase=phase/> }.into_any(),
                Phase::Done => view! { <Done disc=disc/> }.into_any(),
            }}
        </div>
    }
}

/// Byte range of `chip` inside `text`, ignoring ASCII case (lengths match, so the
/// range is valid in the original).
fn chip_at(text: &str, chip: &str) -> Option<(usize, usize)> {
    let c = chip.trim();
    if c.is_empty() {
        return None;
    }
    let i = text.to_ascii_lowercase().find(&c.to_ascii_lowercase())?;
    Some((i, i + c.len()))
}

/// A few words in their own voice, with example answers to tap. Tapping a chip
/// adds it to the answer (or takes it out again), so the box is the one truth.
#[component]
fn Say(step: StepView, texts: RwSignal<BTreeMap<String, String>>, on_next: Callback<()>) -> impl IntoView {
    let id = StoredValue::new(step.id.clone());
    let value = move || texts.with(|m| m.get(&id.get_value()).cloned().unwrap_or_default());
    let set = move |v: String| texts.update(|m| {
        m.insert(id.get_value(), v);
    });
    // Chips may contain commas ("Saved my commute, again"): match them whole.
    let has = move |chip: &str| chip_at(&value(), chip).is_some();
    let toggle = move |chip: String| {
        let cur = value();
        let next = match chip_at(&cur, &chip) {
            Some((a, b)) => {
                sfx::play(Sfx::Back);
                // Take one neighbouring separator with it.
                let (head, tail) = (&cur[..a], &cur[b..]);
                let (head, tail) = match tail.strip_prefix("; ").or_else(|| tail.strip_prefix(", ")) {
                    Some(t) => (head, t),
                    None => (head.trim_end().trim_end_matches([',', ';']), tail),
                };
                format!("{head}{tail}").trim().trim_matches([',', ';']).trim().to_string()
            }
            None => {
                sfx::play(Sfx::Coin);
                let base = cur.trim().trim_end_matches([',', ';']).trim_end();
                if base.is_empty() { chip } else { format!("{base}; {chip}") }
            }
        };
        set(next);
    };
    view! {
        <div class="say">
            {(!step.hint.is_empty()).then(|| view! { <p class="disc-lede say-hint">{step.hint.clone()}</p> })}
            {(!step.chips.is_empty()).then(|| view! {
                <div class="say-chips" role="group" aria-label="Example answers">
                    {step.chips.iter().cloned().enumerate().map(|(i, c)| {
                        let c2 = c.clone();
                        let c3 = c.clone();
                        view! {
                            <button type="button" class="say-chip" style=format!("--i:{i}") class:on=move || has(&c2) aria-pressed=move || has(&c3).to_string()
                                on:click=move |_| toggle(c.clone())>{c.clone()}</button>
                        }
                    }).collect_view()}
                </div>
            })}
            <label class="say-box">
                <span class="sr-only">{step.ask.clone()}</span>
                <textarea rows="2" placeholder=if step.placeholder.is_empty() { "In your own words".to_string() } else { step.placeholder.clone() }
                    prop:value=value on:input=move |ev| set(event_target_value(&ev))
                    on:keydown=move |ev: leptos::ev::KeyboardEvent| if ev.key() == "Enter" && !ev.shift_key() { ev.prevent_default(); on_next.run(()) }></textarea>
            </label>
        </div>
    }
}

/// A lever between two poles: drag it, click a pole, or use the arrow keys.
#[component]
fn Lever(step: StepView, levers: RwSignal<BTreeMap<String, i8>>) -> impl IntoView {
    let id = StoredValue::new(step.id.clone());
    let value = move || levers.with(|m| m.get(&id.get_value()).copied().unwrap_or(0));
    let dragging = RwSignal::new(false);
    let track = NodeRef::<leptos::html::Div>::new();
    let set = move |v: i8| {
        let v = v.clamp(-2, 2);
        if v != value() {
            sfx::play(if v.abs() == 2 { Sfx::Clunk } else { Sfx::Tick });
            levers.update(|m| {
                m.insert(id.get_value(), v);
            });
        }
    };
    let from_x = move |x: f64| {
        #[cfg(not(feature = "hydrate"))]
        let _ = x;
        #[cfg(feature = "hydrate")]
        if let Some(el) = track.get_untracked() {
            let r = el.get_bounding_client_rect();
            // The track is inset 20px each side (the knob's half-width).
            let f = ((x - r.left() - 20.0) / (r.width() - 40.0).max(1.0)).clamp(0.0, 1.0);
            set(((f * 4.0).round() as i8) - 2);
        }
    };
    let words = ["all the way", "leaning", "right in the middle", "leaning", "all the way"];
    let (l, r) = (step.left.clone(), step.right.clone());
    let valuetext = move || {
        let v = value();
        match v {
            0 => words[2].to_string(),
            v if v < 0 => format!("{} {}", words[(v + 2) as usize], l),
            v => format!("{} {}", words[(v + 2) as usize], r),
        }
    };
    let lean = move |side: i8| (value() * side).max(0) as f32 / 2.0;
    // One line under the track says what the side you're leaning toward means.
    let (lh, rh, l2, r2) = (step.left_hint.clone(), step.right_hint.clone(), step.left.clone(), step.right.clone());
    let hint = move || match value() {
        0 => view! { <span>"Right in the middle"</span> }.into_any(),
        v if v < 0 => view! { <span><b>{l2.clone()}</b>{if lh.is_empty() { String::new() } else { format!(": {lh}") }}</span> }.into_any(),
        _ => view! { <span><b>{r2.clone()}</b>{if rh.is_empty() { String::new() } else { format!(": {rh}") }}</span> }.into_any(),
    };
    view! {
        <div class="lever-stage" style=move || format!("--t:{};--lean-l:{};--lean-r:{}", value(), lean(-1), lean(1))>
            <button type="button" class="pole left" class:on=move || { value() < 0 } on:click=move |_| set(if value() <= -1 { -2 } else { value() - 1 })>
                <strong>{step.left.clone()}</strong>
            </button>
            <button type="button" class="pole right" class:on=move || { value() > 0 } on:click=move |_| set(if value() >= 1 { 2 } else { value() + 1 })>
                <strong>{step.right.clone()}</strong>
            </button>
            <div class="lever" node_ref=track role="slider" tabindex="0" aria-label=step.ask.clone()
                aria-valuemin="-2" aria-valuemax="2" aria-valuenow=move || value().to_string() aria-valuetext=valuetext
                class:drag=move || dragging.get()
                on:keydown=move |ev| match ev.key().as_str() {
                    "ArrowLeft" | "ArrowDown" => { ev.prevent_default(); set(value() - 1) }
                    "ArrowRight" | "ArrowUp" => { ev.prevent_default(); set(value() + 1) }
                    "Home" => set(-2),
                    "End" => set(2),
                    _ => {}
                }
                on:pointerdown=move |ev| {
                    dragging.set(true);
                    #[cfg(feature = "hydrate")]
                    if let Some(el) = track.get_untracked() { let _ = el.set_pointer_capture(ev.pointer_id()); }
                    from_x(ev.client_x() as f64);
                }
                on:pointermove=move |ev| if dragging.get_untracked() { from_x(ev.client_x() as f64) }
                on:pointerup=move |_| dragging.set(false)
                on:pointercancel=move |_| dragging.set(false)>
                <div class="lever-slot" aria-hidden="true">
                    {(-2..=2).map(|n: i8| view! { <i class:on=move || value() == n></i> }).collect_view()}
                </div>
                <span class="lever-knob" aria-hidden="true"></span>
            </div>
            <p class="lever-hint" aria-hidden="true">{hint}</p>
        </div>
    }
}

#[component]
fn Picks(step: StepView, picks: RwSignal<BTreeMap<String, String>>, on_pick: Callback<()>) -> impl IntoView {
    let id = StoredValue::new(step.id.clone());
    let n = step.options.len();
    view! {
        <div class="pick-grid" class:four={n >= 4} role="radiogroup" aria-label=step.ask.clone()>
            {step.options.into_iter().enumerate().map(|(i, (key, label, hint, icon))| {
                let k = StoredValue::new(key);
                let on = move || picks.with(|m| m.get(&id.get_value()) == Some(&k.get_value()));
                view! {
                    <button type="button" class="pick" role="radio" aria-checked=move || on().to_string() class:on=on style=format!("--i:{i}")
                        on:click=move |_| {
                            sfx::play(Sfx::Coin);
                            picks.update(|m| { m.insert(id.get_value(), k.get_value()); });
                            on_pick.run(());
                        }>
                        <Icon name=icon_name(&icon) size=44 stroke=1.75/>
                        <strong>{label}</strong>
                        <span>{hint}</span>
                    </button>
                }
            }).collect_view()}
        </div>
    }
}

fn hex(d: &DirectionView, slug: &str) -> String {
    d.palette.iter().find(|s| s.slug == slug).map(|s| s.hex.clone()).unwrap_or_else(|| "#111111".into())
}

/// Ratings so far: direction id → (1 | -1, note).
type Ratings = RwSignal<BTreeMap<String, (i8, String)>>;

#[component]
fn Reveal(disc: RwSignal<Option<DiscoveryView>>, phase: RwSignal<Phase>) -> impl IntoView {
    let nudges = RwSignal::new(Vec::<String>::new());
    let note = RwSignal::new(String::new());
    let busy = RwSignal::new(false);
    let error = RwSignal::new(None::<String>);
    let confirm = RwSignal::new(None::<String>);
    let confirm_error = RwSignal::new(None::<String>);
    let dark_too = RwSignal::new(true);
    // Swipe through them one at a time (the default), or see all five side by side.
    let deck = RwSignal::new(true);
    let ratings: Ratings = RwSignal::new(BTreeMap::new());
    let deck_at = RwSignal::new(0usize);
    // Ratings already saved for this round (after a reload).
    Effect::new(move |_| {
        let saved = disc.with(|d| d.as_ref().map(|d| d.ratings.clone()).unwrap_or_default());
        ratings.update(|r| {
            for (dir, s, n) in saved {
                r.entry(dir).or_insert((s, n));
            }
        });
    });

    // Polls only while the round is open: once a brand is chosen, `status` holds the
    // summary the Done screen shows, and a late poll mustn't overwrite it.
    // `try_`: refresh runs from a timer and may outlive the page.
    let open = move || disc.try_with_untracked(|d| d.as_ref().is_some_and(|d| d.status == "open")) == Some(true);
    let refresh = move || {
        let Some(id) = disc.try_with_untracked(|d| d.as_ref().map(|d| d.id.clone())).flatten() else { return };
        if !open() {
            return;
        }
        leptos::task::spawn_local(async move {
            if let Ok(d) = get_discovery(id).await {
                if open() {
                    disc.set(Some(d));
                }
            }
        });
    };
    // Poll while a logo is being drawn.
    Effect::new(move |_| {
        let pending = disc.with(|d| d.as_ref().is_some_and(|d| d.directions.iter().any(|x| x.mark.as_ref().is_some_and(|m| m.status == "queued" || m.status == "making"))));
        if pending {
            set_timeout(refresh, Duration::from_secs(4));
        }
    });

    let id = move || disc.with_untracked(|d| d.as_ref().map(|d| d.id.clone()).unwrap_or_default());
    let draw = move |only: Option<String>| {
        error.set(None);
        sfx::play(Sfx::Next);
        let id = id();
        leptos::task::spawn_local(async move {
            match draw_discovery_marks(id, only).await {
                Ok(d) => disc.set(Some(d)),
                Err(e) => error.set(Some(clean(e))),
            }
        });
    };
    let again = move || {
        busy.set(true);
        error.set(None);
        sfx::play(Sfx::Next);
        let (i, n, t) = (id(), nudges.get_untracked().join(","), note.get_untracked());
        leptos::task::spawn_local(async move {
            match discovery_feedback(i, None, n, t).await {
                Ok(d) => {
                    disc.set(Some(d));
                    nudges.set(vec![]);
                    note.set(String::new());
                    ratings.set(BTreeMap::new());
                    deck_at.set(0);
                    sfx::play(Sfx::Reveal);
                    #[cfg(feature = "hydrate")]
                    if let Some(w) = web_sys::window() {
                        w.scroll_to_with_x_and_y(0.0, 0.0);
                    }
                }
                Err(e) => error.set(Some(clean(e))),
            }
            busy.set(false);
        });
    };
    let accept = move |dir: String| {
        busy.set(true);
        confirm_error.set(None);
        let i = id();
        leptos::task::spawn_local(async move {
            match accept_discovery(i, dir, dark_too.get_untracked()).await {
                Ok(summary) => {
                    sfx::play(Sfx::Fanfare);
                    disc.update(|d| if let Some(d) = d { d.status = summary; });
                    confirm.set(None);
                    phase.set(Phase::Done);
                }
                // The error stays in the dialog, where the owner is looking.
                Err(e) => confirm_error.set(Some(clean(e))),
            }
            busy.set(false);
        });
    };
    let counts = move || disc.with(|d| d.as_ref().map(|d| {
        let done = d.directions.iter().filter(|x| x.mark.as_ref().is_some_and(|m| m.status == "done")).count();
        let busy = d.directions.iter().filter(|x| x.mark.as_ref().is_some_and(|m| m.status == "queued" || m.status == "making")).count();
        (done, busy, d.directions.len())
    }).unwrap_or((0, 0, 0)));
    let ai_on = Signal::derive(move || disc.with(|x| x.as_ref().map(|x| x.ai != "off").unwrap_or(false)));

    view! {
        <section class="reveal" aria-labelledby="rv-h">
            <header class="reveal-head">
                <p class="disc-eyebrow">{move || disc.with(|d| d.as_ref().map(|d| if d.round == 0 { "Round 1 · first look".to_string() } else { format!("Round {} · after your notes", d.round + 1) }).unwrap_or_default())}</p>
                <h1 id="rv-h" class="disc-title">{move || disc.with(|d| d.as_ref().map(|d| format!("Five directions for {}", d.name)).unwrap_or_default())}</h1>
                <p class="disc-lede">"Each one is a complete look: logo, colours, type and voice. Rate them as you go, then make the closest one yours."</p>
                <p class="starting-point"><Icon name="sparkle" size=14/>"These are starting points, not final art. Once you pick one, we can tweak the logo, colours and type any time."</p>
                {move || if ai_on.get() {
                    view! {
                        <p class="mark-progress" role="status">{move || match counts() {
                            (d, b, n) if b > 0 => format!("GPT Image is drawing your logos… {d} of {n} done. Each takes about 40 seconds."),
                            (d, _, n) if n > 0 && d == n => "All five logos are drawn.".to_string(),
                            _ => String::new(),
                        }}</p>
                    }.into_any()
                } else {
                    view! {
                        <p class="mark-progress bad" role="alert">"GPT Image draws every logo. Connect image generation in "<a href="/settings">"Settings"</a>", then come back here and they'll start drawing."</p>
                    }.into_any()
                }}
                <div class="seg view-switch" role="radiogroup" aria-label="How to look at them">
                    <button type="button" role="radio" aria-checked=move || deck.get().to_string() on:click=move |_| { sfx::play(Sfx::Tick); deck.set(true) }>
                        <Icon name="cards" size=16/><strong>"Swipe"</strong></button>
                    <button type="button" role="radio" aria-checked=move || (!deck.get()).to_string() on:click=move |_| { sfx::play(Sfx::Tick); deck.set(false) }>
                        <Icon name="grid" size=16/><strong>"Side by side"</strong></button>
                </div>
            </header>
            {move || error.get().map(|e| view! { <p class="error" role="alert">{e}</p> })}

            {move || disc.with(|d| d.as_ref().and_then(|d| d.brief.clone())).filter(|b| !b.audience.is_empty() || !b.positioning.is_empty()).map(|b| {
                let rows: Vec<(&str, String)> = [("For", b.audience.clone()), ("They need", b.need.clone()), ("Instead they'd", b.alternative.clone()), ("Why you", b.edge.clone())]
                    .into_iter().filter(|(_, v)| !v.trim().is_empty()).collect();
                view! {
                    <section class="brief" aria-labelledby="brief-h">
                        <p class="disc-eyebrow" id="brief-h">"What we heard"</p>
                        {(!b.positioning.is_empty()).then(|| view! { <p class="brief-pos">{b.positioning.clone()}</p> })}
                        <dl class="brief-grid">
                            {rows.into_iter().enumerate().map(|(i, (k, v))| view! { <div style=format!("--i:{i}")><dt>{k}</dt><dd>{v}</dd></div> }).collect_view()}
                        </dl>
                        {(!b.promise.is_empty() || !b.values.is_empty()).then(|| view! {
                            <p class="brief-promise">
                                {(!b.promise.is_empty()).then(|| view! { <span class="promise">{format!("“{}”", b.promise)}</span> })}
                                {b.values.iter().map(|v| view! { <span class="value">{v.clone()}</span> }).collect_view()}
                            </p>
                        })}
                        {(!b.competitors.is_empty()).then(|| view! {
                            <div class="rivals">
                                <p class="disc-eyebrow">"Who you're up against"</p>
                                <ul>{b.competitors.iter().map(|c| view! {
                                    <li><strong>{c.name.clone()}</strong>
                                        {(!c.look.is_empty()).then(|| view! { <span>{format!("Looks: {}", c.look)}</span> })}
                                        {(!c.position.is_empty()).then(|| view! { <span>{format!("Says: {}", c.position)}</span> })}</li>
                                }).collect_view()}</ul>
                                {(!b.stand_out.is_empty()).then(|| view! { <p class="rivals-out"><strong>"How you stand out: "</strong>{b.stand_out.clone()}</p> })}
                            </div>
                        })}
                        <p class="hint">"This goes into your brand standards, so every post, page and print piece is written for these people."</p>
                    </section>
                }
            })}
            {move || disc.with(|d| d.as_ref().map(|d| d.refs.clone()).unwrap_or_default()).into_iter().next().is_some().then(|| {
                let rs = disc.with(|d| d.as_ref().map(|d| d.refs.clone()).unwrap_or_default());
                view! {
                    <section class="refs-used" aria-label="Your references">
                        <p class="disc-eyebrow">"Your references"</p>
                        <ul>{rs.into_iter().map(|r| view! {
                            <li><img src=r.url alt=if r.note.is_empty() { "Your reference".to_string() } else { r.note.clone() } title=r.note.clone()/></li>
                        }).collect_view()}</ul>
                        <p class="hint">"Their colours lead two directions, and GPT Image sees them when it draws."</p>
                    </section>
                }
            })}

            {move || if deck.get() {
                view! { <Deck disc=disc ratings=ratings at=deck_at confirm=confirm draw=Callback::new(move |id: String| draw(Some(id))) added=Callback::new(move |_| refresh())
                    grid=Callback::new(move |_| deck.set(false))/> }.into_any()
            } else {
                view! {
                    <div class="dirs">
                        <For each=move || disc.with(|d| d.as_ref().map(|d| d.directions.clone()).unwrap_or_default().into_iter().enumerate().collect::<Vec<_>>())
                            key=|(i, d)| format!("{i}-{}-{}", d.id, d.mark.as_ref().map(|m| m.status.as_str()).unwrap_or(""))
                            children=move |(i, d)| {
                                let target = disc.with_untracked(|x| x.as_ref().map(|x| format!("direction:{}:{}", x.id, d.id)).unwrap_or_default());
                                let (s, n) = ratings.with_untracked(|r| r.get(&d.id).cloned().unwrap_or((0, String::new())));
                                view! { <DirectionCard i=i d=d confirm=confirm draw=Callback::new(move |id: String| draw(Some(id))) added=Callback::new(move |_| refresh()) ai=ai_on>
                                    <crate::pages::rate::RateBar target=target score=s note=n/>
                                </DirectionCard> }
                            }/>
                    </div>
                }.into_any()
            }}

            <aside class="tune" aria-labelledby="tune-h">
                <h2 id="tune-h">"Not quite? Steer the next five"</h2>
                <p class="hint">{move || {
                    let liked = ratings.with(|r| r.values().filter(|(s, _)| *s > 0).count());
                    if liked > 0 { "The next five build on the ones you liked, plus two wildcards. Your notes go into the drawing brief.".to_string() } else { "Rate the ones you like and don't, or just nudge.".to_string() }
                }}</p>
                <div class="chips nudges" role="group" aria-label="Nudges">
                    {move || disc.with(|d| d.as_ref().map(|d| d.nudges.clone()).unwrap_or_default()).into_iter().map(|(k, label)| {
                        let k2 = k.clone();
                        let on = move || nudges.with(|n| n.contains(&k2));
                        view! {
                            <button type="button" class="chip" class:on=on.clone() aria-pressed=move || on().to_string()
                                on:click=move |_| { sfx::play(Sfx::Tick); nudges.update(|n| if let Some(p) = n.iter().position(|x| x == &k) { n.remove(p); } else { n.push(k.clone()); }) }>{label}</button>
                        }
                    }).collect_view()}
                </div>
                <label class="tune-note">"Anything else? (goes straight into the drawing brief)"
                    <input placeholder="Make the symbol a boulder, not a mountain" prop:value=move || note.get() on:input=move |ev| note.set(event_target_value(&ev))/>
                </label>
                <button type="button" class="btn primary" disabled=move || busy.get() on:click=move |_| again()>
                    {move || if busy.get() { "Inking…" } else { "Show me five more" }}
                </button>
            </aside>

            {move || confirm.get().map(|dir| {
                let d = disc.with_untracked(|x| x.as_ref().and_then(|x| x.directions.iter().find(|y| y.id == dir).cloned()));
                let title = d.as_ref().map(|d| d.title.clone()).unwrap_or_default();
                let mark = d.as_ref().and_then(|d| d.mark.as_ref().and_then(|m| m.url.clone()));
                let dir2 = dir.clone();
                view! {
                    <div class="disc-modal" role="dialog" aria-modal="true" aria-labelledby="cf-h">
                        <div class="disc-modal-card">
                            {mark.map(|u| view! { <img class="cf-mark" src=u alt=format!("{title} logo")/> })}
                            <h2 id="cf-h">{format!("Make {title} your brand?")}</h2>
                            <p>"This logo becomes your brand logo, with every file format made from it. Your colours are taken from the logo, and your fonts, voice and brand guidelines are set. Every asset and page follows it from now on, and you can tweak any of it later."</p>
                            <p class="hint">"Check the spelling in the logo first."</p>
                            <label class="check-line"><input type="checkbox" prop:checked=move || dark_too.get() on:change=move |ev| dark_too.set(event_target_checked(&ev))/>
                                "Make a dark mode version too (same colours on a dark ground, checked for readability)"</label>
                            {move || confirm_error.get().map(|e| view! { <p class="error" role="alert">{e}</p> })}
                            <div class="disc-actions">
                                <button type="button" class="btn ghost" on:click=move |_| { confirm_error.set(None); confirm.set(None) }>"Not yet"</button>
                                <button type="button" class="btn primary" disabled=move || busy.get() on:click=move |_| accept(dir2.clone())>
                                    {move || if busy.get() { "Making your brand…" } else { "Yes, make it mine" }}
                                </button>
                            </div>
                        </div>
                    </div>
                }
            })}
        </section>
    }
}

/// One direction at a time, rated like or pass. A drag, the two buttons or the
/// arrow keys decide; then a short note on what's good or not.
#[component]
fn Deck(disc: RwSignal<Option<DiscoveryView>>, ratings: Ratings, at: RwSignal<usize>, confirm: RwSignal<Option<String>>, draw: Callback<String>, added: Callback<()>, grid: Callback<()>) -> impl IntoView {
    let pending = RwSignal::new(None::<i8>);
    let note = RwSignal::new(String::new());
    let drag = RwSignal::new(0.0f64);
    let from = StoredValue::new(None::<f64>);
    let leaving = RwSignal::new(0i8);
    let dirs = move || disc.with(|d| d.as_ref().map(|d| d.directions.clone()).unwrap_or_default());
    let total = move || disc.with(|d| d.as_ref().map(|d| d.directions.len()).unwrap_or(0));
    let ai = Signal::derive(move || disc.with(|x| x.as_ref().map(|x| x.ai != "off").unwrap_or(false)));
    let decide = move |score: i8| {
        if pending.get_untracked().is_some() {
            return;
        }
        sfx::play(if score > 0 { Sfx::Heart } else { Sfx::Back });
        drag.set(if score > 0 { 60.0 } else { -60.0 });
        pending.set(Some(score));
        #[cfg(feature = "hydrate")]
        set_timeout(
            || {
                use leptos::wasm_bindgen::JsCast;
                if let Some(el) = web_sys::window().and_then(|w| w.document()).and_then(|d| d.get_element_by_id("deck-note")).and_then(|e| e.dyn_into::<web_sys::HtmlElement>().ok()) {
                    let _ = el.focus();
                }
            },
            Duration::from_millis(30),
        );
    };
    let commit = move || {
        let Some(score) = pending.get_untracked() else { return };
        let Some(d) = dirs().get(at.get_untracked()).cloned() else { return };
        let n = note.get_untracked().trim().to_string();
        let target = disc.with_untracked(|x| x.as_ref().map(|x| format!("direction:{}:{}", x.id, d.id)).unwrap_or_default());
        ratings.update(|r| {
            r.insert(d.id.clone(), (score, n.clone()));
        });
        leptos::task::spawn_local(async move {
            let _ = rate(target, score, n).await;
        });
        leaving.set(score);
        set_timeout(
            move || {
                at.update(|a| *a += 1);
                leaving.set(0);
                pending.set(None);
                note.set(String::new());
                drag.set(0.0);
                #[cfg(feature = "hydrate")]
                if let Some(el) = web_sys::window().and_then(|w| w.document()).and_then(|d| d.query_selector(".deck").ok().flatten()) {
                    el.scroll_into_view();
                }
            },
            Duration::from_millis(280),
        );
    };
    let undo = move || {
        pending.set(None);
        drag.set(0.0);
    };
    let on_key = move |ev: leptos::ev::KeyboardEvent| {
        if pending.get_untracked().is_some() {
            return;
        }
        match ev.key().as_str() {
            "ArrowRight" => decide(1),
            "ArrowLeft" => decide(-1),
            _ => {}
        }
    };
    // A drag starts anywhere but the card's own buttons, links and fields.
    let interactive = |ev: &leptos::ev::PointerEvent| -> bool {
        #[cfg(feature = "hydrate")]
        {
            use leptos::wasm_bindgen::JsCast;
            ev.target().and_then(|t| t.dyn_into::<web_sys::Element>().ok()).is_some_and(|el| el.closest("button, a, input, label, textarea").ok().flatten().is_some())
        }
        #[cfg(not(feature = "hydrate"))]
        {
            let _ = ev;
            false
        }
    };
    view! {
        <div class="deck" tabindex="0" on:keydown=on_key aria-label="Rate each direction: right arrow likes it, left arrow passes">
            {move || {
                let ds = dirs();
                let i = at.get();
                if i >= ds.len() {
                    let liked: Vec<DirectionView> = ds.iter().filter(|d| ratings.with(|r| r.get(&d.id).is_some_and(|(s, _)| *s > 0))).cloned().collect();
                    return view! {
                        <div class="deck-end">
                            <p class="disc-eyebrow">"All five rated"</p>
                            <h2>{if liked.is_empty() { "None of these yet".to_string() } else { format!("You liked {}", liked.len()) }}</h2>
                            {if liked.is_empty() {
                                view! { <p class="hint">"No problem: show me five more below, and your notes steer them."</p> }.into_any()
                            } else {
                                view! {
                                    <ul class="deck-liked">{liked.into_iter().map(|d| {
                                        let id = d.id.clone();
                                        let done = d.mark.as_ref().is_some_and(|m| m.status == "done");
                                        let url = d.mark.as_ref().and_then(|m| m.url.clone());
                                        view! {
                                            <li>
                                                <span class="deck-thumb" style=format!("--paper:{}", hex(&d, "surface"))>{url.map(|u| view! { <img src=u alt=format!("{} logo", d.title)/> })}</span>
                                                <strong>{d.title.clone()}</strong>
                                                <button type="button" class="btn primary small" disabled=!done on:click=move |_| { sfx::play(Sfx::Coin); confirm.set(Some(id.clone())) }>
                                                    {if done { "Make this my brand" } else { "Still drawing…" }}</button>
                                            </li>
                                        }
                                    }).collect_view()}</ul>
                                }.into_any()
                            }}
                            <div class="disc-actions">
                                <button type="button" class="btn ghost" on:click=move |_| { sfx::play(Sfx::Back); at.set(0) }><Icon name="undo" size=16/>"Go through again"</button>
                                <button type="button" class="btn ghost" on:click=move |_| grid.run(())><Icon name="grid" size=16/>"See them side by side"</button>
                            </div>
                        </div>
                    }.into_any();
                }
                let d = ds[i].clone();
                view! {
                    <div class="deck-count" aria-live="polite">{format!("{} of {}", i + 1, total())}</div>
                    <div class="deck-card"
                        class:leaving-right={move || leaving.get() > 0}
                        class:leaving-left={move || leaving.get() < 0}
                        style=move || format!("--dx:{}px;--rot:{}deg;--yes:{};--no:{}", drag.get(), drag.get() / 22.0, (drag.get() / 120.0).clamp(0.0, 1.0), (-drag.get() / 120.0).clamp(0.0, 1.0))
                        on:pointerdown=move |ev: leptos::ev::PointerEvent| {
                            if pending.get_untracked().is_some() || interactive(&ev) || ev.pointer_type() == "mouse" && ev.button() != 0 { return; }
                            from.set_value(Some(ev.client_x() as f64));
                        }
                        on:pointermove=move |ev: leptos::ev::PointerEvent| {
                            if let Some(x) = from.get_value() { drag.set(ev.client_x() as f64 - x); }
                        }
                        on:pointerup=move |_| {
                            if from.get_value().take().is_none() { return; }
                            from.set_value(None);
                            let dx = drag.get_untracked();
                            if dx > 110.0 { decide(1) } else if dx < -110.0 { decide(-1) } else { drag.set(0.0) }
                        }
                        on:pointercancel=move |_| { from.set_value(None); drag.set(0.0); }
                        on:pointerleave=move |_| { if from.get_value().is_some() { from.set_value(None); drag.set(0.0); } }>
                        <span class="deck-stamp yes" aria-hidden="true">"Like"</span>
                        <span class="deck-stamp no" aria-hidden="true">"Pass"</span>
                        <DirectionCard i=i d=d confirm=confirm draw=draw added=added ai=ai/>
                    </div>
                    {move || match pending.get() {
                        None => view! {
                            <div class="deck-actions">
                                <button type="button" class="deck-btn no" aria-label="Pass on this one" on:click=move |_| decide(-1)><Icon name="close" size=26 stroke=2.5/></button>
                                <span class="hint">"Drag the card, or use ← →"</span>
                                <button type="button" class="deck-btn yes" aria-label="I like this one" on:click=move |_| decide(1)>
                                    <svg viewBox="0 0 24 24" width="26" height="26" aria-hidden="true"><path d="M12 20.5l-7.6-7.6a4.6 4.6 0 0 1 6.5-6.5l1.1 1.1 1.1-1.1a4.6 4.6 0 0 1 6.5 6.5z"/></svg></button>
                            </div>
                        }.into_any(),
                        Some(score) => view! {
                            <form class="deck-note" class:yes={score > 0} on:submit=move |ev| { ev.prevent_default(); commit(); }>
                                <label for="deck-note">{crate::pages::rate::note_prompt(score)}<span class="hint">" (optional)"</span></label>
                                <input id="deck-note" maxlength="300" placeholder=crate::pages::rate::note_placeholder(score)
                                    prop:value=move || note.get() on:input=move |ev| note.set(event_target_value(&ev))/>
                                <div class="disc-actions">
                                    <button type="button" class="btn ghost" on:click=move |_| undo()><Icon name="undo" size=16/>"Change my mind"</button>
                                    <button type="submit" class="btn primary">{move || if note.with(|n| n.trim().is_empty()) { "Next, no note" } else { "Next" }}<Icon name="next" size=16/></button>
                                </div>
                            </form>
                        }.into_any(),
                    }}
                }.into_any()
            }}
        </div>
    }
}

#[component]
fn DirectionCard(i: usize, d: DirectionView, confirm: RwSignal<Option<String>>, draw: Callback<String>, added: Callback<()>, ai: Signal<bool>, #[prop(optional)] children: Option<Children>) -> impl IntoView {
    let id = StoredValue::new(d.id.clone());
    let mark = d.mark.clone();
    let status = mark.as_ref().map(|m| m.status.clone()).unwrap_or_default();
    let done = status == "done";
    let mark_url = mark.as_ref().and_then(|m| m.url.clone()).filter(|_| done);
    let (p, pi, ink, paper) = (hex(&d, "primary"), hex(&d, "primary-ink"), hex(&d, "ink"), hex(&d, "surface"));
    let (s2, acc) = (hex(&d, "secondary"), hex(&d, "accent"));
    let s2 = if s2.is_empty() { p.clone() } else { s2 };
    let acc = if acc.is_empty() { p.clone() } else { acc };
    let style = format!("--i:{i};--p:{p};--pi:{pi};--dink:{ink};--paper:{paper};--s2:{s2};--acc:{acc}");
    let alt = format!("{} logo, drawn by GPT Image", d.title);
    let ctx = move |cls: &'static str, cap: &'static str, url: Option<String>| {
        let empty = url.is_none();
        view! {
        <figure class=format!("ctx {cls}") class:skel=empty>
            {(cls == "sign").then(|| view! { <span class="awning" aria-hidden="true"></span> })}
            {url.map(|s| view! { <img src=s alt=""/> })}
            <figcaption>{cap}</figcaption>
        </figure>
        }
    };
    view! {
        <article class="dir" style=style aria-labelledby=format!("dh-{i}")>
            <div class="dir-plate">
                {match (mark_url.clone(), status.as_str()) {
                    (Some(u), _) => view! { <img class="dir-mark" src=u alt=alt.clone() draggable="false"/> }.into_any(),
                    (None, "failed") => view! {
                        <div class="dir-wait bad"><p>"GPT Image couldn't draw this one."</p>
                            {ai.get_untracked().then(|| view! { <button type="button" class="btn ghost small" on:click=move |_| draw.run(id.get_value())><Icon name="sparkle" size=14/>"Try again"</button> })}</div>
                    }.into_any(),
                    (None, _) if ai.get_untracked() => view! {
                        <div class="dir-wait" role="status">
                            <span class="drawing" aria-hidden="true"><i></i><i></i><i></i></span>
                            <p>"GPT Image is drawing this logo…"</p>
                        </div>
                    }.into_any(),
                    _ => view! { <div class="dir-wait"><p>"Connect image generation in Settings and GPT Image draws this logo."</p></div> }.into_any(),
                }}
            </div>
            {mark.clone().filter(|m| m.status == "failed" && !m.handoff.is_empty()).map(|m| view! { <ByHand mark=m added=added/> })}
            <header class="dir-head">
                <span class="dir-no">{format!("{:02}", i + 1)}</span>
                <h2 id=format!("dh-{i}")>{d.title.clone()}</h2>
                <span class="dir-arch">{format!("{} · {}", d.archetype, d.concept)}</span>
            </header>
            {(!d.motif.is_empty()).then(|| view! { <p class="dir-idea"><Icon name="sparkle" size=14/><span>"The idea: "</span>{d.motif.clone()}</p> })}
            <div class="dir-context" aria-label="In use">
                {ctx("sign", "Shopfront", mark_url.clone())}
                {ctx("app", "App icon", mark_url.clone())}
                {ctx("card", "Card", mark_url.clone())}
            </div>
            {(!d.scheme.is_empty()).then(|| view! { <p class="dir-scheme">{d.scheme.clone()}</p> })}
            <ul class="dir-palette" aria-label="Colours">
                {["primary", "secondary", "accent", "surface", "ink"].iter().filter_map(|slug| d.palette.iter().find(|s| s.slug == *slug)).map(|s| view! {
                    <li style=format!("--c:{}", s.hex)><span class="sw" aria-hidden="true"></span><strong>{s.name.clone()}</strong><code>{s.hex.clone()}</code></li>
                }).collect_view()}
            </ul>
            {(!d.imagery.is_empty()).then(|| {
                let illo = d.imagery_lead == "illustration";
                view! {
                    <div class="dir-imagery" class:illo=illo>
                        <p class="dir-imagery-head"><Icon name=if illo { "sparkle" } else { "image" } size=14/>
                            <strong>{if illo { "Custom illustration style" } else { "Photography" }}</strong></p>
                        <p>{format!("{}.", d.imagery.trim_end_matches('.'))}</p>
                        {illo.then(|| view! { <p class="hint">{d.imagery_why.clone()}</p> })}
                        {(!d.icon_style.is_empty()).then(|| view! { <p class="dir-icons"><span>"Icons: "</span>{d.icon_style.clone()}</p> })}
                    </div>
                }
            })}
            <div class="dir-type">
                {d.sample.clone().map(|s| view! { <img src=s alt=format!("{} type sample", d.heading_font)/> })}
                <p>{format!("{} headings · {} text", d.heading_font, d.body_font)}</p>
            </div>
            <ul class="dir-why">{d.why.iter().map(|w| view! { <li>{w.clone()}</li> }).collect_view()}</ul>
            <blockquote class="dir-voice">{d.voice_line.clone()}</blockquote>
            <footer class="dir-foot">
                {children.map(|c| c())}
                <button type="button" class="btn primary small" disabled=!done title=if done { "" } else { "Waiting for GPT Image to finish this logo" }
                    on:click=move |_| { sfx::play(Sfx::Coin); confirm.set(Some(id.get_value())) }>
                    {if done { "Make this my brand" } else { "Drawing…" }}</button>
            </footer>
        </article>
    }
}

/// When GPT Image couldn't draw a logo here: make it in ChatGPT in the owner's own
/// browser (prompt filled in), then bring the image back to this card.
#[component]
fn ByHand(mark: MarkView, added: Callback<()>) -> impl IntoView {
    let working = RwSignal::new(false);
    let msg = RwSignal::new(None::<String>);
    let over = RwSignal::new(false);
    let input_id = format!("byhand-{}", mark.handoff);
    let take = {
        let id = mark.handoff.clone();
        move |ev: leptos::wasm_bindgen::JsValue| {
            #[cfg(feature = "hydrate")]
            {
                match crate::client::image_in(&ev) {
                    Ok(Some(file)) => {
                        let id = id.clone();
                        working.set(true);
                        msg.set(None);
                        leptos::task::spawn_local(async move {
                            match crate::client::upload_handoff(&id, &file).await {
                                Ok(_) => {
                                    sfx::play(Sfx::Coin);
                                    added.run(());
                                }
                                Err(e) => {
                                    working.set(false);
                                    msg.set(Some(e));
                                }
                            }
                        });
                    }
                    Ok(None) => msg.set(Some("That wasn't an image. Drop or paste the picture itself.".into())),
                    Err(_) => msg.set(Some("Only the image's web address came through. In ChatGPT, right-click the image → Copy Image, then click here and paste (⌘V), or download it and drop the file.".into())),
                }
            }
            #[cfg(not(feature = "hydrate"))]
            let _ = (ev, &id, added);
        }
    };
    let (t1, t2, t3) = (take.clone(), take.clone(), take);
    view! {
        <div class="dir-byhand">
            {mark.note.clone().map(|n| view! { <p class="byhand-why">{n}</p> })}
            <div class="byhand-row">
                <a class="btn primary small" href=mark.chatgpt.clone() target="_blank" rel="noopener noreferrer">"Open in ChatGPT ↗"</a>
                <label class="dropzone small" class:over=move || over.get() for=input_id.clone() tabindex="0"
                    on:dragover=move |ev: leptos::ev::DragEvent| { ev.prevent_default(); over.set(true); }
                    on:dragleave=move |_| over.set(false)
                    on:drop=move |ev: leptos::ev::DragEvent| { ev.prevent_default(); over.set(false); t1(leptos::wasm_bindgen::JsValue::from(ev)); }
                    on:paste=move |ev: leptos::ev::ClipboardEvent| { ev.prevent_default(); t2(leptos::wasm_bindgen::JsValue::from(ev)); }>
                    {move || if working.get() {
                        view! { <span><span class="spinner"></span>"Adding…"</span> }.into_any()
                    } else {
                        view! { <span><strong>"Then drop the image here"</strong>" · or paste ⌘V"</span> }.into_any()
                    }}
                </label>
                <input id=input_id.clone() class="sr-only" type="file" accept="image/png,image/jpeg,image/webp,image/gif" on:change=move |ev: leptos::ev::Event| t3(leptos::wasm_bindgen::JsValue::from(ev))/>
            </div>
            {move || msg.get().map(|m| view! { <p class="hint err" role="alert">{m}</p> })}
        </div>
    }
}

/// After the interview: images the owner likes or wants to emulate, each with a
/// note, plus what to take from them overall. Their colours lead two directions;
/// the notes go into the brief; GPT Image sees the images when it draws.
#[component]
fn References(interview: RwSignal<Option<String>>, refs: RwSignal<Vec<RefView>>, note: RwSignal<String>, error: RwSignal<Option<String>>, on_back: Callback<()>, on_go: Callback<()>) -> impl IntoView {
    let busy = RwSignal::new(0usize);
    let over = RwSignal::new(false);
    let max = 6usize;
    let take = move |ev: leptos::wasm_bindgen::JsValue| {
        #[cfg(feature = "hydrate")]
        {
            let Some(id) = interview.get_untracked() else {
                error.set(Some("Answer the questions first, then add references.".into()));
                return;
            };
            let room = max.saturating_sub(refs.with_untracked(|r| r.len()));
            let files: Vec<_> = crate::client::chat_files(&ev).into_iter().filter(|f| f.type_().starts_with("image/")).collect();
            if files.is_empty() {
                error.set(Some(if crate::client::image_in(&ev).is_err() {
                    "Only the image's web address came through. Save the image, then drop the file, or copy the image and paste it here (⌘V).".into()
                } else {
                    "That wasn't an image. Drop or pick PNG, JPEG, WebP or GIF files.".into()
                }));
                return;
            }
            if room == 0 {
                error.set(Some(format!("Up to {max} references. Remove one to add another.")));
                return;
            }
            error.set(None);
            for f in files.into_iter().take(room) {
                let id = id.clone();
                busy.update(|b| *b += 1);
                leptos::task::spawn_local(async move {
                    let file: leptos::wasm_bindgen::JsValue = f.into();
                    match crate::client::upload_discovery_ref(&id, &file).await {
                        Ok(r) => {
                            sfx::play(Sfx::Coin);
                            refs.update(|v| v.push(r));
                        }
                        Err(e) => error.set(Some(e)),
                    }
                    busy.update(|b| *b = b.saturating_sub(1));
                });
            }
        }
        #[cfg(not(feature = "hydrate"))]
        let _ = (ev, max, interview);
    };
    let (t1, t2, t3) = (take, take, take);
    let remove = move |id: String| {
        sfx::play(Sfx::Back);
        refs.update(|v| v.retain(|r| r.id != id));
        leptos::task::spawn_local(async move {
            let _ = crate::api::remove_discovery_ref(id).await;
        });
    };
    view! {
        <section class="disc-card disc-step disc-refs" aria-labelledby="disc-q">
            <p class="disc-eyebrow">"Last one · optional"</p>
            <h1 id="disc-q" class="disc-title">"Show us what you like"</h1>
            <p class="disc-lede">"Logos, signs, packaging, websites, posters: anything you'd love yours to feel like. Up to six. Their colours lead two of your directions, and GPT Image looks at them when it draws."</p>
            <label class="dropzone refs-drop" class:over=move || over.get() for="ref-files" tabindex="0"
                on:dragover=move |ev: leptos::ev::DragEvent| { ev.prevent_default(); over.set(true); }
                on:dragleave=move |_| over.set(false)
                on:drop=move |ev: leptos::ev::DragEvent| { ev.prevent_default(); over.set(false); t1(leptos::wasm_bindgen::JsValue::from(ev)); }
                on:paste=move |ev: leptos::ev::ClipboardEvent| { ev.prevent_default(); t2(leptos::wasm_bindgen::JsValue::from(ev)); }>
                {move || if { busy.get() > 0 } {
                    view! { <span><span class="spinner"></span>"Adding…"</span> }.into_any()
                } else {
                    view! { <span><Icon name="attach" size=18/><strong>"Drop images here"</strong>" or click to choose · paste with ⌘V"</span> }.into_any()
                }}
            </label>
            <input id="ref-files" class="sr-only" type="file" multiple accept="image/png,image/jpeg,image/webp,image/gif"
                on:change=move |ev: leptos::ev::Event| t3(leptos::wasm_bindgen::JsValue::from(ev))/>
            <ul class="refs" aria-label="Your references">
                <For each=move || refs.get() key=|r| r.id.clone() let:r>
                    {
                        let id = r.id.clone();
                        let id2 = r.id.clone();
                        let id3 = r.id.clone();
                        view! {
                            <li class="ref">
                                <img src=r.url.clone() alt="Your reference"/>
                                <button type="button" class="ref-x" aria-label="Remove this reference" on:click=move |_| remove(id.clone())><Icon name="close" size=14/></button>
                                {(!r.colours.is_empty()).then(|| view! {
                                    <p class="ref-colours" aria-label="Colours we found">{r.colours.iter().map(|c| view! { <i style=format!("--c:{c}") title=c.clone()></i> }).collect_view()}</p>
                                })}
                                <input placeholder="What do you like about it?" maxlength="200"
                                    prop:value=move || refs.with(|v| v.iter().find(|x| x.id == id2).map(|x| x.note.clone()).unwrap_or_default())
                                    on:input=move |ev| { let t = event_target_value(&ev); refs.update(|v| if let Some(x) = v.iter_mut().find(|x| x.id == id3) { x.note = t; }); }/>
                            </li>
                        }
                    }
                </For>
            </ul>
            <div class="fields">
                <label>"Anything else we should take from these?"
                    <textarea rows="2" maxlength="400" placeholder="The warmth, the hand-drawn type, the bold colour. Not the busy layouts."
                        prop:value=move || note.get() on:input=move |ev| note.set(event_target_value(&ev))></textarea>
                </label>
            </div>
            {move || error.get().map(|e| view! { <p class="error" role="alert">{e}</p> })}
            <div class="disc-actions">
                <button type="button" class="btn ghost" on:click=move |_| on_back.run(())><Icon name="back" size=16/>"Back"</button>
                <button type="button" class="btn primary disc-go" disabled=move || { busy.get() > 0 } on:click=move |_| on_go.run(())>
                    {move || if refs.with(|r| r.is_empty()) && note.with(|n| n.trim().is_empty()) { "Skip, show me five directions" } else { "Show me five directions" }}
                    <Icon name="sparkle" size=16/></button>
            </div>
        </section>
    }
}

#[component]
fn Done(disc: RwSignal<Option<DiscoveryView>>) -> impl IntoView {
    // A full page load, so the workspace comes up wearing the new brand
    // (its colours and fonts are in /brand.css, read once per page).
    let open = |path: &'static str| {
        #[cfg(feature = "hydrate")]
        if let Some(w) = web_sys::window() {
            let _ = w.location().assign(path);
        }
        #[cfg(not(feature = "hydrate"))]
        let _ = path;
    };
    set_timeout(move || open("/"), Duration::from_millis(4500));
    view! {
        <section class="disc-card disc-done" role="status">
            <div class="confetti" aria-hidden="true">{(0..14).map(|i| view! { <i style=format!("--k:{i}")></i> }).collect_view()}</div>
            <p class="disc-eyebrow">"Brand set"</p>
            <h1 class="disc-title">"That's your brand."</h1>
            <p class="disc-lede">{move || disc.with(|d| d.as_ref().map(|d| d.status.clone()).unwrap_or_default())}</p>
            <p class="hint">"Taking you to your workspace…"</p>
            <div class="disc-actions">
                <a class="btn ghost" href="/brand" rel="external">"Open my brand"</a>
                <a class="btn primary" href="/" rel="external">"Open my workspace"<Icon name="next" size=16/></a>
            </div>
        </section>
    }
}

/// Where the brand's files live on this Mac: chosen when the brand starts, changeable
/// in Settings. Approved files and brand.json are copied there as they're made.
#[component]
pub fn WorkingFolder(#[prop(into)] business: Signal<String>, #[prop(optional)] path: Option<RwSignal<String>>, #[prop(optional)] autosave: bool) -> impl IntoView {
    let path = path.unwrap_or_else(|| RwSignal::new(String::new()));
    let saved = RwSignal::new(None::<String>);
    let native = RwSignal::new(false);
    let error = RwSignal::new(None::<String>);
    let busy = RwSignal::new(false);
    Effect::new(move |_| {
        let b = business.get();
        leptos::task::spawn_local(async move {
            if let Ok((now, suggested, n)) = crate::api::get_working_folder(b).await {
                native.set(n);
                if let Some(now) = now.clone() {
                    saved.set(Some(now.clone()));
                    path.set(now);
                } else if saved.try_get_untracked() == Some(None) {
                    path.set(suggested);
                }
            }
        });
    });
    let save = move |p: String| {
        busy.set(true);
        error.set(None);
        leptos::task::spawn_local(async move {
            match crate::api::set_working_folder(p).await {
                Ok(p) => {
                    path.set(p.clone());
                    saved.set(Some(p));
                }
                Err(e) => error.set(Some(clean(e))),
            }
            busy.set(false);
        });
    };
    let choose = move |_| {
        error.set(None);
        let start = path.get_untracked();
        leptos::task::spawn_local(async move {
            match crate::api::pick_working_folder(start).await {
                Ok(Some(p)) => save(p),
                Ok(None) => {}
                Err(e) => error.set(Some(clean(e))),
            }
        });
    };
    let reveal = move |_| {
        leptos::task::spawn_local(async move {
            if let Err(e) = crate::api::reveal_working_folder().await {
                error.set(Some(clean(e)));
            }
        });
    };
    let _ = autosave;
    view! {
        <div class="working-folder">
            <label for="wf-path">"Where should we keep your brand's files?"</label>
            <div class="wf-row">
                <input id="wf-path" prop:value=move || path.get() on:input=move |ev| path.set(event_target_value(&ev))
                    on:change=move |_| if autosave { save(path.get_untracked()) } spellcheck="false" autocomplete="off"/>
                {move || native.get().then(|| view! { <button type="button" class="btn ghost small" on:click=choose><Icon name="iconset" size=14/>"Choose…"</button> })}
                {move || (!autosave && saved.get().as_deref() != Some(path.get().as_str())).then(|| view! {
                    <button type="button" class="btn primary small" disabled=move || busy.get() on:click=move |_| save(path.get_untracked())>"Use this folder"</button>
                })}
                {move || (native.get() && saved.get().is_some()).then(|| view! { <button type="button" class="btn ghost small" on:click=reveal>"Show in Finder"</button> })}
            </div>
            <span class="hint">{move || match saved.get() {
                Some(_) => "Every approved file and your brand standards (brand.json) are copied here, a folder per kind.".to_string(),
                None => "A folder on this Mac. Every approved file and your brand standards are copied there as they're made.".to_string(),
            }}</span>
            {move || error.get().map(|e| view! { <p class="hint err" role="alert">{e}</p> })}
        </div>
    }
}
