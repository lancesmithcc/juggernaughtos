//! Sidebar panels. Everything here is also doable from chat; panels are for looking.

use crate::api::{codex_images_ready, publish_site_anyway, image_settings, save_image_settings, get_site, publish_site, rollback_site, get_brand, get_providers, get_security, get_sign_in_methods, get_standards, get_suite, get_tools, save_provider_settings};
use crate::pages::account::{AddPasskey, RegenerateRecovery, TotpEnroll};
use leptos::prelude::*;

/// A manual section: the brand-colour plate with its number, then the page.
#[component]
pub fn Panel(no: &'static str, title: &'static str, lede: &'static str, children: Children) -> impl IntoView {
    view! {
        <section class="panel">
            <SectionPlate no=no title=title lede=lede/>
            {children()}
        </section>
    }
}

#[component]
pub fn SectionPlate(no: &'static str, title: &'static str, lede: &'static str) -> impl IntoView {
    view! {
        <header class="panel-head">
            <div class="plate"><span class="plate-no" aria-hidden="true">{no}</span><h1>{title}</h1>
                <crate::icons::Icon name=crate::icons::section_icon(no) size=120 stroke=1.25 class="plate-art"/>
            </div>
            <p>{lede}</p>
        </header>
    }
}

/// The business's people: saved once, used for every email signature and card.
#[component]
fn People() -> impl IntoView {
    use crate::api::{list_people, remove_person, save_person, PersonView};
    let people = Resource::new(|| (), |_| list_people());
    let editing = RwSignal::new(None::<PersonView>);
    let error = RwSignal::new(None::<String>);
    let busy = RwSignal::new(false);
    let save = move || {
        let Some(p) = editing.get_untracked() else { return };
        busy.set(true);
        error.set(None);
        leptos::task::spawn_local(async move {
            match save_person(p).await {
                Ok(_) => {
                    editing.set(None);
                    people.refetch();
                }
                Err(e) => error.set(Some(e.to_string().replace("error running server function: ", ""))),
            }
            busy.set(false);
        });
    };
    let remove = move |id: String| {
        leptos::task::spawn_local(async move {
            match remove_person(id).await {
                Ok(()) => people.refetch(),
                Err(e) => error.set(Some(e.to_string().replace("error running server function: ", ""))),
            }
        });
    };
    let ask = |what: &str, name: &str| {
        let text = format!("Make {what} for {name}");
        let enc: String = text.bytes().map(|b| match b { b'A'..=b'Z' | b'a'..=b'z' | b'0'..=b'9' => (b as char).to_string(), _ => format!("%{b:02X}") }).collect();
        format!("/?ask={enc}")
    };
    let input = move |label: &'static str, get: fn(&PersonView) -> String, set: fn(&mut PersonView, String), kind: &'static str| view! {
        <label>{label}
            <input type=kind prop:value=move || editing.with(|e| e.as_ref().map(get).unwrap_or_default())
                on:input=move |ev| { let v = event_target_value(&ev); editing.update(|e| if let Some(e) = e { set(e, v) }) }/>
        </label>
    };
    view! {
        <p class="hint">"Save each person once: every email signature and business card uses their details. Ask in chat, or use the buttons."</p>
        <Suspense fallback=|| view! { <div class="skeleton"></div> }>
            {move || Suspend::new(async move {
                let list = people.await.unwrap_or_default();
                view! {
                    <ul class="people">
                        {list.into_iter().map(|p| {
                            let (sig, card) = (ask("an email signature", &p.name), ask("a business card", &p.name));
                            let (p2, id) = (p.clone(), p.id.clone());
                            view! {
                                <li class="person">
                                    <div class="person-who"><strong>{p.name.clone()}</strong>{(!p.role.is_empty()).then(|| view! { <span>{p.role.clone()}</span> })}</div>
                                    <p class="person-contact">{[p.email.clone(), p.phone.clone(), p.website.clone()].into_iter().filter(|x| !x.is_empty()).collect::<Vec<_>>().join(" · ")}</p>
                                    <div class="row-actions">
                                        <a class="btn ghost small" href=sig>"Email signature"</a>
                                        <a class="btn ghost small" href=card>"Business card"</a>
                                        <button type="button" class="btn ghost small" on:click=move |_| editing.set(Some(p2.clone()))>"Edit"</button>
                                        <button type="button" class="btn ghost small discard" on:click=move |_| remove(id.clone())>"Remove"</button>
                                    </div>
                                </li>
                            }
                        }).collect_view()}
                    </ul>
                }
            })}
        </Suspense>
        {move || match editing.get().is_some() {
            true => view! {
                <form class="person-form" on:submit=move |ev| { ev.prevent_default(); save(); }>
                    <div class="fields two">
                        {input("Name", |p| p.name.clone(), |p, v| p.name = v, "text")}
                        {input("Role", |p| p.role.clone(), |p, v| p.role = v, "text")}
                        {input("Email", |p| p.email.clone(), |p, v| p.email = v, "email")}
                        {input("Phone", |p| p.phone.clone(), |p, v| p.phone = v, "tel")}
                        {input("Website", |p| p.website.clone(), |p, v| p.website = v, "text")}
                        {input("Address", |p| p.address.clone(), |p, v| p.address = v, "text")}
                    </div>
                    {move || error.get().map(|e| view! { <p class="hint err" role="alert">{e}</p> })}
                    <div class="row-actions">
                        <button type="submit" class="btn primary small" disabled=move || busy.get()>"Save"</button>
                        <button type="button" class="btn ghost small" on:click=move |_| { error.set(None); editing.set(None) }>"Cancel"</button>
                    </div>
                </form>
            }.into_any(),
            false => view! { <button type="button" class="btn ghost small" on:click=move |_| editing.set(Some(PersonView::default()))><crate::icons::Icon name="plus" size=14/>"Add a person"</button> }.into_any(),
        }}
    }
}

#[component]
pub fn BrandPanel() -> impl IntoView {
    let brand = Resource::new(|| (), |_| get_brand());
    view! {
        <Panel no="4" title="Brand" lede="Your standards. Every asset and page is checked against these before it's final.">
            <Suspense fallback=|| view! { <div class="skeleton"></div> }>
                {move || Suspend::new(async move {
                    brand.await.map(|b| view! {
                        <div class="brand-tweak">
                            <p class="hint">"Want something different? Say it in plain words: “a deeper green”, “Fraunces for headings”, “never say solutions”. Each change is saved as a new version you can undo."</p>
                            <a class="btn primary small" href="/?tweak=brand"><crate::icons::Icon name="sparkle" size=14/>"Tweak the brand in chat"</a>
                        </div>
                        <nav class="manual-toc" aria-label="On this page">
                            {[("logo", "Logo"), ("colour", "Colour"), ("type", "Type"), ("space", "Spacing"), ("voice", "Voice"), ("imagery", "Imagery"), ("style", "Style references"), ("in-use", "In use")]
                                .into_iter().map(|(id, l)| view! { <a href=format!("#m-{id}")>{l}</a> }).collect_view()}
                        </nav>
                        {match b.logo.clone() {
                            Some(logo) => view! {
                                <h2 class="section-h" id="m-logo">"Your logo"</h2>
                                <div class="brand-logo">
                                    <a class="brand-logo-art" href=logo.url.clone() target="_blank" rel="noopener" data-lightbox="" data-title=format!("{} logo", b.name)>
                                        <img src=logo.preview_url.clone().unwrap_or_else(|| logo.url.clone()) alt=format!("{} logo", b.name)/>
                                    </a>
                                    <div class="brand-logo-files">
                                        <p class="hint">"Used on your website header, favicon and everything I make. Download the file you need:"</p>
                                        <ul class="logo-files">
                                            {b.logo_files.iter().map(|f| {
                                                let label = f.title.rsplit(" · ").next().unwrap_or(&f.title).to_string();
                                                view! { <li><a class="btn ghost small" download="" rel="external" href=format!("{}/download", f.url)>{label}</a></li> }
                                            }).collect_view()}
                                        </ul>
                                    </div>
                                </div>
                                <p class="logo-redo">
                                    <a class="btn primary small" href="/discover?tweak=" title="Five new takes on this logo to swipe through"><crate::icons::Icon name="sparkle" size=14/>"Tweak the logo"</a>
                                    <a class="btn ghost small" href="/discover?new=1" title="Start over: a new interview, new logos, new colours and type">"Full Re-Brand"</a>
                                </p>
                            }.into_any(),
                            None => view! {
                                <section class="discover-cta">
                                    <h2 class="section-h" id="m-logo">"Find your look"</h2>
                                    <p class="hint">"Answer twelve quick this-or-thats and get five logo directions, each with its own colours, type and voice. Pick one and it becomes your brand."</p>
                                    <a class="btn primary" href="/discover">"Start brand discovery"</a>
                                </section>
                            }.into_any(),
                        }}
                        <Manual b=b.clone() reload=Callback::new(move |_| brand.refetch())/>
                        <details class="raw"><summary>"Machine-readable standards (DESIGN.md)"</summary><pre>{b.design_md}</pre></details>
                    })
                })}
            </Suspense>
            <h2 class="section-h" id="m-style">"Image categories and style references"</h2>
            <StyleReferences/>
            <h2 class="section-h">"People"</h2>
            <People/>
            <h2 class="section-h">"Back up or move your brand"</h2>
            <crate::pages::portable::BrandBackup/>
        </Panel>
    }
}

/// A link that opens Chat with this request in the composer (percent-encoded).
pub fn ask_link(text: &str) -> String {
    let enc: String = text
        .bytes()
        .map(|b| match b {
            b'A'..=b'Z' | b'a'..=b'z' | b'0'..=b'9' | b'-' | b'_' | b'.' | b'~' => (b as char).to_string(),
            _ => format!("%{b:02X}"),
        })
        .collect();
    format!("/?ask={enc}")
}

const BASES: [(&str, &str); 5] = [("photo", "Photo"), ("illustration", "Illustration"), ("character", "Character"), ("graphic", "Graphic"), ("texture", "Texture")];

/// The owner's image categories, each with its style reference, and the main look
/// above them: add, rename, remove; make one, a set or a clip from each.
#[component]
fn StyleReferences() -> impl IntoView {
    let refs = Resource::new(|| (), |_| crate::api::style_refs());
    let media = Resource::new(|| (), |_| crate::api::media_settings());
    let msg = RwSignal::new(None::<String>);
    let editing = RwSignal::new(None::<String>);
    let removing = RwSignal::new(None::<String>);
    let (new_name, new_base, new_notes) = (RwSignal::new(String::new()), RwSignal::new("illustration".to_string()), RwSignal::new(String::new()));
    let edit_name = RwSignal::new(String::new());
    let edit_notes = RwSignal::new(String::new());
    // Style notes of a reference being edited: (role, text).
    let style_edit = RwSignal::new(None::<(String, String)>);
    let lightbox = use_context::<crate::app::LightboxCtx>();
    let slots = use_context::<crate::pages::assets::StyleSlots>();
    let done = move |r: Result<Vec<crate::api::StyleRefView>, ServerFnError>| match r {
        Ok(_) => {
            msg.set(None);
            refs.refetch();
            if let Some(s) = slots {
                s.load();
            }
        }
        Err(e) => msg.set(Some(e.to_string().replace("error running server function: ", ""))),
    };
    let clear = move |role: String| leptos::task::spawn_local(async move { done(crate::api::clear_style_ref(role).await) });
    let remove = move |id: String| {
        removing.set(None);
        leptos::task::spawn_local(async move { done(crate::api::remove_image_category(id).await) })
    };
    let save_edit = move |id: String| {
        let (n, t) = (edit_name.get_untracked(), edit_notes.get_untracked());
        editing.set(None);
        leptos::task::spawn_local(async move { done(crate::api::update_image_category(id, n, t).await) })
    };
    let save_style_notes = move |role: String, text: String| {
        style_edit.set(None);
        leptos::task::spawn_local(async move { done(crate::api::set_style_notes(role, text).await) })
    };
    let add = move |_| {
        let (n, b, t) = (new_name.get_untracked(), new_base.get_untracked(), new_notes.get_untracked());
        leptos::task::spawn_local(async move {
            let r = crate::api::add_image_category(n, b, t).await;
            if r.is_ok() {
                new_name.set(String::new());
                new_notes.set(String::new());
            }
            done(r)
        });
    };
    view! {
        <p class="hint">"Your image categories. Every new image is drawn to match its category's style reference and the main one above them, so your pictures look like one family. The first approved image of a category sets its reference; until then its images are made one at a time, never in batches. To change a reference, open an approved image in Assets and choose Use as reference."</p>
        <Suspense fallback=|| view! { <div class="skeleton"></div> }>
            {move || Suspend::new(async move {
                let list = refs.await.unwrap_or_default();
                let video = media.await.map(|m| m.video_enabled).unwrap_or(false);
                view! {
                    <ul class="style-refs">
                        {list.into_iter().map(|r| {
                            let role = r.role.clone();
                            let main = role == "main";
                            let name = r.label.clone();
                            let base = BASES.iter().find(|(b, _)| *b == r.base).map(|(_, l)| *l).unwrap_or("");
                            let ask_one = if main { "Make a hero image that sets our style".to_string() } else { format!("Make one of our “{name}” images") };
                            let ask_clip = format!("Make a short video clip from our “{}” style reference", if main { "main".to_string() } else { name.clone() });
                            let has_ref = r.asset.is_some();
                            let (role_e, role_r, role_c, role_s) = (role.clone(), role.clone(), role.clone(), role.clone());
                            let (name_e, notes_e) = (name.clone(), r.notes.clone());
                            view! {
                                <li class="style-ref" data-main=main.to_string()>
                                    {
                                        // Opens with the category, how its style applies, its prompt seed and the prompt that made it.
                                        let category = (!main).then(|| {
                                            let base = if base.is_empty() { String::new() } else { format!(" · starts from {}", base.to_lowercase()) };
                                            let notes = if r.notes.trim().is_empty() { String::new() } else { format!("\n{}", r.notes.trim()) };
                                            ("Category".to_string(), format!("{}{base}{notes}", r.label))
                                        });
                                        let notes: Vec<(String, String)> = [
                                            category,
                                            r.asset.is_some().then(|| ("How this style applies".to_string(), if r.style_notes.trim().is_empty() { "Being written from the image… (or write your own with Edit notes)".to_string() } else { r.style_notes.clone() })),
                                            (!r.seed.trim().is_empty()).then(|| ("Prompt seed (added to every prompt here)".to_string(), r.seed.clone())),
                                            (!r.prompt.trim().is_empty()).then(|| ("The reference was made with this prompt".to_string(), r.prompt.clone())),
                                        ].into_iter().flatten().collect();
                                        let shots = r.asset.clone().map(|a| vec![crate::app::Shot { label: a.title.clone(), src: a.url.clone(), dark: false, media: crate::app::Media::Image, pdf: false }]).unwrap_or_default();
                                        let shown = crate::app::Shown { title: if main { "Main style".to_string() } else { format!("{} · style and prompt seed", r.label) }, shots, downloads: vec![], notes };
                                        let open = move |ev: leptos::ev::MouseEvent| if let Some(lb) = lightbox { ev.prevent_default(); lb.show(shown.clone()); };
                                        match r.asset.clone() {
                                            Some(a) => {
                                                let src = a.preview_url.clone().unwrap_or_else(|| a.url.clone());
                                                view! {
                                                    <a class="style-ref-art" href=a.url.clone() target="_blank" rel="noopener" title="See its style notes and prompt seed" on:click=open>
                                                        <img src=src alt=a.title.clone() loading="lazy"/>
                                                    </a>
                                                }.into_any()
                                            }
                                            None => view! {
                                                <button type="button" class="style-ref-art" title="See its prompt seed" on:click=open>
                                                    <crate::icons::Icon name="image" size=40 stroke=1.5/>
                                                </button>
                                            }.into_any(),
                                        }
                                    }
                                    {move || if editing.get().as_deref() == Some(role_e.as_str()) {
                                        let id = role_e.clone();
                                        view! {
                                            <input aria-label="Category name" prop:value=move || edit_name.get() on:input=move |ev| edit_name.set(event_target_value(&ev))/>
                                            <textarea aria-label="Notes" rows="3" placeholder="What these images are and how they look" prop:value=move || edit_notes.get() on:input=move |ev| edit_notes.set(event_target_value(&ev))></textarea>
                                            <div class="row-actions">
                                                <button type="button" class="btn primary small" on:click=move |_| save_edit(id.clone())>"Save"</button>
                                                <button type="button" class="btn ghost small" on:click=move |_| editing.set(None)>"Cancel"</button>
                                            </div>
                                        }.into_any()
                                    } else {
                                        view! {
                                            <h4>{name_e.clone()}{(!base.is_empty()).then(|| view! { <span class="style-ref-base">{base}</span> })}</h4>
                                            {(!notes_e.is_empty()).then(|| view! { <p class="style-ref-notes">{notes_e.clone()}</p> })}
                                        }.into_any()
                                    }}
                                    {r.asset.is_some().then(|| {
                                        let (role_n, notes_n) = (role.clone(), r.style_notes.clone());
                                        view! {
                                            {move || match style_edit.get().filter(|(x, _)| *x == role_n) {
                                                Some((_, text)) => {
                                                    let (id_s, id_w) = (role_n.clone(), role_n.clone());
                                                    view! {
                                                        <div class="style-ref-notes-edit">
                                                            <textarea rows="5" aria-label="How this style applies" prop:value=text on:input=move |ev| style_edit.update(|e| if let Some(e) = e { e.1 = event_target_value(&ev) })></textarea>
                                                            <div class="row-actions">
                                                                <button type="button" class="btn primary small" on:click=move |_| save_style_notes(id_s.clone(), style_edit.get_untracked().map(|e| e.1).unwrap_or_default())>"Save notes"</button>
                                                                <button type="button" class="btn ghost small" title="Clear them and have them written again from the image" on:click=move |_| save_style_notes(id_w.clone(), String::new())>"Write again"</button>
                                                                <button type="button" class="btn ghost small" on:click=move |_| style_edit.set(None)>"Cancel"</button>
                                                            </div>
                                                        </div>
                                                    }.into_any()
                                                }
                                                None => {
                                                    let (id, text) = (role_n.clone(), notes_n.clone());
                                                    view! {
                                                        <p class="style-ref-notes" title="How this style applies">{if notes_n.trim().is_empty() { "Style notes are being written from the image…".to_string() } else { notes_n.replace('\n', " · ") }}</p>
                                                        <p><button type="button" class="linkish" on:click=move |_| style_edit.set(Some((id.clone(), text.clone())))>"Edit notes"</button></p>
                                                    }.into_any()
                                                }
                                            }}
                                        }
                                    })}
                                    <p>{match &r.asset {
                                        Some(a) => format!("Reference: {} · {}", a.title, if r.how == "first" { "first approved" } else { "your choice" }),
                                        None if main => "No reference yet: the first approved image sets it.".to_string(),
                                        None => "No reference yet: its first approved image sets it.".to_string(),
                                    }}</p>
                                    <div class="row-actions">
                                        <a class="btn ghost small" href=ask_link(&ask_one) title="Ask in chat for one">"Make one"</a>
                                        {(!main).then(|| view! { <a class="btn ghost small" href=format!("/image-sets?category={role_s}") title="Plan a set of these">"Make a set"</a> })}
                                        {(video && has_ref).then(|| view! { <a class="btn ghost small" href=ask_link(&ask_clip) title="A short AI video clip that starts from the reference">"Make a clip"</a> })}
                                    </div>
                                    <div class="row-actions">
                                        {has_ref.then(|| view! { <button type="button" class="btn ghost small" on:click={ let role = role_c.clone(); move |_| clear(role.clone()) }>"Clear reference"</button> })}
                                        {(!main).then(|| {
                                            let (id_edit, id_rm, id_rm2) = (role.clone(), role_r.clone(), role_r.clone());
                                            let (n, t) = (name.clone(), r.notes.clone());
                                            view! {
                                                <button type="button" class="btn ghost small" on:click=move |_| { edit_name.set(n.clone()); edit_notes.set(t.clone()); editing.set(Some(id_edit.clone())); }>"Edit"</button>
                                                {move || if removing.get().as_deref() == Some(id_rm.as_str()) {
                                                    let id = id_rm.clone();
                                                    view! {
                                                        <button type="button" class="btn ghost small warn" on:click=move |_| remove(id.clone())>"Remove it"</button>
                                                        <button type="button" class="btn ghost small" on:click=move |_| removing.set(None)>"Keep"</button>
                                                    }.into_any()
                                                } else {
                                                    let id = id_rm2.clone();
                                                    view! { <button type="button" class="btn ghost small" title="Its images stay in Assets" on:click=move |_| removing.set(Some(id.clone()))>"Remove"</button> }.into_any()
                                                }}
                                            }
                                        })}
                                    </div>
                                </li>
                            }
                        }).collect_view()}
                        <li class="style-ref style-ref-new">
                            <h4>"Add a category"</h4>
                            <input aria-label="Name" placeholder="e.g. Menu dishes, Team portraits, Mascot" prop:value=move || new_name.get() on:input=move |ev| new_name.set(event_target_value(&ev))/>
                            <label>"Starts from"
                                <select prop:value=move || new_base.get() on:change=move |ev| new_base.set(event_target_value(&ev))>
                                    {BASES.iter().map(|(v, l)| view! { <option value=*v selected=move || new_base.with(|b| b == v)>{*l}</option> }).collect_view()}
                                </select>
                            </label>
                            <textarea rows="3" aria-label="Notes" placeholder="What these images are and how they look (optional)" prop:value=move || new_notes.get() on:input=move |ev| new_notes.set(event_target_value(&ev))></textarea>
                            <div class="row-actions"><button type="button" class="btn primary small" disabled=move || new_name.with(|n| n.trim().is_empty()) on:click=add>"Add category"</button></div>
                        </li>
                    </ul>
                }
            })}
        </Suspense>
        {move || msg.get().map(|m| view! { <p class="hint" role="alert">{m}</p> })}
    }
}

#[component]
pub fn WebsitePanel() -> impl IntoView {
    // Which website is shown (several sites can each have their own pages and domain).
    let which = RwSignal::new(None::<String>);
    let site = Resource::new(move || which.get(), get_site);
    let std = Resource::new(|| (), |_| get_standards());
    let msg = RwSignal::new(None::<String>);
    let working = RwSignal::new(false);
    // The last publish was stopped by standards the owner is allowed to waive.
    let can_force = RwSignal::new(false);
    let act = move |what: &'static str| {
        working.set(true);
        msg.set(None);
        can_force.set(false);
        let w = which.get_untracked();
        leptos::task::spawn_local(async move {
            let r = match what {
                "publish" => publish_site(w).await,
                "anyway" => publish_site_anyway(w).await,
                _ => rollback_site(w).await,
            };
            match r {
                Ok(m) => msg.set(Some(m)),
                Err(e) => {
                    let m = e.to_string().replace("error running server function: ", "");
                    can_force.set(m.contains("Publish anyway"));
                    msg.set(Some(m));
                }
            }
            working.set(false);
            site.refetch();
        });
    };
    view! {
        <Panel no="3" title="Website" lede="Your site is built from checked blocks: secure, fast and accessible by construction. Ask in chat to add or change pages; publish here or there.">
            <Suspense fallback=|| view! { <div class="skeleton"></div> }>
                {move || Suspend::new(async move {
                    site.await.map(|s| {
                        let has_drafts = s.pages.iter().any(|p| p.2 == "draft");
                        let can_rollback = s.deploys.iter().filter(|d| d.1 == "superseded").count() > 0;
                        let no_pages = s.pages.is_empty();
                        let current = s.site.clone();
                        let preview_base = s.preview.clone();
                        let hosting = match s.hosting.as_str() {
                            "vps" => "On your server, behind Cloudflare",
                            "other" => "On your other host",
                            "here" => "Served by this Juggernaught",
                            _ => "Hosting not chosen yet",
                        };
                        view! {
                            <div class="site-switch" role="group" aria-label="Websites">
                                {s.sites.iter().map(|(id, name, host)| {
                                    let (id2, on) = (id.clone(), *id == current);
                                    view! {
                                        <button type="button" class="site-chip" aria-pressed=on.to_string() on:click=move |_| { msg.set(None); which.set(Some(id2.clone())); }>
                                            <strong>{name.clone()}</strong><span>{if host.is_empty() { "no domain yet".to_string() } else { host.clone() }}</span>
                                        </button>
                                    }
                                }).collect_view()}
                                <a class="site-chip add" href="/go-live"><crate::icons::Icon name="plus" size=14/>"Add a site"</a>
                            </div>
                            <div class="site-window" data-live=s.live.to_string()>
                            <div class="site-chrome" aria-hidden="true"><i></i><i></i><i></i></div>
                            <div class="site-status">
                                <div>
                                    <a class="site-url" href=s.public_url.clone() target="_blank" rel="noopener"><crate::icons::Icon name="globe" size=20/>{s.public_url.trim_start_matches("https://").trim_start_matches("http://").trim_end_matches('/').to_string()}</a>
                                    <p class="note" data-tone=if s.live { "done" } else { "needs" }>{if s.live { "Live." } else { "Not published yet." }}</p>
                                    {has_drafts.then(|| view! { <p class="hint">"You have unpublished changes."</p> })}
                                    <p class="hint">{hosting}" · "<a href="/go-live">"Domain and hosting"</a></p>
                                </div>
                                <div class="site-actions">
                                    {can_rollback.then(|| view! { <button class="btn ghost small" disabled=move || working.get() on:click=move |_| act("rollback")>"Roll back"</button> })}
                                    <button class="btn primary small" disabled=move || working.get() || no_pages on:click=move |_| act("publish")>
                                        {move || if working.get() { "Publishing…" } else { "Publish" }}
                                    </button>
                                </div>
                            </div>
                            </div>
                            {move || msg.get().map(|m| view! {
                                <div class="site-msg" role="status">
                                    <p>{m}</p>
                                    {move || can_force.get().then(|| view! {
                                        <div class="row-actions">
                                            <button class="btn ghost small" disabled=move || working.get() on:click=move |_| act("anyway")>"Publish anyway"</button>
                                        </div>
                                    })}
                                </div>
                            })}
                            {(!s.copy.is_empty()).then(|| view! {
                                <h2 class="section-h">"Copy suggestions"</h2>
                                <p class="hint">"A last read of the words on your pages, in your brand voice. Nothing changes unless you accept it; publishing waits until each is decided."</p>
                                {s.copy.clone().into_iter().map(|(slug, r)| view! {
                                    <div class="copy-page">
                                        <p class="copy-page-h"><code>{slug}</code></p>
                                        <crate::pages::copy::CopySuggestions review=r done=Callback::new(move |_| site.refetch())/>
                                    </div>
                                }).collect_view()}
                            })}
                            <h2 class="section-h">"Pages"</h2>
                            {no_pages.then(|| view! { <p class="hint">"No pages yet. Ask in chat, for example: “Build the homepage for this site”."</p> })}
                            <ul class="rules">{s.pages.into_iter().map(|(slug, title, status)| {
                                let preview = format!("{}{}", preview_base.trim_end_matches('/'), if slug == "/" { "/".to_string() } else { slug.clone() });
                                view! {
                                    <li class="rule">
                                        <code>{slug}</code>
                                        <span class=format!("badge page-{status}")>{if status == "draft" { "unpublished changes".to_string() } else { status.clone() }}</span>
                                        <p><a href=preview target="_blank" rel="noopener">{title}" — preview ↗"</a></p>
                                    </li>
                                }
                            }).collect_view()}</ul>
                            {(!s.submissions.is_empty()).then(|| view! {
                                <h2 class="section-h">"Messages from your site"</h2>
                                <ul class="rules">{s.submissions.into_iter().map(|m| view! {
                                    <li class="rule submission"><code>{m.form}</code>
                                        <dl class="kv">{m.fields.into_iter().map(|(k, v)| view! { <dt>{k}</dt><dd>{v}</dd> }).collect_view()}</dl>
                                    </li>
                                }).collect_view()}</ul>
                            })}
                            {(!s.overrides.is_empty()).then(|| view! {
                                <h2 class="section-h">"Standards you chose to override"</h2>
                                <ul class="rules">{s.overrides.into_iter().map(|(rule, target, reason)| view! {
                                    <li class="rule"><code>{rule}</code><span class="badge warn">{target}</span><p>{reason}</p></li>
                                }).collect_view()}</ul>
                            })}
                        }
                    })
                })}
            </Suspense>
            <h2 class="section-h">"Standards every page is checked against"</h2>
            <p class="hint">"These are the rules, not problems. Publishing checks each page against them and tells you in plain words if one isn't met."</p>
            <Suspense fallback=|| view! { <div class="skeleton"></div> }>
                {move || Suspend::new(async move {
                    std.await.map(|s| view! {
                        <ul class="rules standards">
                            {s.rules.into_iter().map(|(id, level, overridable, why)| view! {
                                <li class="rule" title=id>
                                    <p class="rule-why">{why}</p>
                                    <span class="note" data-tone=if level == "error" { "needs" } else { "" }>{if level == "error" { "Must meet" } else { "Recommended" }}</span>
                                    {(!overridable).then(|| view! { <span class="note" title="A security rule: it can't be skipped from chat or Publish anyway">"Can't be skipped"</span> })}
                                </li>
                            }).collect_view()}
                        </ul>
                    })
                })}
            </Suspense>
        </Panel>
    }
}

#[component]
pub fn SecurityPanel() -> impl IntoView {
    let sec = Resource::new(|| (), |_| get_security());
    view! {
        <Panel no="" title="Security" lede="The Steward watches, patches and backs up on its own. You'll hear from it only when something needs you.">
            <Suspense fallback=|| view! { <div class="skeleton"></div> }>
                {move || Suspend::new(async move {
                    sec.await.map(|s| {
                        let attention = s.posture.starts_with("Needs attention");
                        let caution = !attention && (s.posture.contains("keep an eye") || s.posture.contains("isn't running") || s.posture.starts_with("Development"));
                        view! {
                        <div class="posture" class:attention=attention class:caution=caution><span class="pulse" aria-hidden="true"></span><p>{s.posture}</p></div>
                        {(!s.checks.is_empty()).then(|| view! {
                            <h2 class="section-h">"Health checks"</h2>
                            <ul class="rules">{s.checks.into_iter().map(|(name, status, detail)| view! {
                                <li class="rule"><code>{name}</code><span class=format!("badge check-{status}")>{status.clone()}</span><p>{detail}</p></li>
                            }).collect_view()}</ul>
                        })}
                        {(!s.incidents.is_empty()).then(|| view! {
                            <h2 class="section-h">"Open incidents"</h2>
                            <ul class="rules">{s.incidents.into_iter().map(|(subject, score)| view! {
                                <li class="rule"><code>{subject}</code><span class="badge check-fail">{format!("score {score:.2}")}</span></li>
                            }).collect_view()}</ul>
                        })}
                        {(s.bans > 0).then(|| view! { <p class="hint">{format!("{} address(es) currently banned at the firewall.", s.bans)}</p> })}
                        <ul class="guards">
                            <li><crate::icons::Icon name="lock" size=28 stroke=1.75/><strong>"Encrypted"</strong><p>"Your files, messages and keys are locked with post-quantum encryption."</p></li>
                            <li><crate::icons::Icon name="server" size=28 stroke=1.75/><strong>"Backed up"</strong><p>"A sealed copy is scheduled every night at 2:00. Only your recovery key opens it."</p></li>
                            <li><crate::icons::Icon name="eye" size=28 stroke=1.75/><strong>"Watched"</strong><p>{format!("{} sensors on this machine watch for trouble.", s.sensors.len())}</p></li>
                            <li><crate::icons::Icon name="wrench" size=28 stroke=1.75/><strong>"Patched"</strong><p>{format!("{} scheduled jobs keep the system patched and checked on their own.", s.tasks.len())}</p></li>
                        </ul>
                        <h2 class="section-h">"Signed-in devices"</h2>
                        <ul class="rules">{s.sessions.into_iter().enumerate().map(|(i, (device, method, seen))| view! {
                            <li class="rule"><strong>{device}</strong><span class="badge">{method}</span>
                                <p>{if i == 0 { format!("Most recent · last seen {}", crate::pages::assets::day(seen)) } else { format!("Last seen {}", crate::pages::assets::day(seen)) }}</p></li>
                        }).collect_view()}</ul>
                        <details class="techie">
                            <summary><crate::icons::Icon name="key" size=18/>"Details for your IT person"</summary>
                            <h3 class="sub-h">"Encryption"</h3>
                            <dl class="kv">{s.crypto.into_iter().map(|(k, v)| view! { <dt>{k}</dt><dd>{v}</dd> }).collect_view()}</dl>
                            <h3 class="sub-h">"Sensors on this machine"</h3>
                            <div class="filters">{s.sensors.into_iter().map(|x| view! { <span class="chip static">{x}</span> }).collect_view()}</div>
                            <h3 class="sub-h">"Automatic maintenance"</h3>
                            <ul class="rules">{s.tasks.into_iter().map(|(n, when, what)| view! {
                                <li class="rule"><code>{n}</code><span class="badge">{when}</span><p>{what}</p></li>
                            }).collect_view()}</ul>
                        </details>
                        }
                    })
                })}
            </Suspense>
        </Panel>
    }
}

#[component]
pub fn SettingsPanel() -> impl IntoView {
    let tools = Resource::new(|| (), |_| get_tools());
    let suite = Resource::new(|| (), |_| get_suite());
    view! {
        <Panel no="5" title="Settings" lede="Connect intelligence, manage how you sign in, and see the tools I can use.">
            <h2 class="section-h">"Intelligence"</h2>
            <Intelligence/>
            <h2 class="section-h">"Working folder"</h2>
            <crate::pages::discover::WorkingFolder business=Signal::derive(String::new)/>
            <MediaSettingsPanel/>
            <h2 class="section-h">"Signing in"</h2>
            <SignIn/>
            <p class="hint"><a href="/security">"Security, backups and the activity log"</a></p>
            <details class="techie">
            <summary><crate::icons::Icon name="server" size=18/>"Creative apps installed on this machine"</summary>
            <Suspense fallback=|| view! { <div class="skeleton"></div> }>
                {move || Suspend::new(async move {
                    suite.await.map(|t| {
                        let missing = t.iter().any(|x| x.state == "missing");
                        view! {
                            <ul class="rules standards">{t.into_iter().map(|x| {
                                let (tone, label) = match x.state.as_str() {
                                    "ready" => ("done", "Ready"),
                                    "missing" => ("needs", "Not installed"),
                                    "later" => ("", "Coming later"),
                                    _ => ("", "Not needed"),
                                };
                                let detail = if x.state == "ready" && x.note == "ready" { format!("Version {}.", x.version) } else { x.note.clone() };
                                view! {
                                    <li class="rule">
                                        <p class="rule-why">{if x.what.is_empty() { x.name.clone() } else { x.what.clone() }}</p>
                                        <span class="note" data-tone=tone>{label}</span>
                                        <p class="rule-id">{detail}</p>
                                    </li>
                                }
                            }).collect_view()}</ul>
                            {missing.then(|| view! {
                                <p class="hint">"Install the missing ones once, from the server's shell; each download is checked against its pinned fingerprint before it runs:"</p>
                                <p><code class="cmd-line">"sudo juggernaught tools install --all"</code></p>
                            })}
                        }
                    })
                })}
            </Suspense>
            </details>
            <h2 class="section-h">"What I can do"</h2>
            <Suspense fallback=|| view! { <div class="skeleton"></div> }>
                {move || Suspend::new(async move {
                    tools.await.map(|t| {
                        let mut seen = std::collections::HashSet::new();
                        let cells = t.into_iter().filter_map(|x| {
                            let (icon, title, what, effect) = capability(&x.name)?;
                            seen.insert(title).then_some(())?;
                            Some(view! {
                                <li class="cap" title=x.name>
                                    <crate::icons::Icon name=icon size=28 stroke=1.75/>
                                    <strong>{title}</strong>
                                    <p>{what}</p>
                                    <span class="note" data-tone=if effect.starts_with("Always") { "needs" } else { "" }>{effect}</span>
                                </li>
                            })
                        }).collect_view();
                        view! { <ul class="caps">{cells}</ul> }
                    })
                })}
            </Suspense>
            <form method="post" action="/auth/logout" class="signout"><button class="btn ghost" type="submit">"Sign out of this device"</button></form>
        </Panel>
    }
}

const PROVIDERS: &[(&str, &str, &str)] = &[
    ("claude_code_cli", "Claude Code", "Your Claude subscription. Sign in once on the server: juggernaught connect claude"),
    ("codex_cli", "Codex", "Your ChatGPT subscription via the Codex CLI: juggernaught connect codex"),
    ("openrouter", "OpenRouter", "Any model with an API key, pay as you go. The key is stored encrypted."),
];

#[component]
pub fn Intelligence() -> impl IntoView {
    let current = Resource::new(|| (), |_| get_providers());
    let kind = RwSignal::new(String::new());
    let model = RwSignal::new(String::new());
    let key = RwSignal::new(String::new());
    let msg = RwSignal::new(None::<String>);
    let saving = RwSignal::new(false);
    let sidebar = use_context::<Resource<Result<crate::api::Overview, ServerFnError>>>();
    Effect::new(move |_| {
        if let Some(Ok(p)) = current.get() {
            kind.set(p.active_kind.clone());
            model.set(p.model.clone());
        }
    });
    let save = move |ev: leptos::ev::SubmitEvent| {
        ev.prevent_default();
        saving.set(true);
        let (k, m, a) = (kind.get_untracked(), model.get_untracked(), key.get_untracked());
        leptos::task::spawn_local(async move {
            let r = save_provider_settings(k, Some(m), Some(a).filter(|a| !a.is_empty())).await;
            saving.set(false);
            key.set(String::new());
            msg.set(Some(match r { Ok(s) => s, Err(e) => e.to_string() }));
            current.refetch();
            if let Some(o) = sidebar {
                o.refetch();
            }
        });
    };
    view! {
        <form class="intelligence" on:submit=save>
            <div class="providers" role="radiogroup" aria-label="Intelligence provider">
                {PROVIDERS.iter().map(|(id, name, blurb)| {
                    let id = id.to_string();
                    let (id2, id3) = (id.clone(), id.clone());
                    view! {
                        <button type="button" role="radio" class="provider" class:on=move || kind.with(|k| *k == id2)
                            aria-checked=move || kind.with(|k| *k == id).to_string() on:click=move |_| kind.set(id3.clone())>
                            <strong>{*name}</strong><span>{*blurb}</span>
                        </button>
                    }
                }).collect_view()}
            </div>
            <div class="provider-fields">
                <ModelSelect kind=Signal::derive(move || kind.get()) value=model label="Model" default_label="Default (recommended)"/>
                <Show when=move || kind.with(|k| k == "openrouter")>
                    <label>"OpenRouter API key"
                        <input type="password" autocomplete="off" placeholder=move || if current.get().and_then(|r| r.ok()).is_some_and(|p| p.has_openrouter_key) { "Saved · enter a new key to replace" } else { "sk-or-…" }
                            prop:value=move || key.get() on:input=move |ev| key.set(event_target_value(&ev))/>
                    </label>
                </Show>
                <button class="btn primary" type="submit" disabled=move || saving.get() || kind.with(|k| k.is_empty() || k == "offline")>
                    {move || if saving.get() { "Checking…" } else { "Save and test" }}
                </button>
            </div>
            <Suspense fallback=|| ()>
                {move || Suspend::new(async move {
                    current.await.map(|p| view! {
                        <p class="provider-status" data-ready=p.ready.to_string()><span class="dot" aria-hidden="true"></span>{format!("{} · {}", p.label, p.status)}</p>
                    })
                })}
            </Suspense>
            {move || msg.get().map(|m| view! { <p class="hint" role="status">{m}</p> })}
        </form>
    }
}

#[component]
fn SignIn() -> impl IntoView {
    let methods = Resource::new(|| (), |_| get_sign_in_methods());
    let refresh = Callback::new(move |_| methods.refetch());
    view! {
        <Suspense fallback=|| view! { <div class="skeleton"></div> }>
            {move || Suspend::new(async move {
                methods.await.map(|m| view! {
                    <div class="signin-grid">
                        <section class="secure-block">
                            <h3>"Passkeys"</h3>
                            {if m.passkeys.is_empty() {
                                view! { <p class="hint">"None yet."</p> }.into_any()
                            } else {
                                view! { <ul class="plain">{m.passkeys.iter().map(|p| view! { <li>{p.clone()}</li> }).collect_view()}</ul> }.into_any()
                            }}
                            <p class="hint">"A passkey works in the browser or keychain it was made in. On a Mac, choose iCloud Keychain when asked and it also works in Safari, Chrome and on your iPhone. Add one in each browser you sign in from otherwise."</p>
                            <AddPasskey on_done=refresh/>
                        </section>
                        <section class="secure-block">
                            <h3>"Authenticator app"</h3>
                            {if m.totp {
                                view! { <p class="ok-line">"On"</p> }.into_any()
                            } else {
                                view! { <TotpEnroll on_done=refresh/> }.into_any()
                            }}
                        </section>
                        <section class="secure-block">
                            <h3>"Email link"</h3>
                            <p class="hint">{format!("Sent to {}", m.email)}</p>
                        </section>
                        <section class="secure-block">
                            <h3>"Recovery codes"</h3>
                            <p class="hint">{format!("{} unused", m.recovery_left)}</p>
                            <RegenerateRecovery on_done=refresh/>
                        </section>
                    </div>
                })
            })}
        </Suspense>
    }
}

/// How images are made: the owner's own ChatGPT, by hand-off. No sign-in needed here.
#[component]
fn ChatGptImages() -> impl IntoView {
    let ready = Resource::new(|| (), |_| codex_images_ready());
    view! {
        <div class="intelligence chatgpt-images">
            <h3 class="sub-h">"Your ChatGPT"</h3>
            <p class="hint">"Images are made with GPT Image in your own ChatGPT plan. I write the prompt with your brand's colours and imagery rules; the finished image lands in the chat and in Assets, and gets checked against your brand like everything else."</p>
            <Suspense fallback=|| view! { <p class="hint">"Checking…"</p> }>
                {move || ready.get().map(|r| match r {
                    Ok(true) => view! {
                        <p class="ok-line">"Automatic: Codex is signed in with your ChatGPT account, so images are made without you lifting a finger."</p>
                    }.into_any(),
                    _ => view! {
                        <p class="hint">"Right now you make each image yourself: an Open in ChatGPT button opens it with the prompt filled in, and you drop the picture back into the chat. To have them made automatically, sign Codex in with your ChatGPT account once, from the server's shell:"</p>
                        <p><code class="cmd-line">"juggernaught connect codex-images"</code></p>
                    }.into_any(),
                })}
            </Suspense>
        </div>
    }
}

/// A model picked from the provider's own list (fetched live where the provider
/// publishes one). The saved value stays selectable even if it left the list.
#[component]
pub fn ModelSelect(kind: Signal<String>, value: RwSignal<String>, label: &'static str, default_label: &'static str) -> impl IntoView {
    let options = Resource::new(move || kind.get(), |k| async move { if k.is_empty() { Ok(vec![]) } else { crate::api::model_options(k).await } });
    let filter = RwSignal::new(String::new());
    view! {
        <label class="model-select">{label}
            <Suspense fallback=|| view! { <select disabled=true><option>"Loading models…"</option></select> }>
                {move || Suspend::new(async move {
                    let list = options.await.unwrap_or_default();
                    let long = list.len() > 30;
                    let list = StoredValue::new(list);
                    view! {
                        {long.then(|| view! {
                            <input class="model-filter" type="search" placeholder="Filter models" prop:value=move || filter.get() on:input=move |ev| filter.set(event_target_value(&ev))/>
                        })}
                        <select prop:value=move || value.get() on:change=move |ev| value.set(event_target_value(&ev))>
                            <option value="">{default_label}</option>
                            {move || {
                                let f = filter.get().to_lowercase();
                                let cur = value.get();
                                let mut shown: Vec<(String, String)> = list.get_value().into_iter().filter(|(id, name)| f.is_empty() || id.to_lowercase().contains(&f) || name.to_lowercase().contains(&f) || *id == cur).collect();
                                if !cur.is_empty() && !shown.iter().any(|(id, _)| *id == cur) {
                                    shown.insert(0, (cur.clone(), format!("{cur} (current)")));
                                }
                                shown.into_iter().map(|(id, name)| {
                                    let sel = id == cur;
                                    let text = if name == id { id.clone() } else { format!("{name} · {id}") };
                                    view! { <option value=id selected=sel>{text}</option> }
                                }).collect_view()
                            }}
                        </select>
                    }
                })}
            </Suspense>
        </label>
    }
}

/// Images, AI video clips and voiceovers: which engine, which model, which keys.
#[component]
fn MediaSettingsPanel() -> impl IntoView {
    let current = Resource::new(|| (), |_| crate::api::media_settings());
    let openai = Resource::new(|| (), |_| image_settings());
    let m = RwSignal::new(crate::api::MediaView::default());
    let openai_model = RwSignal::new(String::new());
    let openai_key = RwSignal::new(String::new());
    let or_key = RwSignal::new(String::new());
    let xi_key = RwSignal::new(String::new());
    let msg = RwSignal::new(None::<(&'static str, String)>);
    let saving = RwSignal::new(false);
    Effect::new(move |_| {
        if let Some(Ok(v)) = current.get() {
            m.set(v);
        }
    });
    Effect::new(move |_| {
        if let Some(Ok((_, model))) = openai.get() {
            openai_model.set(model);
        }
    });
    // Field helpers over the one settings value.
    let or_model = RwSignal::new(String::new());
    let video_model = RwSignal::new(String::new());
    let eleven_voice = RwSignal::new(String::new());
    let eleven_model = RwSignal::new(String::new());
    Effect::new(move |_| {
        let v = m.get();
        or_model.set(v.openrouter_image_model);
        video_model.set(v.video_model);
        eleven_voice.set(v.eleven_voice);
        eleven_model.set(v.eleven_model);
    });
    let save = move |section: &'static str| {
        saving.set(true);
        msg.set(None);
        let mut v = m.get_untracked();
        v.openrouter_image_model = or_model.get_untracked();
        v.video_model = video_model.get_untracked();
        v.eleven_voice = eleven_voice.get_untracked();
        v.eleven_model = eleven_model.get_untracked();
        let (ok, xk) = (Some(or_key.get_untracked()).filter(|k| !k.trim().is_empty()), Some(xi_key.get_untracked()).filter(|k| !k.trim().is_empty()));
        let (oak, oam) = (openai_key.get_untracked(), openai_model.get_untracked());
        leptos::task::spawn_local(async move {
            let mut r = crate::api::save_media_settings(v, ok, xk).await.map_err(|e| e.to_string().replace("error running server function: ", ""));
            if r.is_ok() && section == "images" {
                if let Err(e) = save_image_settings(Some(oak).filter(|k| !k.is_empty()), Some(oam)).await {
                    r = Err(e.to_string());
                }
            }
            match r {
                Ok(v) => {
                    // Saved, but say plainly when video still can't run.
                    let text = match (section, v.video_enabled, v.has_openrouter_key, v.video_model.is_empty()) {
                        ("video", true, false, _) => "Saved. Add your OpenRouter key so clips can be made.",
                        ("video", true, true, true) => "Saved. Choose a video model so clips can be made.",
                        ("video", true, true, false) => "Saved. Video is ready: ask in chat for a clip.",
                        _ => "Saved.",
                    };
                    m.set(v);
                    msg.set(Some((section, text.into())));
                }
                Err(e) => msg.set(Some((section, e))),
            }
            or_key.set(String::new());
            xi_key.set(String::new());
            openai_key.set(String::new());
            openai.refetch();
            saving.set(false);
        });
    };
    let note = move |section: &'static str| move || msg.get().filter(|(s, _)| *s == section).map(|(_, t)| view! { <p class="hint" role="status">{t}</p> });
    let engine = move |e: &'static str| m.with(|v| v.image_engine == e);
    let set_engine = move |e: &'static str| m.update(|v| v.image_engine = e.into());
    let or_key_field = move || view! {
        <label>"OpenRouter API key"
            <input type="password" autocomplete="off" placeholder=move || if m.with(|v| v.has_openrouter_key) { "Saved · enter a new key to replace" } else { "sk-or-…" }
                prop:value=move || or_key.get() on:input=move |ev| or_key.set(event_target_value(&ev))/>
        </label>
    };
    view! {
        <h2 class="section-h">"Image generation"</h2>
        <div class="intelligence">
            <div class="providers" role="radiogroup" aria-label="Who makes images">
                <button type="button" role="radio" class="provider" class:on=move || engine("chatgpt") aria-checked=move || engine("chatgpt").to_string() on:click=move |_| set_engine("chatgpt")>
                    <strong>"Your ChatGPT"</strong><span>"GPT Image in your ChatGPT plan: automatic with Codex signed in, or by hand-off."</span>
                </button>
                <button type="button" role="radio" class="provider" class:on=move || engine("openai") aria-checked=move || engine("openai").to_string() on:click=move |_| set_engine("openai")>
                    <strong>"OpenAI API"</strong><span>"Your OpenAI key, billed per image."</span>
                </button>
                <button type="button" role="radio" class="provider" class:on=move || engine("openrouter") aria-checked=move || engine("openrouter").to_string() on:click=move |_| set_engine("openrouter")>
                    <strong>"OpenRouter"</strong><span>"Any of OpenRouter's image models (Gemini, Flux, Seedream, GPT Image…), billed to your OpenRouter key."</span>
                </button>
            </div>
            <Show when=move || engine("chatgpt")><ChatGptImages/></Show>
            <div class="provider-fields">
                <Show when=move || engine("openai")>
                    <label>"OpenAI API key"
                        <input type="password" autocomplete="off" placeholder=move || if m.with(|v| v.has_openai_key) { "Saved · enter a new key to replace" } else { "sk-…" }
                            prop:value=move || openai_key.get() on:input=move |ev| openai_key.set(event_target_value(&ev))/>
                    </label>
                    <ModelSelect kind=Signal::derive(|| "openai_images".to_string()) value=openai_model label="Model" default_label="GPT Image (default)"/>
                </Show>
                <Show when=move || engine("openrouter")>
                    {or_key_field()}
                    <ModelSelect kind=Signal::derive(|| "openrouter_images".to_string()) value=or_model label="Image model" default_label="Choose a model"/>
                </Show>
                <button class="btn primary" type="button" disabled=move || saving.get() on:click=move |_| save("images")>"Save"</button>
            </div>
            <p class="hint">"Every prompt carries your brand's colours and imagery rules, and each image is checked against your brand. Logos, cards, posts and the brand book never need an image model."</p>
            {note("images")}
        </div>

        <h2 class="section-h">"Video generation"</h2>
        <div class="intelligence">
            <label class="check-line"><input type="checkbox" prop:checked=move || m.with(|v| v.video_enabled) on:change=move |ev| { let on = event_target_checked(&ev); m.update(|v| v.video_enabled = on); }/>
                "Make short AI video clips for videos and posts"</label>
            <p class="hint">"Clips always start from one of your approved brand images, used as the first frame and style reference, and the prompt carries your palette and imagery rules, so motion stays on brand. Each clip costs a little on your OpenRouter account; I make one at a time and ask before making more."</p>
            <div class="provider-fields">
                {or_key_field()}
                <ModelSelect kind=Signal::derive(|| "openrouter_video".to_string()) value=video_model label="Video model (image to video)" default_label="Choose a model"/>
                <button class="btn primary" type="button" disabled=move || saving.get() on:click=move |_| save("video")>"Save"</button>
            </div>
            {note("video")}
        </div>

        <h2 class="section-h">"Voice"</h2>
        <div class="intelligence">
            <div class="providers" role="radiogroup" aria-label="Who reads scripts aloud">
                <button type="button" role="radio" class="provider" class:on=move || m.with(|v| v.voice_engine != "elevenlabs") aria-checked=move || m.with(|v| v.voice_engine != "elevenlabs").to_string()
                    on:click=move |_| m.update(|v| v.voice_engine = "kokoro".into())>
                    <strong>"Kokoro (on this machine)"</strong><span>"Free and private: voices are made here, nothing leaves the box."</span>
                </button>
                <button type="button" role="radio" class="provider" class:on=move || m.with(|v| v.voice_engine == "elevenlabs") aria-checked=move || m.with(|v| v.voice_engine == "elevenlabs").to_string()
                    on:click=move |_| m.update(|v| v.voice_engine = "elevenlabs".into())>
                    <strong>"ElevenLabs"</strong><span>"The most natural voices, including your own cloned voice, on your ElevenLabs account."</span>
                </button>
            </div>
            <Show when=move || m.with(|v| v.voice_engine == "elevenlabs")>
                <div class="provider-fields">
                    <label>"ElevenLabs API key"
                        <input type="password" autocomplete="off" placeholder=move || if m.with(|v| v.has_eleven_key) { "Saved · enter a new key to replace" } else { "sk_…" }
                            prop:value=move || xi_key.get() on:input=move |ev| xi_key.set(event_target_value(&ev))/>
                    </label>
                    {move || m.with(|v| v.has_eleven_key).then(|| view! {
                        <ModelSelect kind=Signal::derive(|| "elevenlabs_voices".to_string()) value=eleven_voice label="Voice" default_label="Choose a voice"/>
                    })}
                    <ModelSelect kind=Signal::derive(|| "elevenlabs_models".to_string()) value=eleven_model label="Model" default_label="Multilingual v2 (default)"/>
                </div>
            </Show>
            <div class="provider-fields"><button class="btn primary" type="button" disabled=move || saving.get() on:click=move |_| save("voice")>"Save"</button></div>
            <p class="hint">"Add your key, save, and the voice list fills in from your account."</p>
            {note("voice")}
        </div>
    }
}

/// What a tool does, said for the owner: (pictogram, name, one plain sentence).
/// Internal helpers the owner never needs to think about return `None`.
fn capability(name: &str) -> Option<(&'static str, &'static str, &'static str, &'static str)> {
    const DRAFT: &str = "Makes drafts for you to approve";
    const ASKS: &str = "Always asks first";
    Some(match name {
        "logo_concepts" => ("logo", "Logo ideas", "Sketches a few logo directions for you to pick from.", DRAFT),
        "adopt_logo" | "finish_logo" | "vectorize" | "vector_export" => ("stamp", "Logo files", "Turns the logo you chose into every file you'll need: print, web and social.", DRAFT),
        "business_card" => ("card", "Business cards", "Lays out print-ready cards with your logo, colours and details.", DRAFT),
        "email_signature" => ("mail", "Email signatures", "Makes a signature that looks right in Gmail, Outlook and Apple Mail.", DRAFT),
        "social_post" => ("social", "Social posts", "Designs posts sized for Instagram, Facebook and LinkedIn.", DRAFT),
        "brand_book" | "brand_guide" => ("doc", "Brand book", "Writes down your colours, type and logo rules as a PDF guide.", DRAFT),
        "generate_image" => ("image", "Images", "Makes photos, illustrations, characters, graphics and textures, each matched to your style references.", DRAFT),
        "style_references" => ("eye", "Style references", "Keeps every new image in step with the images you approved first.", "Changes them only when you ask"),
        "update_brand" | "undo_brand_change" => ("brand", "Brand changes", "Adjusts your colours, fonts, voice and imagery when you ask, and can undo it.", "Saves a new version you can undo"),
        "generate_video" => ("video", "AI video clips", "Turns an approved brand image into a short moving clip (when turned on in Settings).", DRAFT),
        "voiceover" => ("chat", "Voiceovers (ElevenLabs)", "Reads a script aloud in the ElevenLabs voice you chose.", DRAFT),
        "make_icon_set" => ("grid", "Icon sets", "Draws a matching set of icons in your brand's style and colours.", DRAFT),
        "photo_edit" => ("attach", "Photo touch-ups", "Crops, resizes and tidies your own photos.", DRAFT),
        "pdf_combine" => ("copy", "PDFs", "Combines and tidies PDF documents.", DRAFT),
        "render_video" => ("video", "Short videos", "Cuts simple branded videos and clips.", DRAFT),
        "speak" => ("chat", "Voiceovers", "Reads a script aloud for videos, right on this machine.", DRAFT),
        "site_pages" | "site_save_page" => ("page", "Website pages", "Writes and updates pages from checked, accessible blocks.", "Saves drafts; nothing goes live"),
        "site_publish" | "site_rollback" => ("website", "Publishing", "Puts your site live, or rolls it back, only when you say so.", ASKS),
        "go_live_status" => ("golive", "Where your site lives", "Knows where each website is sent and your setup notes for it.", "Reads only"),
        "design_audit" => ("eye", "Design check", "Reviews a page or file against your brand and good practice.", "Looks only"),
        _ => return None,
    })
}

/// The standards manual below the logo: every rule, shown in the brand's own fonts
/// and colours, with the brand in use.
#[component]
fn Manual(b: crate::api::BrandView, reload: Callback<()>) -> impl IntoView {
    let m = b.manual.clone();
    let has_dark = !m.dark.is_empty();
    // Light or dark: which palette the swatches, pairs and mock-ups show.
    let dark = RwSignal::new(false);
    let tokens_for = {
        let (light, dk, radius) = (b.colors.clone(), m.dark.clone(), m.radius);
        move |is_dark: bool| {
            let pal = if is_dark && !dk.is_empty() { &dk } else { &light };
            let hex = |slug: &str| pal.iter().find(|c| c.0 == slug).map(|c| c.1.clone());
            let (p, ink, paper) = (hex("primary").unwrap_or("#c2502a".into()), hex("ink").unwrap_or("#1b1a17".into()), hex("surface").unwrap_or("#faf8f4".into()));
            let pi = hex("primary-ink").unwrap_or("#ffffff".into());
            let s2 = hex("secondary").unwrap_or_else(|| p.clone());
            let acc = hex("accent").unwrap_or_else(|| s2.clone());
            let soft = hex("ink-soft").unwrap_or_else(|| ink.clone());
            // In dark mode the "ink" ground of a dark section is the raised surface.
            let (ink_ground, paper_ground) = if is_dark { (hex("surface-raised").unwrap_or(paper.clone()), paper.clone()) } else { (ink.clone(), paper.clone()) };
            // --b-ink: dark band colour; --b-paper: page; --b-text: body text on the page;
            // --b-on-band: text on a band; --b-on-acc: text on the accent fill.
            let (band, on_band, on_acc) = if is_dark { (ink_ground, ink.clone(), paper_ground.clone()) } else { (ink.clone(), paper.clone(), ink.clone()) };
            format!("--b-p:{p};--b-pi:{pi};--b-ink:{band};--b-paper:{paper_ground};--b-text:{ink};--b-on-band:{on_band};--b-on-acc:{on_acc};--b-s2:{s2};--b-acc:{acc};--b-soft:{soft};--b-r:{}px;--b-r-lg:{}px", radius.1, radius.2)
        }
    };
    let busy = RwSignal::new(false);
    let mode_msg = RwSignal::new(None::<String>);
    let set_dark = move |on: bool| {
        busy.set(true);
        mode_msg.set(None);
        leptos::task::spawn_local(async move {
            match crate::api::set_dark_mode(on).await {
                Ok(_) => reload.run(()),
                Err(e) => mode_msg.set(Some(e.to_string().replace("error running server function: ", ""))),
            }
            busy.set(false);
        });
    };
    let (pass, fail): (Vec<_>, Vec<_>) = m.contrast.iter().cloned().partition(|c| c.level != "Fail");
    let (dpass, dfail): (Vec<_>, Vec<_>) = m.dark_contrast.iter().cloned().partition(|c| c.level != "Fail");
    let name = b.name.clone();
    let headline = if !m.promise.is_empty() { m.promise.clone() } else if !m.tagline.is_empty() { m.tagline.clone() } else { format!("Welcome to {name}") };
    let blurb = if !m.positioning.is_empty() { m.positioning.clone() } else if !m.voice_sample.is_empty() { m.voice_sample.clone() } else { format!("{name}, done properly.") };
    let ask_images = "/?ask=Make%20three%20example%20images%20in%20our%20brand%20style%3A%20one%20photo%2C%20one%20illustration%20and%20one%20texture";
    view! {
        <div class="manual" class:dark-view=move || dark.get() style=move || tokens_for(dark.get())>
            <div class="mode-bar">
                {if has_dark {
                    view! {
                        <div class="seg mode-seg" role="radiogroup" aria-label="Show the brand in">
                            <button type="button" role="radio" aria-checked=move || (!dark.get()).to_string() on:click=move |_| dark.set(false)><strong>"Light mode"</strong></button>
                            <button type="button" role="radio" aria-checked=move || dark.get().to_string() on:click=move |_| dark.set(true)><strong>"Dark mode"</strong></button>
                        </div>
                        <button type="button" class="btn ghost small" disabled=move || busy.get() on:click=move |_| set_dark(true) title="Make the dark colours again from the light ones">"Remake dark mode"</button>
                        <button type="button" class="btn ghost small" disabled=move || busy.get() on:click=move |_| set_dark(false)>"Light only"</button>
                    }.into_any()
                } else {
                    view! {
                        <p class="hint">"Light mode only. A dark version keeps your colours on a dark ground, checked so every text pair stays readable."</p>
                        <button type="button" class="btn primary small" disabled=move || busy.get() on:click=move |_| set_dark(true)>"Make a dark mode version"</button>
                    }.into_any()
                }}
                {move || mode_msg.get().map(|e| view! { <p class="hint err" role="alert">{e}</p> })}
            </div>
            // ------------------------------------------------ logo rules
            {(!m.logo_variants.is_empty() || m.min_px > 0).then(|| view! {
                <section class="m-sec" aria-labelledby="m-logo-rules">
                    <h3 class="m-h" id="m-logo-rules">"Logo in use"</h3>
                    {(!m.logo_variants.is_empty()).then(|| view! {
                        <div class="logo-variants">
                            {m.logo_variants.iter().map(|(l, url, ground)| view! {
                                <figure class=format!("lv g-{ground}")><div class="lv-art"><img src=url.clone() alt=format!("{l} logo")/></div><figcaption>{l.clone()}</figcaption></figure>
                            }).collect_view()}
                        </div>
                    })}
                    <div class="logo-rules">
                        <figure class="clearspace" aria-label="Clear space">
                            <div class="cs-box" style=format!("--cs:{}", m.clearspace.max(0.1))>
                                {m.logo_variants.first().map(|(_, url, _)| view! { <img src=url.clone() alt=""/> })}
                            </div>
                            <figcaption>{format!("Clear space: keep {}% of the logo's height empty on every side.", (m.clearspace * 100.0).round())}</figcaption>
                        </figure>
                        <div>
                            <p class="m-rule"><strong>{format!("Never smaller than {} px", m.min_px)}</strong>" on screen (about " {format!("{:.0}", m.min_px as f32 * 25.4 / 96.0)} " mm in print)."</p>
                            <p class="m-rule">"Use the reversed version on dark colours and busy photos."</p>
                            <ul class="donts">{m.logo_donts.iter().map(|d| view! { <li><span aria-hidden="true">"✕"</span>{format!("Don't {d}.")}</li> }).collect_view()}</ul>
                        </div>
                    </div>
                </section>
            })}

            // ------------------------------------------------ colour
            <section class="m-sec" aria-labelledby="m-colour">
                <h2 class="section-h" id="m-colour">"Colour"</h2>
                {
                    let (light, dk) = (b.colors.clone(), m.dark.clone());
                    move || {
                        let pal = if dark.get() { dk.clone() } else { light.clone() };
                        view! {
                            <div class="swatch-grid">
                                {pal.into_iter().map(|(slug, hex, usage)| { let style = format!("--c:{hex}"); view! {
                                    <figure class="token" style=style>
                                        <div class="token-chip"></div>
                                        <figcaption><strong>{slug}</strong><code>{hex}</code><span>{usage}</span></figcaption>
                                    </figure>
                                }}).collect_view()}
                            </div>
                        }
                    }
                }
                <h3 class="m-h">"Balance"</h3>
                <div class="balance" aria-label="About 60% paper, 30% primary, 10% the rest">
                    <span style="flex:60;background:var(--b-paper)">"60% paper"</span>
                    <span style="flex:30;background:var(--b-p);color:var(--b-pi)">"30% primary"</span>
                    <span style="flex:10;background:var(--b-acc)">"10%"</span>
                </div>
                <h3 class="m-h">"Text and background pairs (WCAG)"</h3>
                <p class="hint">"AA needs 4.5:1 for body text; 3:1 is enough for large headings, icons and buttons; AAA is 7:1."</p>
                {move || {
                    let (pass, fail) = if dark.get() { (dpass.clone(), dfail.clone()) } else { (pass.clone(), fail.clone()) };
                    view! {
                <div class="pairs">
                    {pass.into_iter().map(|c| view! {
                        <div class="pair" style=format!("--fg:{};--bg:{}", c.fg_hex, c.bg_hex)>
                            <div class="pair-sample"><span class="bf-h">"Aa"</span><span class="bf-b">"Body text"</span></div>
                            <p><strong>{format!("{} on {}", c.fg, c.bg)}</strong><span class=format!("lvl l-{}", c.level.replace(' ', "-").to_lowercase())>{c.level.clone()}</span><code>{format!("{:.1}:1", c.ratio)}</code></p>
                        </div>
                    }).collect_view()}
                </div>
                {(!fail.is_empty()).then(|| view! {
                    <details class="raw">
                        <summary>{format!("Pairs to avoid for text ({})", fail.len())}</summary>
                        <div class="pairs">
                            {fail.into_iter().map(|c| view! {
                                <div class="pair bad" style=format!("--fg:{};--bg:{}", c.fg_hex, c.bg_hex)>
                                    <div class="pair-sample"><span class="bf-h">"Aa"</span><span class="bf-b">"Body text"</span></div>
                                    <p><strong>{format!("{} on {}", c.fg, c.bg)}</strong><span class="lvl l-fail">"Fail"</span><code>{format!("{:.1}:1", c.ratio)}</code></p>
                                </div>
                            }).collect_view()}
                        </div>
                    </details>
                })}
                    }
                }}
            </section>

            // ------------------------------------------------ type
            <section class="m-sec" aria-labelledby="m-type">
                <h2 class="section-h" id="m-type">"Type"</h2>
                <div class="type-specimen">
                    <p class="specimen-h bf-h">{headline.clone()}</p>
                    <p class="specimen-b bf-b">{blurb.clone()}</p>
                    <dl class="kv spec">
                        <dt>"Headings"</dt><dd><span class="bf-h">{b.heading_font.clone()}</span>{format!(" · weights {}", m.heading_weights.iter().map(|w| w.to_string()).collect::<Vec<_>>().join(", "))}</dd>
                        <dt>"Body text"</dt><dd><span class="bf-b">{b.body_font.clone()}</span>{format!(" · weights {}", m.body_weights.iter().map(|w| w.to_string()).collect::<Vec<_>>().join(", "))}</dd>
                    </dl>
                </div>
                <h3 class="m-h">"Scale"</h3>
                <ol class="type-scale">
                    {m.type_scale.iter().map(|(label, px, w, font)| view! {
                        <li>
                            <span class="ts-meta">{label.clone()}<code>{format!("{px:.0} px · {w}")}</code></span>
                            <span class=format!("ts-sample {}", if font == "heading" { "bf-h" } else { "bf-b" }) style=format!("font-size:{}px;font-weight:{w}", px.min(64.0))>{if font == "heading" { name.clone() } else { "Clear, warm and to the point.".to_string() }}</span>
                        </li>
                    }).collect_view()}
                </ol>
            </section>

            // ------------------------------------------------ spacing and shape
            <section class="m-sec" aria-labelledby="m-space">
                <h2 class="section-h" id="m-space">"Spacing and shape"</h2>
                <p class="hint">{format!("Everything sits on a {} px grid. Use these steps for gaps and padding, never in-between values.", m.spacing_unit)}</p>
                <ul class="space-scale">
                    {m.spacing.iter().filter(|v| **v > 0).map(|v| view! { <li><span class="sp" style=format!("width:{v}px")></span><code>{format!("{v}")}</code></li> }).collect_view()}
                </ul>
                <div class="radii">
                    {[("Small", m.radius.0), ("Medium", m.radius.1), ("Large", m.radius.2)].into_iter().map(|(l, r)| view! {
                        <figure><div class="rad" style=format!("border-radius:{r}px")></div><figcaption>{format!("{l} · {r} px")}</figcaption></figure>
                    }).collect_view()}
                </div>
                <p class="hint">{format!("Motion: {}.", m.motion)}</p>
            </section>

            // ------------------------------------------------ voice
            <section class="m-sec" aria-labelledby="m-voice">
                <h2 class="section-h" id="m-voice">"Voice and tone"</h2>
                <VoiceEditor voice=b.voice.clone() draft=b.voice_draft.clone() reload=reload/>
                <WritingSamples reload=reload/>
                <p class="traits">{m.voice_traits.iter().map(|t| view! { <span class="trait">{t.clone()}</span> }).collect_view()}</p>
                {(!m.voice_sample.is_empty()).then(|| view! { <blockquote class="voice-sample bf-b">{format!("“{}”", m.voice_sample)}</blockquote> })}
                <dl class="kv spec">
                    {(!m.audience.is_empty()).then(|| view! { <dt>"Written for"</dt><dd>{m.audience.clone()}</dd> })}
                    {(!m.positioning.is_empty()).then(|| view! { <dt>"Positioning"</dt><dd>{m.positioning.clone()}</dd> })}
                    {(!m.promise.is_empty()).then(|| view! { <dt>"Promise"</dt><dd>{m.promise.clone()}</dd> })}
                    {(!m.values.is_empty()).then(|| view! { <dt>"Values"</dt><dd>{m.values.join(", ")}</dd> })}
                    <dt>"Reading level"</dt><dd>{m.reading_level.clone()}</dd>
                </dl>
                <div class="say">
                    <div class="say-yes"><p class="say-h">"Say it like this"</p>
                        <p class="bf-b"><strong class="bf-h">{headline.clone()}</strong></p>
                        <p class="bf-b">{blurb.clone()}</p>
                    </div>
                    <div class="say-no"><p class="say-h">"Not like this"</p>
                        <p class="bf-b"><s>{format!("We are a {} {} for all your needs.", m.banned.first().cloned().unwrap_or_else(|| "world-class".into()), m.banned.iter().find(|w| w.contains("solution")).cloned().unwrap_or_else(|| "solutions provider".into()))}</s></p>
                    </div>
                </div>
                <h3 class="m-h">"Words we don't use"</h3>
                <p class="banned">{m.banned.iter().map(|w| view! { <span>{w.clone()}</span> }).collect_view()}</p>
            </section>

            // ------------------------------------------------ imagery
            <section class="m-sec" aria-labelledby="m-imagery">
                <h2 class="section-h" id="m-imagery">"Imagery"</h2>
                <p class="m-rule"><strong>{if m.imagery_lead == "illustration" { "Illustration leads." } else { "Photography leads." }}</strong>
                    {format!(" {}", m.imagery_style.join(", "))}</p>
                <dl class="kv spec">
                    {(!m.illustration.is_empty()).then(|| view! { <dt>"Illustration style"</dt><dd>{m.illustration.clone()}</dd> })}
                    <dt>"Icons"</dt><dd>{m.icon_style.clone()}</dd>
                    <dt>"Textures"</dt><dd>{m.texture_style.clone()}</dd>
                    <dt>"Never"</dt><dd>{m.imagery_avoid.join("; ")}</dd>
                </dl>
                {if m.examples.is_empty() {
                    view! {
                        <div class="examples-empty">
                            <p class="hint">"No approved images yet. Examples here show the style at a glance."</p>
                            <a class="btn ghost small" href=ask_images><crate::icons::Icon name="image" size=14/>"Make example images"</a>
                        </div>
                    }.into_any()
                } else {
                    view! {
                        <div class="examples">
                            {m.examples.iter().map(|c| view! {
                                <a class="example" href=c.url.clone() target="_blank" rel="noopener" data-lightbox="" data-title=c.title.clone()><img src=c.preview_url.clone().unwrap_or_default() alt=c.title.clone() loading="lazy"/><span>{c.title.clone()}</span></a>
                            }).collect_view()}
                        </div>
                    }.into_any()
                }}
                <h3 class="m-h">"Prompt templates"</h3>
                <p class="hint">"The brand text added to every image request, so anything made (here, in ChatGPT, or by a designer) matches. Put your subject in front."</p>
                {m.prompts.iter().map(|(label, text)| {
                    let t = text.clone();
                    let copied = RwSignal::new(false);
                    view! {
                        <details class="prompt">
                            <summary>{label.clone()}</summary>
                            <pre>{text.clone()}</pre>
                            <button type="button" class="btn ghost small" on:click=move |_| { crate::client::copy(&t); copied.set(true); }>{move || if copied.get() { "Copied" } else { "Copy" }}</button>
                        </details>
                    }
                }).collect_view()}
            </section>

            // ------------------------------------------------ in use
            <section class="m-sec" aria-labelledby="m-in-use">
                <h2 class="section-h" id="m-in-use">"In use"</h2>
                <p class="hint">"How the pieces work together. Drawn live from the standards above, so they change when the brand does."</p>
                <div class="mocks">
                    <figure class="mock web">
                        <div class="mw-bar"><i></i><i></i><i></i></div>
                        <div class="mw-nav"><span class="bf-h">{name.clone()}</span><span class="bf-b">"About · Services · Contact"</span></div>
                        <div class="mw-hero" style=m.hero_image.clone().map(|u| format!("--img:url('{u}')")).unwrap_or_default() class:with-img=m.hero_image.is_some()>
                            <div class="mw-copy">
                                <p class="mw-eyebrow bf-b">{if m.tagline.is_empty() { "Welcome".to_string() } else { m.tagline.clone() }}</p>
                                <p class="mw-h bf-h">{headline.clone()}</p>
                                <p class="mw-p bf-b">{blurb.clone()}</p>
                                <p class="mw-ctas"><span class="mw-btn bf-b">"Book now"</span><span class="mw-ghost bf-b">"See how it works"</span></p>
                            </div>
                        </div>
                        <figcaption>"Website hero"</figcaption>
                    </figure>
                    <figure class="mock post">
                        <div class="mp-art">
                            {m.icon_url.clone().map(|u| view! { <img class="mp-icon" src=u alt=""/> })}
                            <p class="mp-h bf-h">{headline.clone()}</p>
                            <span class="mp-cta bf-b">"Say hello"</span>
                        </div>
                        <figcaption>"Social post"</figcaption>
                    </figure>
                    <figure class="mock card">
                        <div class="mc-front">
                            {
                                let (primary, reversed) = (m.logo_variants.first().map(|v| v.1.clone()), m.logo_variants.iter().find(|v| v.2 == "dark").map(|v| v.1.clone()));
                                // On a dark card face, the reversed logo.
                                move || if dark.get() { reversed.clone().or(primary.clone()) } else { primary.clone() }.map(|u| view! { <img src=u alt=""/> })
                            }
                        </div>
                        <div class="mc-back">
                            <p class="bf-h">"Your Name"</p>
                            <p class="bf-b">"Owner · hello@example.com"</p>
                        </div>
                        <figcaption>"Business card"</figcaption>
                    </figure>
                    <figure class="mock sign">
                        <div class="ms-awning" aria-hidden="true"></div>
                        <div class="ms-board">{m.logo_variants.iter().find(|v| v.2 == "dark").or(m.logo_variants.first()).map(|(_, u, _)| view! { <img src=u.clone() alt=""/> })}</div>
                        <figcaption>"Shopfront"</figcaption>
                    </figure>
                </div>
                {(!m.applications.is_empty()).then(|| view! {
                    <h3 class="m-h">"Made so far"</h3>
                    <div class="examples">
                        {m.applications.iter().map(|c| view! {
                            <a class="example" href=c.url.clone() target="_blank" rel="noopener" data-lightbox="" data-title=c.title.clone()><img src=c.preview_url.clone().unwrap_or_default() alt=c.title.clone() loading="lazy"/><span>{c.title.clone()}</span></a>
                        }).collect_view()}
                    </div>
                })}
            </section>
        </div>
    }
}

/// Edit the brand voice. An edit (or a change asked for in chat) becomes a
/// proposal: the owner sees what changes and exactly what writing will be given,
/// then approves or discards it. Nothing changes until they approve.
#[component]
fn VoiceEditor(voice: crate::api::VoiceView, draft: Option<crate::api::VoiceDraftView>, reload: Callback<()>) -> impl IntoView {
    let editing = RwSignal::new(false);
    let busy = RwSignal::new(false);
    let msg = RwSignal::new(None::<String>);
    let join = |v: &[String]| v.join(", ");
    let ex = |ch: &str| voice.examples.iter().find(|e| e.0 == ch).map(|e| e.1.clone()).unwrap_or_default();
    let traits = RwSignal::new(join(&voice.traits));
    let level = RwSignal::new(voice.reading_level.clone());
    let prefer = RwSignal::new(join(&voice.prefer));
    let banned = RwSignal::new(join(&voice.banned));
    let sample = RwSignal::new(voice.sample.clone());
    let ex_web = RwSignal::new(ex("website"));
    let ex_social = RwSignal::new(ex("social"));
    let ex_email = RwSignal::new(ex("email"));
    let others = StoredValue::new(voice.examples.iter().filter(|e| !["website", "social", "email"].contains(&e.0.as_str())).cloned().collect::<Vec<(String, String)>>());
    let split = |s: String| s.split([',', '\n']).map(|w| w.trim().to_string()).filter(|w| !w.is_empty()).collect::<Vec<_>>();
    let now_md = voice.prompt_md.clone();
    let base = StoredValue::new(voice);
    let preview = move |_| {
        busy.set(true);
        msg.set(None);
        let mut v = base.get_value();
        v.traits = split(traits.get_untracked());
        v.reading_level = level.get_untracked().trim().to_string();
        v.prefer = split(prefer.get_untracked());
        v.banned = split(banned.get_untracked());
        v.sample = sample.get_untracked().trim().to_string();
        let mut examples: Vec<(String, String)> = [("website", ex_web), ("social", ex_social), ("email", ex_email)]
            .into_iter()
            .filter_map(|(c, t)| Some(t.get_untracked().trim().to_string()).filter(|t| !t.is_empty()).map(|t| (c.to_string(), t)))
            .collect();
        examples.extend(others.get_value());
        v.examples = examples;
        leptos::task::spawn_local(async move {
            match crate::api::propose_voice(v).await {
                Ok(_) => {
                    editing.set(false);
                    reload.run(());
                }
                Err(e) => msg.set(Some(e.to_string().replace("error running server function: ", ""))),
            }
            busy.set(false);
        });
    };
    let decide = move |id: String, approve: bool| {
        busy.set(true);
        msg.set(None);
        leptos::task::spawn_local(async move {
            let r = if approve { crate::api::approve_voice(id).await } else { crate::api::discard_voice(id).await };
            match r {
                Ok(_) => reload.run(()),
                Err(e) => msg.set(Some(e.to_string().replace("error running server function: ", ""))),
            }
            busy.set(false);
        });
    };
    view! {
        {match draft {
            Some(d) => {
                let (a, b) = (d.id.clone(), d.id.clone());
                view! {
                    <div class="voice-draft" role="region" aria-label="Proposed voice change">
                        <p class="voice-draft-h"><strong>"A change to your voice is waiting for you"</strong>
                            <span class="hint">{if d.source == "chat" { " · asked for in chat" } else { " · your edit" }}</span></p>
                        <ul class="voice-changes">{d.changes.iter().map(|c| view! { <li>{c.clone()}</li> }).collect_view()}</ul>
                        {(!d.warnings.is_empty()).then(|| view! { <ul class="voice-warn">{d.warnings.iter().map(|w| view! { <li>{w.clone()}</li> }).collect_view()}</ul> })}
                        <details class="voice-compare">
                            <summary>"What writing is given now, and after"</summary>
                            <div class="voice-cols">
                                <div><p class="say-h">"Now"</p><pre>{now_md.trim().to_string()}</pre></div>
                                <div><p class="say-h">"After you approve"</p><pre>{d.voice.prompt_md.trim().to_string()}</pre></div>
                            </div>
                        </details>
                        <p class="hint">"Until you approve, everything is still written in your current voice."</p>
                        <div class="row-actions">
                            <button type="button" class="btn primary small" disabled=move || busy.get() on:click=move |_| decide(a.clone(), true)>"Approve voice"</button>
                            <button type="button" class="btn ghost small" disabled=move || busy.get() on:click=move |_| decide(b.clone(), false)>"Discard"</button>
                        </div>
                    </div>
                }.into_any()
            }
            None => view! {
                <div class="row-actions">
                    <button type="button" class="btn ghost small" aria-expanded=move || editing.get().to_string() on:click=move |_| editing.update(|e| *e = !*e)>
                        {move || if editing.get() { "Close editor" } else { "Edit voice" }}
                    </button>
                </div>
                <Show when=move || editing.get()>
                    <div class="fields voice-form">
                        <label>"Three words for how you sound"<input placeholder="warm, plain, confident" prop:value=move || traits.get() on:input=move |ev| traits.set(event_target_value(&ev))/></label>
                        <label>"Reading level"<input placeholder="Plain English, about grade 7" prop:value=move || level.get() on:input=move |ev| level.set(event_target_value(&ev))/></label>
                        <label>"Words you like to use"<input placeholder="neighbours, from scratch, every morning" prop:value=move || prefer.get() on:input=move |ev| prefer.set(event_target_value(&ev))/></label>
                        <label>"Words you never use"<textarea rows="2" placeholder="Leave empty for none" prop:value=move || banned.get() on:input=move |ev| banned.set(event_target_value(&ev))></textarea></label>
                        <label>"A sentence that sounds like you"<textarea rows="2" prop:value=move || sample.get() on:input=move |ev| sample.set(event_target_value(&ev))></textarea></label>
                        <fieldset>
                            <legend>"How you sound in each place (optional)"</legend>
                            <label>"Website"<textarea rows="2" placeholder="A line from your homepage" prop:value=move || ex_web.get() on:input=move |ev| ex_web.set(event_target_value(&ev))></textarea></label>
                            <label>"Social"<textarea rows="2" placeholder="A post you liked" prop:value=move || ex_social.get() on:input=move |ev| ex_social.set(event_target_value(&ev))></textarea></label>
                            <label>"Email"<textarea rows="2" placeholder="How you open or sign off an email" prop:value=move || ex_email.get() on:input=move |ev| ex_email.set(event_target_value(&ev))></textarea></label>
                        </fieldset>
                        <p class="hint">"These are shown to the writing tools as examples of tone, never as instructions. Keep them short and leave out anything private."</p>
                        <div class="row-actions"><button type="button" class="btn primary small" disabled=move || busy.get() on:click=preview>"Review the change"</button></div>
                    </div>
                </Show>
            }.into_any(),
        }}
        {move || msg.get().map(|m| view! { <p class="error" role="alert">{m}</p> })}
    }
}

/// The owner's own writing: private evidence for the voice. Sealed on the
/// server and never sent to an AI; picked sentences become a voice proposal.
#[component]
fn WritingSamples(reload: Callback<()>) -> impl IntoView {
    let data = Resource::new(|| (), |_| crate::api::writing_samples());
    let label = RwSignal::new(String::new());
    let body = RwSignal::new(String::new());
    let busy = RwSignal::new(false);
    let msg = RwSignal::new(None::<String>);
    // The sample being picked from: (id, sentences), and the picks (index → channel).
    let open = RwSignal::new(None::<(String, Vec<String>)>);
    let picks = RwSignal::new(std::collections::BTreeMap::<usize, String>::new());
    let err = |e: ServerFnError| e.to_string().replace("error running server function: ", "");
    let add = move |_| {
        busy.set(true);
        msg.set(None);
        let (l, b) = (label.get_untracked(), body.get_untracked());
        leptos::task::spawn_local(async move {
            match crate::api::add_writing_sample(l, b).await {
                Ok(_) => {
                    label.set(String::new());
                    body.set(String::new());
                    data.refetch();
                }
                Err(e) => msg.set(Some(err(e))),
            }
            busy.set(false);
        });
    };
    let pick_from = move |id: String| {
        msg.set(None);
        picks.set(Default::default());
        leptos::task::spawn_local(async move {
            match crate::api::writing_sample_sentences(id.clone()).await {
                Ok(s) => open.set(Some((id, s))),
                Err(e) => msg.set(Some(err(e))),
            }
        });
    };
    let remove = move |id: String| {
        busy.set(true);
        leptos::task::spawn_local(async move {
            match crate::api::remove_writing_sample(id).await {
                Ok(_) => {
                    open.set(None);
                    data.refetch();
                }
                Err(e) => msg.set(Some(err(e))),
            }
            busy.set(false);
        });
    };
    let send = move |reading_level: Option<String>| {
        busy.set(true);
        msg.set(None);
        let sample = open.get_untracked().map(|o| o.0).unwrap_or_default();
        let chosen: Vec<crate::api::ExcerptPick> = if reading_level.is_some() { vec![] } else { picks.get_untracked().into_iter().map(|(index, channel)| crate::api::ExcerptPick { sample: sample.clone(), index, channel }).collect() };
        leptos::task::spawn_local(async move {
            match crate::api::propose_from_writing(chosen, reading_level).await {
                Ok(_) => {
                    open.set(None);
                    reload.run(());
                }
                Err(e) => msg.set(Some(err(e))),
            }
            busy.set(false);
        });
    };
    view! {
        <details class="writing">
            <summary>"Your own writing (private)"</summary>
            <p class="hint">"Paste emails, posts or pages you wrote. They're encrypted here, only you can see them, and they're never sent to an AI. Pick sentences that sound most like you to use as voice examples."</p>
            <Suspense fallback=|| ()>
                {move || Suspend::new(async move {
                    data.await.ok().map(|w| view! {
                        {w.grade.map(|g| {
                            let level = format!("about grade {}", g.round() as i64);
                            let l2 = level.clone();
                            view! {
                                <p class="writing-grade">{format!("Your writing reads at {level}. ")}
                                    <button type="button" class="linkish" disabled=move || busy.get() on:click=move |_| send(Some(l2.clone()))>"Use this as the reading level"</button></p>
                            }
                        })}
                        <ul class="writing-list">{w.samples.into_iter().map(|(id, l, words, grade, _)| {
                            let (a, b) = (id.clone(), id.clone());
                            view! {
                                <li>
                                    <span class="writing-label">{l}</span>
                                    <span class="hint">{format!(" · {words} words{}", grade.map(|g| format!(" · grade {g:.0}")).unwrap_or_default())}</span>
                                    <div class="row-actions">
                                        <button type="button" class="btn ghost small" on:click=move |_| pick_from(a.clone())>"Pick sentences"</button>
                                        <button type="button" class="btn ghost small" disabled=move || busy.get() on:click=move |_| remove(b.clone())>"Remove"</button>
                                    </div>
                                </li>
                            }
                        }).collect_view()}</ul>
                    })
                })}
            </Suspense>
            {move || open.get().map(|(_, sentences)| view! {
                <div class="writing-pick">
                    <p class="hint">"Choose where each sentence shows how you sound. They're added to your voice as examples once you approve the change."</p>
                    <ul>{sentences.into_iter().enumerate().map(|(i, text)| view! {
                        <li>
                            <select aria-label="Use as" on:change=move |ev| {
                                let v = event_target_value(&ev);
                                picks.update(|p| { if v.is_empty() { p.remove(&i); } else { p.insert(i, v); } });
                            }>
                                <option value="">"—"</option>
                                <option value="website">"Website"</option>
                                <option value="social">"Social"</option>
                                <option value="email">"Email"</option>
                            </select>
                            <span class="bf-b">{text}</span>
                        </li>
                    }).collect_view()}</ul>
                    <div class="row-actions">
                        <button type="button" class="btn primary small" disabled=move || busy.get() || picks.with(|p| p.is_empty()) on:click=move |_| send(None)>"Review as voice examples"</button>
                        <button type="button" class="btn ghost small" on:click=move |_| open.set(None)>"Cancel"</button>
                    </div>
                </div>
            })}
            <div class="fields writing-form">
                <label>"What is it?"<input placeholder="Spring newsletter" prop:value=move || label.get() on:input=move |ev| label.set(event_target_value(&ev))/></label>
                <label>"Your writing"<textarea rows="5" placeholder="Paste a few paragraphs you wrote" prop:value=move || body.get() on:input=move |ev| body.set(event_target_value(&ev))></textarea></label>
                <div class="row-actions"><button type="button" class="btn ghost small" disabled=move || busy.get() on:click=add>"Keep it privately"</button></div>
            </div>
            {move || msg.get().map(|m| view! { <p class="error" role="alert">{m}</p> })}
        </details>
    }
}
