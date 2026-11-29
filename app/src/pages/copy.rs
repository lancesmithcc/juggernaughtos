//! Copy Final Pass suggestions: the old words and the suggested ones side by
//! side, with what changed marked, and Accept / Decline for each.

use crate::api::{decide_copy, AssetCard, CopyReviewView};
use leptos::prelude::*;

/// Word-level diff: (-1 removed | 0 same | 1 added, text).
pub fn word_diff(a: &str, b: &str) -> Vec<(i8, String)> {
    let x: Vec<&str> = a.split_inclusive(' ').collect();
    let y: Vec<&str> = b.split_inclusive(' ').collect();
    let (n, m) = (x.len(), y.len());
    if n * m > 40_000 {
        return vec![(-1, a.to_string()), (1, b.to_string())];
    }
    let mut l = vec![vec![0u16; m + 1]; n + 1];
    for i in (0..n).rev() {
        for j in (0..m).rev() {
            l[i][j] = if x[i].trim_end() == y[j].trim_end() { l[i + 1][j + 1] + 1 } else { l[i + 1][j].max(l[i][j + 1]) };
        }
    }
    let mut out: Vec<(i8, String)> = Vec::new();
    let mut push = |k: i8, s: &str| match out.last_mut() {
        Some((lk, t)) if *lk == k => t.push_str(s),
        _ => out.push((k, s.to_string())),
    };
    let (mut i, mut j) = (0, 0);
    while i < n && j < m {
        if x[i].trim_end() == y[j].trim_end() {
            push(0, y[j]);
            i += 1;
            j += 1;
        } else if l[i + 1][j] >= l[i][j + 1] {
            push(-1, x[i]);
            i += 1;
        } else {
            push(1, y[j]);
            j += 1;
        }
    }
    for s in &x[i..] {
        push(-1, s);
    }
    for s in &y[j..] {
        push(1, s);
    }
    out
}

/// The suggestions of one review. `done` gets any post remade with accepted words.
#[component]
pub fn CopySuggestions(review: CopyReviewView, done: Callback<Vec<AssetCard>>) -> impl IntoView {
    let busy = RwSignal::new(false);
    let msg = RwSignal::new(None::<String>);
    let rid = review.id.clone();
    let decide = move |item: String, accept: bool| {
        busy.set(true);
        msg.set(None);
        let rid = rid.clone();
        leptos::task::spawn_local(async move {
            match decide_copy(rid, item, accept).await {
                Ok(made) => done.run(made),
                Err(e) => msg.set(Some(e.to_string().replace("error running server function: ", ""))),
            }
            busy.set(false);
        });
    };
    let decide = StoredValue::new(decide);
    let rid2 = review.id.clone();
    let rewrite = move |item: String| {
        busy.set(true);
        msg.set(None);
        let rid = rid2.clone();
        leptos::task::spawn_local(async move {
            match crate::api::ai_rewrite_copy(rid, item).await {
                Ok(()) => done.run(vec![]),
                Err(e) => msg.set(Some(e.to_string().replace("error running server function: ", ""))),
            }
            busy.set(false);
        });
    };
    let rewrite = StoredValue::new(rewrite);
    view! {
        <div class="copy-pass">
            <p class="copy-pass-h"><strong>"Copy suggestions"</strong>
                <span class="hint">" · names, prices, dates and links are never changed"</span></p>
            <ul class="copy-items">
                {review.items.into_iter().map(|i| {
                    let edits = i.before != i.after;
                    let (a, d, w) = (i.id.clone(), i.id.clone(), i.id.clone());
                    let can_rewrite = (i.decision == "open" || i.decision == "note") && !i.id.starts_with('a');
                    let diff = word_diff(&i.before, &i.after);
                    view! {
                        <li class="copy-item" data-decision=i.decision.clone()>
                            <p class="copy-field">{i.field.clone()}</p>
                            {if edits {
                                view! {
                                    <p class="copy-diff bf-b">{diff.into_iter().map(|(k, t)| match k {
                                        -1 => view! { <del>{t}</del> }.into_any(),
                                        1 => view! { <ins>{t}</ins> }.into_any(),
                                        _ => view! { <span>{t}</span> }.into_any(),
                                    }).collect_view()}</p>
                                }.into_any()
                            } else {
                                view! { <p class="copy-diff bf-b">{i.before.clone()}</p> }.into_any()
                            }}
                            {(!i.reasons.is_empty()).then(|| view! { <ul class="copy-why">{i.reasons.iter().map(|r| view! { <li>{r.clone()}</li> }).collect_view()}</ul> })}
                            {(!i.flags.is_empty()).then(|| view! { <ul class="copy-flags">{i.flags.iter().map(|f| view! { <li>{f.clone()}</li> }).collect_view()}</ul> })}
                            {match i.decision.as_str() {
                                "open" => view! {
                                    <div class="row-actions">
                                        <button type="button" class="btn primary small" disabled=move || busy.get() on:click=move |_| decide.with_value(|f| f(a.clone(), true))>"Accept"</button>
                                        <button type="button" class="btn ghost small" disabled=move || busy.get() on:click=move |_| decide.with_value(|f| f(d.clone(), false))>"Keep mine"</button>
                                        {can_rewrite.then(|| view! { <button type="button" class="btn ghost small" title="The connected AI rewrites it in your voice; names, prices, dates and links are checked and kept" disabled=move || busy.get() on:click=move |_| rewrite.with_value(|f| f(w.clone()))>"Rewrite with AI"</button> })}
                                    </div>
                                }.into_any(),
                                "note" => view! {
                                    <div class="row-actions">
                                        <p class="hint">"A note: change it in chat, or"</p>
                                        <button type="button" class="btn ghost small" disabled=move || busy.get() on:click=move |_| rewrite.with_value(|f| f(w.clone()))>"Rewrite with AI"</button>
                                    </div>
                                }.into_any(),
                                "accepted" => view! { <p class="hint">"Accepted"</p> }.into_any(),
                                "declined" => view! { <p class="hint">"Kept as written"</p> }.into_any(),
                                _ => view! { <p class="hint">"Already decided"</p> }.into_any(),
                            }}
                        </li>
                    }
                }).collect_view()}
            </ul>
            {move || msg.get().map(|m| view! { <p class="error" role="alert">{m}</p> })}
        </div>
    }
}

#[cfg(test)]
mod tests {
    #[test]
    fn diff_marks_only_what_changed() {
        let d = super::word_diff("We really care about bread.", "We care about bread.");
        assert_eq!(d, vec![(0, "We ".to_string()), (-1, "really ".to_string()), (0, "care about bread.".to_string())]);
    }
}
