//! High / low rating with a note on what's good or what isn't. Shared by Assets
//! and brand discovery; the notes steer what Juggernaught makes next.

use crate::api::rate;
use crate::icons::Icon;
use leptos::prelude::*;

/// What to ask after a rating.
pub fn note_prompt(score: i8) -> &'static str {
    if score > 0 {
        "What's good about it?"
    } else {
        "What's not working?"
    }
}

pub fn note_placeholder(score: i8) -> &'static str {
    if score > 0 {
        "The bold colour, the hand-drawn letters"
    } else {
        "Too busy, the font feels cold"
    }
}

/// Thumbs up / down, then a short note. Clicking the chosen thumb again clears it.
#[component]
pub fn RateBar(#[prop(into)] target: String, #[prop(default = 0)] score: i8, #[prop(default = String::new())] note: String) -> impl IntoView {
    let target = StoredValue::new(target);
    let score = RwSignal::new(score);
    let note = RwSignal::new(note);
    let open = RwSignal::new(false);
    let saved = RwSignal::new(false);
    let error = RwSignal::new(None::<String>);
    let send = move || {
        let (t, s, n) = (target.get_value(), score.get_untracked(), note.get_untracked());
        error.set(None);
        leptos::task::spawn_local(async move {
            match rate(t, s, n).await {
                Ok(()) => saved.set(true),
                Err(e) => error.set(Some(e.to_string().trim_start_matches("error running server function: ").to_string())),
            }
        });
    };
    let pick = move |s: i8| {
        saved.set(false);
        if score.get_untracked() == s {
            score.set(0);
            open.set(false);
            note.set(String::new());
        } else {
            score.set(s);
            open.set(true);
        }
        send();
    };
    view! {
        <div class="rate" role="group" aria-label="Rate it">
            <div class="rate-row">
                <span class="rate-label">"Rate it"</span>
                <button type="button" class="rate-btn up" aria-pressed=move || (score.get() > 0).to_string() aria-label="High" title="High: more like this"
                    on:click=move |_| pick(1)><Icon name="thumb-up" size=16/></button>
                <button type="button" class="rate-btn down" aria-pressed=move || (score.get() < 0).to_string() aria-label="Low" title="Low: less like this"
                    on:click=move |_| pick(-1)><Icon name="thumb-down" size=16/></button>
                {move || (score.get() != 0 && !open.get()).then(|| view! {
                    <button type="button" class="rate-edit" on:click=move |_| open.set(true)>
                        {move || if note.with(|n| n.trim().is_empty()) { "Add a note".to_string() } else { format!("“{}”", note.get()) }}
                    </button>
                })}
            </div>
            {move || (open.get() && score.get() != 0).then(|| view! {
                <form class="rate-note" on:submit=move |ev| { ev.prevent_default(); open.set(false); send(); }>
                    <label>{move || note_prompt(score.get())}
                        <input maxlength="300" placeholder=move || note_placeholder(score.get())
                            prop:value=move || note.get() on:input=move |ev| { saved.set(false); note.set(event_target_value(&ev)); }/>
                    </label>
                    <button type="submit" class="btn ghost small">"Save"</button>
                </form>
            })}
            {move || saved.get().then(|| view! { <span class="rate-saved" role="status">"Noted. It steers what we make next."</span> })}
            {move || error.get().map(|e| view! { <p class="hint err" role="alert">{e}</p> })}
        </div>
    }
}
