//! Brand Image Sets: brief → editable list → approve → a queue that makes them one
//! at a time, with retry and resume per image.

use crate::api::{
    approve_image_set, create_image_set, generate_image_set_item, get_image_set, image_set_direction, list_image_sets, pause_image_set, save_image_set_items, ImageSetBrief,
    ImageSetItemView, ImageSetView,
};
use crate::icons::Icon;
use leptos::prelude::*;
use leptos_router::hooks::{use_navigate, use_query_map};
use std::time::Duration;

fn msg(e: ServerFnError) -> String {
    e.to_string().replace("error running server function: ", "")
}

const USES: [&str; 6] = ["Website", "Social", "Print", "Ads", "Email", "Slides"];
const KINDS: [(&str, &str); 5] = [("photo", "Photo"), ("illustration", "Illustration"), ("character", "Character"), ("graphic", "Graphic"), ("texture", "Texture")];
const FORMATS: [(&str, &str); 3] = [("landscape", "Landscape 3:2"), ("square", "Square"), ("portrait", "Portrait 2:3")];

/// The owner's image categories (id, name), for the kind pickers.
#[derive(Clone, Copy)]
struct Categories(RwSignal<Vec<(String, String)>>);

impl Categories {
    /// Their categories, or the built-in kinds before they've loaded.
    fn options(&self) -> Vec<(String, String)> {
        let c = self.0.get();
        if c.is_empty() { KINDS.iter().map(|(v, l)| (v.to_string(), l.to_string())).collect() } else { c }
    }
    fn name(&self, id: &str) -> String {
        self.options().into_iter().find(|(v, _)| v == id).map(|(_, l)| l).unwrap_or_else(|| id.replace('-', " "))
    }
}

#[component]
pub fn ImageSetsPage() -> impl IntoView {
    let id = move || use_query_map().with(|q| q.get("id"));
    let cats = Categories(RwSignal::new(vec![]));
    provide_context(cats);
    Effect::new(move |prev: Option<()>| {
        if prev.is_none() {
            leptos::task::spawn_local(async move {
                if let Ok(list) = crate::api::style_refs().await {
                    let _ = cats.0.try_set(list.into_iter().filter(|r| r.role != "main").map(|r| (r.role, r.label)).collect());
                }
            });
        }
    });
    view! {
        <section class="panel image-sets">
            <crate::pages::panels::SectionPlate no="" title="Image set" lede="Plan a whole set of brand images at once: say where they'll be used and what they show, check the list, then they're made one at a time."/>
            {move || match id() {
                Some(id) => view! { <SetView id=id/> }.into_any(),
                None => view! { <NewSet/> }.into_any(),
            }}
        </section>
    }
}

#[component]
fn NewSet() -> impl IntoView {
    let uses = RwSignal::new(vec!["Website".to_string()]);
    let subjects = RwSignal::new(String::new());
    let graphics = RwSignal::new(String::new());
    let direction = RwSignal::new(String::new());
    // "Make a set" from a category in Brand arrives with ?category=<id>.
    let category = RwSignal::new(use_query_map().with_untracked(|q| q.get("category")).unwrap_or_default());
    let cats = expect_context::<Categories>();
    let busy = RwSignal::new(false);
    let error = RwSignal::new(None::<String>);
    let sets = Resource::new(|| (), |_| list_image_sets());
    Effect::new(move |prev: Option<()>| {
        if prev.is_none() {
            leptos::task::spawn_local(async move {
                if let Ok(d) = image_set_direction().await {
                    if direction.try_with_untracked(String::is_empty) == Some(true) {
                        direction.set(d);
                    }
                }
            });
        }
    });
    let navigate = use_navigate();
    let draft = move |_| {
        busy.set(true);
        error.set(None);
        let brief = ImageSetBrief {
            uses: uses.get_untracked(),
            subjects: subjects.get_untracked(),
            graphics: graphics.get_untracked(),
            direction: direction.get_untracked(),
            category: Some(category.get_untracked()).filter(|c| !c.is_empty()),
        };
        let navigate = navigate.clone();
        leptos::task::spawn_local(async move {
            match create_image_set(brief).await {
                Ok(set) => navigate(&format!("/image-sets?id={}", set.id), Default::default()),
                Err(e) => error.set(Some(msg(e))),
            }
            busy.set(false);
        });
    };
    view! {
        <form class="set-brief" on:submit=|ev| ev.prevent_default()>
            <fieldset>
                <legend>"Where will these images be used?"</legend>
                <div class="chips">
                    {USES.iter().map(|u| {
                        let u = u.to_string();
                        let u2 = u.clone();
                        let on = move || uses.with(|v| v.contains(&u2));
                        view! { <button type="button" class="chip" class:on=on.clone() aria-pressed=move || on().to_string()
                            on:click=move |_| uses.update(|v| if let Some(i) = v.iter().position(|x| x == &u) { v.remove(i); } else { v.push(u.clone()); })>{u.clone()}</button> }
                    }).collect_view()}
                </div>
            </fieldset>
            <label>"Image category"
                <select prop:value=move || category.get() on:change=move |ev| category.set(event_target_value(&ev))>
                    <option value="">"Any of my categories"</option>
                    {move || cats.options().into_iter().map(|(v, l)| { let sel = category.with(|c| *c == v); view! { <option value=v selected=sel>{l}</option> } }).collect_view()}
                </select>
            </label>
            <label>"Scenes and subjects (one per line)"
                <textarea rows="4" placeholder="Hands packing jars at the market\nThe crock on the kitchen counter\nA family picnic with a jar of dills"
                    prop:value=move || subjects.get() on:input=move |ev| subjects.set(event_target_value(&ev))></textarea>
            </label>
            <label>"Illustrations or graphics (one per line, optional)"
                <textarea rows="3" placeholder="A dill sprig pattern for packaging\nA simple map of our delivery area"
                    prop:value=move || graphics.get() on:input=move |ev| graphics.set(event_target_value(&ev))></textarea>
            </label>
            <label>"The look (from your brand; change anything)"
                <textarea rows="3" prop:value=move || direction.get() on:input=move |ev| direction.set(event_target_value(&ev))></textarea>
            </label>
            {move || error.get().map(|e| view! { <p class="hint err" role="alert">{e}</p> })}
            <div class="row-actions">
                <button type="button" class="btn primary" disabled=move || busy.get() on:click=draft>
                    <Icon name="sparkle" size=16/>{move || if busy.get() { "Planning the list…" } else { "Draft the list" }}</button>
            </div>
            <p class="hint">"Nothing is made until you approve the list."</p>
        </form>
        <Suspense fallback=|| ()>
            {move || Suspend::new(async move {
                let list = sets.await.unwrap_or_default();
                (!list.is_empty()).then(|| view! {
                    <h2 class="section-h">"Your image sets"</h2>
                    <ul class="set-list">{list.into_iter().map(|(id, title, status)| view! {
                        <li><a href=format!("/image-sets?id={id}")>{title}</a><span class=format!("set-pill s-{status}")>{status_label(&status)}</span></li>
                    }).collect_view()}</ul>
                })
            })}
        </Suspense>
    }
}

fn status_label(s: &str) -> &'static str {
    match s {
        "draft" => "List to check",
        "running" => "Making",
        "paused" => "Paused",
        "done" => "Done",
        "queued" => "Queued",
        "making" => "Making now",
        "failed" => "Not made",
        "planned" => "Planned",
        _ => "",
    }
}

#[component]
fn SetView(id: String) -> impl IntoView {
    let id = StoredValue::new(id);
    let set = RwSignal::new(None::<ImageSetView>);
    let edit = RwSignal::new(Vec::<ImageSetItemView>::new());
    let error = RwSignal::new(None::<String>);
    let busy = RwSignal::new(false);
    // Also runs from a timer: the page may be gone by then, so only `try_` reads.
    let load = move || {
        let Some(sid) = id.try_get_value() else { return };
        leptos::task::spawn_local(async move {
            match get_image_set(sid).await {
                Ok(s) => {
                    if s.status == "draft" && edit.try_with_untracked(|e| e.is_empty()) == Some(true) {
                        edit.set(s.items.clone());
                    }
                    set.set(Some(s));
                }
                Err(e) => error.set(Some(msg(e))),
            }
        });
    };
    Effect::new(move |prev: Option<()>| {
        if prev.is_none() {
            load();
        }
    });
    // Follow the queue while it works.
    Effect::new(move |_| {
        let live = set.with(|s| s.as_ref().is_some_and(|s| s.status == "running" || (s.status == "paused" && s.resume_at.is_some())));
        if live {
            set_timeout(load, Duration::from_secs(4));
        }
    });
    let save_then = move |approve: bool| {
        busy.set(true);
        error.set(None);
        let items = serde_json::to_string(&edit.get_untracked()).unwrap_or_default();
        leptos::task::spawn_local(async move {
            let r = match save_image_set_items(id.get_value(), items).await {
                Ok(s) if approve => approve_image_set(s.id).await,
                other => other,
            };
            match r {
                Ok(s) => {
                    edit.set(s.items.clone());
                    set.set(Some(s));
                }
                Err(e) => error.set(Some(msg(e))),
            }
            busy.set(false);
        });
    };
    let act = move |f: std::pin::Pin<Box<dyn std::future::Future<Output = Result<ImageSetView, ServerFnError>>>>| {
        error.set(None);
        leptos::task::spawn_local(async move {
            match f.await {
                Ok(s) => set.set(Some(s)),
                Err(e) => error.set(Some(msg(e))),
            }
        });
    };
    view! {
        {move || error.get().map(|e| view! { <p class="hint err" role="alert">{e}</p> })}
        {move || set.get().map(|s| {
            let status = s.status.clone();
            let total: i64 = s.items.iter().map(|i| i.quantity).sum();
            let made: usize = s.items.iter().map(|i| i.assets.len()).sum();
            view! {
                <header class="set-head">
                    <h2>{s.title.clone()}</h2>
                    <span class=format!("set-pill s-{status}")>{status_label(&status)}</span>
                    {(status != "draft").then(|| view! { <span class="hint">{format!("{made} of {total} made")}</span> })}
                    {(status == "running").then(|| view! { <button type="button" class="btn ghost small" on:click=move |_| act(Box::pin(pause_image_set(id.get_value(), true)))>"Pause"</button> })}
                    {(status == "paused").then(|| view! { <button type="button" class="btn primary small" on:click=move |_| act(Box::pin(pause_image_set(id.get_value(), false)))>"Resume"</button> })}
                </header>
                {(!s.note.is_empty()).then(|| view! { <p class="set-note" role="status">{s.note.clone()}</p> })}
                {if status == "draft" {
                    view! { <DraftList edit=edit/> }.into_any()
                } else {
                    view! {
                        <ul class="set-items">{s.items.iter().cloned().map(|i| {
                            let item = i.id.clone();
                            let action = match i.status.as_str() {
                                "failed" => Some("Try again"),
                                "done" if i.assets.len() < 4 => Some("One more"),
                                _ => None,
                            };
                            view! {
                                <li class=format!("set-item s-{}", i.status)>
                                    <div class="set-item-head">
                                        <span class="set-kind">{expect_context::<Categories>().name(&i.kind)}</span>
                                        <strong>{i.purpose.clone()}</strong>
                                        <span class=format!("set-pill s-{}", i.status)>{status_label(&i.status)}</span>
                                    </div>
                                    <p>{i.subject.clone()}</p>
                                    {(!i.note.is_empty()).then(|| view! { <p class="hint err">{i.note.clone()}</p> })}
                                    <div class="set-thumbs">
                                        {i.assets.iter().map(|a| view! {
                                            <a href=format!("/files/asset/{a}") target="_blank" rel="noopener" data-lightbox="" data-title=i.subject.clone()><img src=format!("/files/asset/{a}") alt="" loading="lazy"/></a>
                                        }).collect_view()}
                                        {(0..(i.quantity as usize).saturating_sub(i.assets.len())).map(|_| view! { <span class="set-slot" aria-hidden="true"></span> }).collect_view()}
                                    </div>
                                    {action.map(|label| view! {
                                        <button type="button" class="btn ghost small" on:click=move |_| act(Box::pin(generate_image_set_item(item.clone())))><Icon name="sparkle" size=14/>{label}</button>
                                    })}
                                </li>
                            }
                        }).collect_view()}</ul>
                        <p class="hint">"Finished images are in Assets for review, like any other image. A retry or resume never makes a finished one again."</p>
                    }.into_any()
                }}
                {(status == "draft").then(|| view! {
                    <div class="row-actions">
                        <button type="button" class="btn ghost" disabled=move || busy.get() on:click=move |_| save_then(false)>"Save the list"</button>
                        <button type="button" class="btn primary" disabled=move || busy.get() || edit.with(|e| e.is_empty()) on:click=move |_| save_then(true)>
                            {move || format!("Approve and make {} images", edit.with(|e| e.iter().map(|i| i.quantity.clamp(1, 4)).sum::<i64>()))}</button>
                    </div>
                })}
            }
        })}
    }
}

/// The list before approval: every field editable, entries added and removed.
#[component]
fn DraftList(edit: RwSignal<Vec<ImageSetItemView>>) -> impl IntoView {
    let cats = expect_context::<Categories>();
    let field = move |k: usize, f: fn(&mut ImageSetItemView, String)| move |ev: leptos::ev::Event| {
        let v = event_target_value(&ev);
        edit.update(|e| if let Some(i) = e.get_mut(k) { f(i, v) });
    };
    view! {
        <ol class="set-draft">
            {move || edit.get().into_iter().enumerate().map(|(k, i)| view! {
                <li class="set-row">
                    <select aria-label="Category" on:change=field(k, |i, v| i.kind = v)>
                        {cats.options().into_iter().map(|(v, l)| { let sel = i.kind == v; view! { <option value=v selected=sel>{l}</option> } }).collect_view()}
                    </select>
                    <input aria-label="What it's for" placeholder="Homepage hero" prop:value=i.purpose.clone() on:change=field(k, |i, v| i.purpose = v)/>
                    <textarea aria-label="What it shows" rows="2" prop:value=i.subject.clone() on:change=field(k, |i, v| i.subject = v)></textarea>
                    <select aria-label="Format" on:change=field(k, |i, v| i.format = v)>
                        {FORMATS.iter().map(|(v, l)| view! { <option value=*v selected=i.format == *v>{*l}</option> }).collect_view()}
                    </select>
                    <input aria-label="How many" type="number" min="1" max="4" prop:value=i.quantity.to_string()
                        on:change=field(k, |i, v| i.quantity = v.parse().unwrap_or(1))/>
                    <button type="button" class="icon-btn" aria-label="Remove this entry" on:click=move |_| edit.update(|e| { if k < e.len() { e.remove(k); } })><Icon name="close" size=16/></button>
                </li>
            }).collect_view()}
        </ol>
        <button type="button" class="btn ghost small" on:click=move |_| edit.update(|e| e.push(ImageSetItemView { kind: "photo".into(), format: "landscape".into(), quantity: 1, ..Default::default() }))>
            <Icon name="plus" size=14/>"Add an entry"</button>
    }
}
