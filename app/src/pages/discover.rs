//! Brand discovery: a quick interview on levers, cards and tappable answers (the
//! opening questions are fixed; the rest are written by the AI for this business),
//! then five logo directions with the reasons they fit, feedback rounds, and one
//! click to make a direction the brand.

use crate::api::{
    accept_discovery, discovery_feedback, discovery_questions, discovery_start_info, draw_discovery_marks, get_discovery, set_discovery_mark_mode, start_discovery, DirectionView, DiscoveryAnswers,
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
    view! {
        <div class="discover">
            <Suspense fallback=|| view! { <div class="disc-loading"><span class="dots" aria-label="Loading"><i></i><i></i><i></i></span></div> }>
                {move || Suspend::new(async move {
                    match info.await {
                        Ok((steps, name, what, latest)) => view! { <Discovery steps=steps name=name what=what latest=latest/> }.into_any(),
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
                        <li class:lit=move || match phase.get() { Phase::Step(n) => n > i, Phase::Intro => false, Phase::Thinking => { i < seed_len }, _ => true }
                            class:now=move || phase.get() == Phase::Step(i)
                            class:tbd=move || { !tailored.get() && i >= seed_len }></li>
                    }).collect_view()}
                </ol>
                <SoundToggle/>
            </header>

            {move || match phase.get() {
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
                        </div>
                        {move || error.get().map(|e| view! { <p class="error" role="alert">{e}</p> })}
                        <div class="disc-actions">
                            {resume.get_value().is_some().then(|| view! {
                                <button type="button" class="btn ghost" on:click=move |_| open_latest()>"Back to my last directions"</button>
                            })}
                            <button type="button" class="btn primary disc-go" disabled=move || name.with(|n| n.trim().is_empty())
                                on:click=move |_| go(Phase::Step(0), Sfx::Next)>"Start"<Icon name="next" size=16/></button>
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
                                    set_timeout(move || if phase.get_untracked() == Phase::Step(i) { forward(i) }, Duration::from_millis(380));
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

#[component]
fn Reveal(disc: RwSignal<Option<DiscoveryView>>, phase: RwSignal<Phase>) -> impl IntoView {
    let favourite = RwSignal::new(None::<String>);
    let nudges = RwSignal::new(Vec::<String>::new());
    let note = RwSignal::new(String::new());
    let busy = RwSignal::new(false);
    let error = RwSignal::new(None::<String>);
    let confirm = RwSignal::new(None::<String>);
    let use_mark = RwSignal::new(true);
    let dark_too = RwSignal::new(true);

    // Polls only while the round is open: once a brand is chosen, `status` holds the
    // summary the Done screen shows, and a late poll mustn't overwrite it.
    let open = move || disc.with_untracked(|d| d.as_ref().is_some_and(|d| d.status == "open"));
    let refresh = move || {
        let Some(id) = disc.with_untracked(|d| d.as_ref().map(|d| d.id.clone())) else { return };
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
    // Poll while an AI mark is being drawn.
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
    let set_mode = move |mode: String| {
        if disc.with_untracked(|d| d.as_ref().is_some_and(|d| d.mark_mode == mode)) {
            return;
        }
        error.set(None);
        sfx::play(Sfx::Tick);
        let id = id();
        leptos::task::spawn_local(async move {
            match set_discovery_mark_mode(id, mode).await {
                Ok(d) => disc.set(Some(d)),
                Err(e) => error.set(Some(clean(e))),
            }
        });
    };
    let again = move || {
        busy.set(true);
        error.set(None);
        sfx::play(Sfx::Next);
        let (i, f, n, t) = (id(), favourite.get_untracked(), nudges.get_untracked().join(","), note.get_untracked());
        leptos::task::spawn_local(async move {
            match discovery_feedback(i, f, n, t).await {
                Ok(d) => {
                    disc.set(Some(d));
                    favourite.set(None);
                    nudges.set(vec![]);
                    note.set(String::new());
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
        error.set(None);
        // Only ask for the AI mark when this direction actually has a finished one.
        let has_mark = disc.with_untracked(|d| d.as_ref().and_then(|d| d.directions.iter().find(|x| x.id == dir)).is_some_and(|x| x.mark.as_ref().is_some_and(|m| m.status == "done")));
        let (i, m) = (id(), use_mark.get_untracked() && has_mark);
        leptos::task::spawn_local(async move {
            match accept_discovery(i, dir, m, dark_too.get_untracked()).await {
                Ok(summary) => {
                    sfx::play(Sfx::Fanfare);
                    disc.update(|d| if let Some(d) = d { d.status = summary; });
                    phase.set(Phase::Done);
                }
                Err(e) => {
                    error.set(Some(clean(e)));
                    confirm.set(None);
                }
            }
            busy.set(false);
        });
    };

    view! {
        <section class="reveal" aria-labelledby="rv-h">
            <header class="reveal-head">
                <p class="disc-eyebrow">{move || disc.with(|d| d.as_ref().map(|d| if d.round == 0 { "Round 1 · first look".to_string() } else { format!("Round {} · after your notes", d.round + 1) }).unwrap_or_default())}</p>
                <h1 id="rv-h" class="disc-title">{move || disc.with(|d| d.as_ref().map(|d| format!("Five directions for {}", d.name)).unwrap_or_default())}</h1>
                <p class="disc-lede">"Each one is a complete starting point: logo, colours, type and voice. Heart the one that's closest, tell us what to change, or make one yours."</p>
                {move || disc.with(|d| d.as_ref().map(|d| d.ai.clone())).map(|ai| if ai == "off" {
                    view! { <p class="hint">"These are vector sketches drawn from your answers. Connect image generation in Settings and GPT Image will draw each logo."</p> }.into_any()
                } else {
                    let mode = move || disc.with(|d| d.as_ref().map(|d| d.mark_mode.clone()).unwrap_or_default());
                    let counts = move || disc.with(|d| d.as_ref().map(|d| {
                        let done = d.directions.iter().filter(|x| x.mark.as_ref().is_some_and(|m| m.status == "done")).count();
                        let busy = d.directions.iter().filter(|x| x.mark.as_ref().is_some_and(|m| m.status == "queued" || m.status == "making")).count();
                        (done, busy)
                    }).unwrap_or((0, 0)));
                    view! {
                        <div class="mark-mode">
                            <span class="mark-mode-label">"GPT Image draws"</span>
                            <div class="seg" role="radiogroup" aria-label="What GPT Image draws">
                                <button type="button" role="radio" aria-checked=move || (mode() != "full").to_string() on:click=move |_| set_mode("icon".into())>
                                    <strong>"An icon"</strong><span>"Your name set in the brand font"</span>
                                </button>
                                <button type="button" role="radio" aria-checked=move || (mode() == "full").to_string() on:click=move |_| set_mode("full".into())>
                                    <strong>"The whole logo"</strong><span>"Lettering drawn too"</span>
                                </button>
                            </div>
                            <p class="mark-progress" role="status">{move || match counts() {
                                (_, b) if b > 0 => format!("Drawing… {} of 5 done. Each takes about 40 seconds; keep browsing.", counts().0),
                                (5, _) => "All five drawn. Flip any card between the sketch and the drawing.".to_string(),
                                _ => String::new(),
                            }}</p>
                            {move || disc.with(|d| d.as_ref().and_then(|d| d.directions.iter().find_map(|x| x.mark.as_ref().filter(|m| m.status == "failed").and_then(|m| m.note.clone()))))
                                .filter(|_| counts().1 == 0)
                                .map(|n| view! { <p class="mark-progress bad" role="alert">{format!("GPT Image couldn't draw some logos. {n}")}</p> })}
                        </div>
                    }.into_any()
                })}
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
                        <p class="hint">"Two directions start from their colours, and GPT Image sees them when it draws."</p>
                    </section>
                }
            })}

            <div class="dirs">
                <For each=move || disc.with(|d| d.as_ref().map(|d| d.directions.clone()).unwrap_or_default().into_iter().enumerate().collect::<Vec<_>>())
                    key=|(i, d)| format!("{i}-{}-{}", d.id, d.mark.as_ref().map(|m| m.status.as_str()).unwrap_or(""))
                    children=move |(i, d)| view! { <DirectionCard i=i d=d favourite=favourite confirm=confirm draw=Callback::new(move |id: String| draw(Some(id)))
                        added=Callback::new(move |_| refresh()) ai=Signal::derive(move || disc.with(|x| x.as_ref().map(|x| x.ai != "off").unwrap_or(false)))/> }/>
            </div>

            <aside class="tune" aria-labelledby="tune-h">
                <h2 id="tune-h">"Not quite? Steer the next five"</h2>
                <p class="hint">{move || match favourite.get() {
                    Some(f) => disc.with(|d| d.as_ref().and_then(|d| d.directions.iter().find(|x| x.id == f).map(|x| format!("Building on {}, plus two wildcards.", x.title)))).unwrap_or_default(),
                    None => "Heart your favourite to build on it, or just nudge.".to_string(),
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
                let has_mark = d.as_ref().is_some_and(|d| d.mark.as_ref().is_some_and(|m| m.status == "done"));
                let title = d.as_ref().map(|d| d.title.clone()).unwrap_or_default();
                let dir2 = dir.clone();
                view! {
                    <div class="disc-modal" role="dialog" aria-modal="true" aria-labelledby="cf-h">
                        <div class="disc-modal-card">
                            <h2 id="cf-h">{format!("Make {title} your brand?")}</h2>
                            <p>"This sets your colours, fonts, voice and logo files, and makes your brand guidelines. Every asset and page follows it from now on. You can run discovery again any time."</p>
                            {has_mark.then(|| view! {
                                <label class="check-line"><input type="checkbox" prop:checked=move || use_mark.get() on:change=move |ev| use_mark.set(event_target_checked(&ev))/>
                                    {move || if disc.with(|d| d.as_ref().is_some_and(|d| d.mark_mode == "full")) { "Use the GPT Image logo (traced to vector). Check the spelling first." } else { "Use the GPT Image icon (traced to vector, your name set in the brand font)" }}</label>
                            })}
                            <label class="check-line"><input type="checkbox" prop:checked=move || dark_too.get() on:change=move |ev| dark_too.set(event_target_checked(&ev))/>
                                "Make a dark mode version too (same colours on a dark ground, checked for readability)"</label>
                            <div class="disc-actions">
                                <button type="button" class="btn ghost" on:click=move |_| confirm.set(None)>"Not yet"</button>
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

#[component]
fn DirectionCard(i: usize, d: DirectionView, favourite: RwSignal<Option<String>>, confirm: RwSignal<Option<String>>, draw: Callback<String>, added: Callback<()>, ai: Signal<bool>) -> impl IntoView {
    let id = StoredValue::new(d.id.clone());
    let fav = move || favourite.with(|f| f.as_deref() == Some(id.get_value().as_str()));
    let mark = d.mark.clone();
    let mark_done = mark.as_ref().is_some_and(|m| m.status == "done");
    let show_mark = RwSignal::new(mark_done);
    let mark_url = mark.as_ref().and_then(|m| m.url.clone());
    let (p, pi, ink, paper) = (hex(&d, "primary"), hex(&d, "primary-ink"), hex(&d, "ink"), hex(&d, "surface"));
    let (s2, acc) = (hex(&d, "secondary"), hex(&d, "accent"));
    let s2 = if s2.is_empty() { p.clone() } else { s2 };
    let acc = if acc.is_empty() { p.clone() } else { acc };
    let style = format!("--i:{i};--p:{p};--pi:{pi};--dink:{ink};--paper:{paper};--s2:{s2};--acc:{acc}");
    let logo = d.logo.clone().unwrap_or_default();
    let logo_alt = format!("{} logo, {} direction", d.title, d.concept);
    view! {
        <article class="dir" style=style class:fav=fav aria-labelledby=format!("dh-{i}")>
            <div class="dir-plate">
                {move || if show_mark.get() && mark_url.is_some() {
                    view! { <img class="dir-mark" src=mark_url.clone().unwrap_or_default() alt="AI-drawn mark"/> }.into_any()
                } else {
                    view! { <img class="dir-logo" src=logo.clone() alt=logo_alt.clone()/> }.into_any()
                }}
                {match mark.as_ref().map(|m| m.status.as_str()) {
                    Some("done") => view! {
                        <div class="dir-flip" role="group" aria-label="Show">
                            <button type="button" aria-pressed=move || (!show_mark.get()).to_string() on:click=move |_| show_mark.set(false)>"Vector"</button>
                            <button type="button" aria-pressed=move || show_mark.get().to_string() on:click=move |_| show_mark.set(true)>"GPT Image"</button>
                        </div>
                    }.into_any(),
                    Some("making") | Some("queued") => view! { <span class="dir-badge working" role="status"><span class="dots"><i></i><i></i><i></i></span>"GPT Image is drawing"</span> }.into_any(),
                    Some("failed") => view! { <span class="dir-badge bad">"Not drawn yet"</span> }.into_any(),
                    _ => ().into_any(),
                }}
            </div>
            {mark.clone().filter(|m| m.status == "failed" && !m.handoff.is_empty()).map(|m| view! { <ByHand mark=m added=added/> })}
            <header class="dir-head">
                <span class="dir-no">{format!("{:02}", i + 1)}</span>
                <h2 id=format!("dh-{i}")>{d.title.clone()}</h2>
                <span class="dir-arch">{format!("{} · {}", d.archetype, d.concept)}</span>
            </header>
            {(!d.motif.is_empty()).then(|| view! { <p class="dir-idea"><Icon name="sparkle" size=14/><span>"Idea for a custom mark: "</span>{d.motif.clone()}</p> })}
            <div class="dir-context" aria-label="In use">
                <figure class="ctx sign"><span class="awning" aria-hidden="true"></span>{d.reversed.clone().map(|s| view! { <img src=s alt=""/> })}<figcaption>"Shopfront"</figcaption></figure>
                <figure class="ctx app">{d.icon.clone().map(|s| view! { <img src=s alt=""/> })}<figcaption>"App icon"</figcaption></figure>
                <figure class="ctx card">{d.logo.clone().map(|s| view! { <img src=s alt=""/> })}<figcaption>"Card"</figcaption></figure>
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
                <button type="button" class="heart" aria-pressed=move || fav().to_string() aria-label=format!("Favourite {}", d.title)
                    on:click=move |_| {
                        let now = fav();
                        sfx::play(if now { Sfx::Back } else { Sfx::Heart });
                        favourite.set(if now { None } else { Some(id.get_value()) });
                    }>
                    <svg viewBox="0 0 24 24" width="20" height="20" aria-hidden="true"><path d="M12 20.5l-7.6-7.6a4.6 4.6 0 0 1 6.5-6.5l1.1 1.1 1.1-1.1a4.6 4.6 0 0 1 6.5 6.5z"/></svg>
                </button>
                {(ai.get_untracked() && mark.as_ref().is_none_or(|m| m.status == "failed")).then(|| view! {
                    <button type="button" class="btn ghost small" on:click=move |_| draw.run(id.get_value())><Icon name="sparkle" size=14/>
                        {if mark.is_some() { "Try drawing again" } else { "Draw with GPT Image" }}</button>
                })}
                <button type="button" class="btn primary small" on:click=move |_| { sfx::play(Sfx::Coin); confirm.set(Some(id.get_value())) }>"Make this my brand"</button>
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
    view! {
        <section class="disc-card disc-done" role="status">
            <div class="confetti" aria-hidden="true">{(0..14).map(|i| view! { <i style=format!("--k:{i}")></i> }).collect_view()}</div>
            <p class="disc-eyebrow">"Brand set"</p>
            <h1 class="disc-title">"That's your brand."</h1>
            <p class="disc-lede">{move || disc.with(|d| d.as_ref().map(|d| d.status.clone()).unwrap_or_default())}</p>
            <div class="disc-actions">
                <a class="btn ghost" href="/assets">"See the files"</a>
                <a class="btn primary" href="/brand">"Open my brand"</a>
            </div>
        </section>
    }
}
