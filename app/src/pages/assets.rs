//! Asset tiles (in chat and in the library) and the Assets panel.

use crate::api::{decide_approval, decide_asset, discard_asset, finish_logo, list_assets, list_jobs, rename_asset, settle_tweak, ApprovalView, AssetCard};

/// Provided by the chat page: a Tweak button there switches the composer into tweak
/// mode in place instead of navigating.
#[derive(Clone, Copy)]
pub struct TweakTarget(pub RwSignal<Option<String>>);

fn server_msg(e: impl std::fmt::Display) -> String {
    e.to_string().replace("error running server function: ", "")
}
use leptos::prelude::*;

fn label(kind: &str) -> String {
    match kind {
        "logo" | "logo_vector" => "Logo".into(),
        "business_card" => "Business card".into(),
        "email_signature" => "Email signature".into(),
        "social_post" => "Social post".into(),
        "icon_set" => "Icon set".into(),
        "pdf" => "Document".into(),
        "web_page" => "Web page".into(),
        other => {
            let mut s = other.replace('_', " ");
            if let Some(f) = s.get_mut(0..1) {
                f.make_ascii_uppercase();
            }
            s
        }
    }
}

fn status_label(s: &str) -> &'static str {
    match s {
        "final" => "Approved",
        "review" => "Ready for review",
        "rejected" => "Off-brand",
        _ => "Draft",
    }
}

/// The file format as a spec sheet names it: SVG, PNG, PDF, EPS…
fn format_of(mime: &str) -> String {
    let sub = mime.split(';').next().unwrap_or(mime).rsplit('/').next().unwrap_or(mime);
    match sub {
        "svg+xml" => "SVG".into(),
        "jpeg" => "JPEG".into(),
        "postscript" => "EPS".into(),
        "html" => "HTML".into(),
        "mpeg" => "MP3".into(),
        "plain" => "Text".into(),
        other => other.to_ascii_uppercase(),
    }
}

/// The pictogram for a kind of work, for filters and for files without a preview.
fn kind_icon(kind: &str) -> &'static str {
    match kind {
        "" => "grid",
        "logo" | "logo_vector" => "logo",
        "business_card" => "card",
        "email_signature" => "mail",
        "social_post" => "social",
        "video" => "video",
        "image" => "image",
        "icon_set" => "iconset",
        "web_page" => "page",
        _ => "doc",
    }
}

/// `1795442384` → `23 Nov 2026` (UTC), without a date library in the browser.
pub(crate) fn day(ts: i64) -> String {
    let days = ts.div_euclid(86_400);
    // Howard Hinnant's civil-from-days.
    let z = days + 719_468;
    let era = z.div_euclid(146_097);
    let doe = z - era * 146_097;
    let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;
    let y = yoe + era * 400;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let d = doy - (153 * mp + 2) / 5 + 1;
    let m = if mp < 10 { mp + 3 } else { mp - 9 };
    let y = if m <= 2 { y + 1 } else { y };
    const MONTHS: [&str; 12] = ["Jan", "Feb", "Mar", "Apr", "May", "Jun", "Jul", "Aug", "Sep", "Oct", "Nov", "Dec"];
    format!("{d} {} {y}", MONTHS[(m - 1) as usize])
}

/// The style-reference slots (main, then the owner's categories) and whether video
/// clips are on: kept by the workspace, refreshed when Assets opens or Brand changes.
#[derive(Clone, Copy)]
pub struct StyleSlots {
    pub list: RwSignal<Vec<(String, String)>>,
    pub video: RwSignal<bool>,
}

impl StyleSlots {
    pub fn new() -> Self {
        Self { list: RwSignal::new(vec![]), video: RwSignal::new(false) }
    }

    /// Fetch the current categories (and the video switch).
    pub fn load(self) {
        leptos::task::spawn_local(async move {
            if let Ok(l) = crate::api::style_refs().await {
                let _ = self.list.try_set(l.into_iter().map(|r| (r.role, r.label)).collect());
            }
            if let Ok(m) = crate::api::media_settings().await {
                let _ = self.video.try_set(m.video_enabled);
            }
        });
    }

    fn label(&self, role: &str) -> String {
        if role == "main" {
            return "Main style".into();
        }
        self.list.with_untracked(|l| l.iter().find(|(r, _)| r == role).map(|(_, n)| n.clone())).unwrap_or_else(|| role.replace('-', " "))
    }
}

impl Default for StyleSlots {
    fn default() -> Self {
        Self::new()
    }
}

fn slots() -> StyleSlots {
    use_context::<StyleSlots>().unwrap_or_default()
}

/// One asset: preview, status, the brand gate's verdict, and the owner's decision.
#[component]
pub fn AssetTile(card: AssetCard) -> impl IntoView {
    let card = RwSignal::new(card);
    let working = RwSignal::new(false);
    // Approving a logo image makes the whole file set (vector, print, screen).
    let pack = RwSignal::new(None::<Result<Vec<AssetCard>, String>>);
    let making = RwSignal::new(false);
    let discarded = RwSignal::new(false);
    let note = RwSignal::new(None::<String>);
    // Set when the owner approves here, so the approval stamp lands once, now.
    let stamped = RwSignal::new(false);
    let renaming = RwSignal::new(None::<String>);
    let tweak_here = use_context::<TweakTarget>();
    let style = slots();
    // "Use as… Logo" asks once more before it changes the brand's logo.
    let logo_confirm = RwSignal::new(false);
    let use_as_logo = move || {
        if !logo_confirm.get_untracked() {
            logo_confirm.set(true);
            return;
        }
        logo_confirm.set(false);
        working.set(true);
        making.set(true);
        note.set(None);
        let id = card.get_untracked().id;
        leptos::task::spawn_local(async move {
            let r = crate::api::use_as_logo(id.clone()).await;
            let _ = making.try_set(false);
            match r {
                Ok(_) => {
                    if let Ok(c) = crate::api::get_asset_card(id).await {
                        let _ = card.try_set(c);
                    }
                    let _ = note.try_set(Some("It's your logo now: the full file set is in Assets, and your website header and favicon use it next time it's published.".into()));
                }
                Err(e) => {
                    let _ = note.try_set(Some(server_msg(e)));
                }
            }
            let _ = working.try_set(false);
        });
    };
    // While its style is being checked, look again every few seconds.
    #[cfg(feature = "hydrate")]
    Effect::new(move |_| {
        if card.with(|c| c.style_check.as_ref().is_some_and(|s| s.status == "checking")) {
            set_timeout(
                move || {
                    let Some(id) = card.try_with_untracked(|c| c.id.clone()) else { return };
                    leptos::task::spawn_local(async move {
                        if let Ok(c) = crate::api::get_asset_card(id).await {
                            let _ = card.try_set(c);
                        }
                    });
                },
                std::time::Duration::from_secs(6),
            );
        }
    });
    let recheck = move |_| {
        note.set(None);
        let id = card.get_untracked().id;
        card.update(|c| c.style_check = Some(crate::api::StyleCheckView { status: "checking".into(), ..Default::default() }));
        leptos::task::spawn_local(async move {
            match crate::api::recheck_style(id).await {
                Ok(c) => {
                    let _ = card.try_set(c);
                }
                Err(e) => {
                    let _ = note.try_set(Some(server_msg(e)));
                }
            }
        });
    };
    // Make this approved picture a style reference (main, or one of the categories).
    let use_as_ref = move |role: String| {
        note.set(None);
        let id = card.get_untracked().id;
        leptos::task::spawn_local(async move {
            match crate::api::set_style_ref(role.clone(), id.clone()).await {
                Ok(_) => {
                    if let Ok(c) = crate::api::get_asset_card(id).await {
                        card.set(c);
                    }
                    let _ = note.try_set(Some(format!("Now the reference for {}: new images there follow it.", style.label(&role))));
                }
                Err(e) => note.set(Some(server_msg(e))),
            }
        });
    };
    let lightbox = use_context::<crate::app::LightboxCtx>();
    let icon_sheet = RwSignal::new(false);
    // Open the card's picture in the workspace viewer. A logo opens as a sheet of its
    // lockups (main, reversed, one colour, icon, the original drawing) with every format.
    let view_it = move |ev: leptos::ev::MouseEvent| {
        let Some(lb) = lightbox else { return };
        let c = card.get_untracked();
        ev.prevent_default();
        if c.kind == "icon_set" {
            icon_sheet.set(true);
            return;
        }
        lb.show(shown_for(&c));
    };
    let save_title = move || {
        let Some(t) = renaming.get_untracked() else { return };
        renaming.set(None);
        let c = card.get_untracked();
        if t.trim().is_empty() || t.trim() == c.title {
            return;
        }
        card.update(|c| c.title = t.trim().to_string());
        leptos::task::spawn_local(async move {
            match rename_asset(c.id.clone(), t).await {
                Ok(n) => card.set(n),
                Err(e) => {
                    card.update(|x| x.title = c.title.clone());
                    note.set(Some(server_msg(e)));
                }
            }
        });
    };
    let settle = move |replace: bool| {
        working.set(true);
        note.set(None);
        let id = card.get_untracked().id;
        leptos::task::spawn_local(async move {
            match settle_tweak(id, replace).await {
                Ok(c) => card.set(c),
                Err(e) => note.set(Some(server_msg(e))),
            }
            working.set(false);
        });
    };
    let discard = move |undo: bool| {
        working.set(true);
        note.set(None);
        let id = card.get_untracked().id;
        leptos::task::spawn_local(async move {
            match discard_asset(id, undo).await {
                Ok(()) => discarded.set(!undo),
                Err(e) => note.set(Some(e.to_string().replace("error running server function: ", ""))),
            }
            working.set(false);
        });
    };
    let decide = move |approve: bool| {
        working.set(true);
        let id = card.get_untracked().id;
        leptos::task::spawn_local(async move {
            let reason = (approve && card.get_untracked().status == "rejected").then(|| "Owner chose to use it despite the brand check".to_string());
            if let Ok(c) = decide_asset(id.clone(), approve, reason).await {
                let raster_logo = approve && c.kind == "logo" && c.mime.starts_with("image/") && !c.mime.contains("svg");
                stamped.set(approve && c.status == "final");
                card.set(c);
                if raster_logo {
                    making.set(true);
                    let r = finish_logo(id.clone()).await.map_err(|e| e.to_string().replace("error running server function: ", ""));
                    making.set(false);
                    // The card now carries the file set as its formats.
                    if r.is_ok() {
                        if let Ok(c) = crate::api::get_asset_card(id).await {
                            card.set(c);
                        }
                    }
                    pack.set(Some(r));
                }
            }
            working.set(false);
        });
    };
    view! {
        {move || {
            let c = card.get();
            let preview = c.preview_url.clone();
            let status = c.status.clone();
            let rejected = status == "rejected";
            let undecided = status == "review" || rejected;
            if discarded.get() {
                return view! {
                    <article class="asset discarded" data-status="discarded">
                        <div class="asset-body">
                            <h3>{c.title.clone()}</h3>
                            <p class="note">"Discarded. It's hidden from Assets."</p>
                            <div class="asset-actions">
                                <button class="btn ghost small" disabled=move || working.get() on:click=move |_| discard(true)>"Undo"</button>
                            </div>
                        </div>
                    </article>
                }.into_any();
            }
            view! {
                <article class="asset" data-status=status.clone()>
                    <a class="asset-media" href=if c.kind == "icon_set" && c.mime.starts_with("image/svg") { c.preview_url.clone().unwrap_or_else(|| c.url.clone()) } else { c.url.clone() } target="_blank" rel="noopener"
                        on:click=view_it title=if c.formats.is_empty() { "View it" } else { "See every version and format" }>
                        {match preview {
                            Some(p) => view! { <img src=p alt=c.title.clone() loading="lazy"/> }.into_any(),
                            None => view! { <span class="asset-icon" aria-hidden="true"><crate::icons::Icon name=kind_icon(&c.kind) size=56 stroke=1.5/><span>{format_of(&c.mime)}</span></span> }.into_any(),
                        }}
                        {move || stamped.get().then(|| view! { <span class="stamp" aria-hidden="true"><crate::icons::Icon name="check" size=18 stroke=3.0/>"Approved"</span> })}
                    </a>
                    <div class="asset-body">
                        {move || match renaming.get() {
                            Some(t) => view! {
                                <input class="asset-rename" id=format!("rename-{}", card.with_untracked(|c| c.id.clone())) aria-label="Asset name" maxlength="120" prop:value=t
                                    on:input=move |ev| renaming.set(Some(event_target_value(&ev)))
                                    on:keydown=move |ev: leptos::ev::KeyboardEvent| match ev.key().as_str() {
                                        "Enter" => { ev.prevent_default(); save_title(); }
                                        "Escape" => renaming.set(None),
                                        _ => {}
                                    }
                                    on:blur=move |_| save_title()/>
                            }.into_any(),
                            None => view! {
                                <h3 class="asset-title">
                                    <span>{move || card.with(|c| c.title.clone())}</span>
                                    <button type="button" class="rename" aria-label="Rename" title="Rename"
                                        on:click=move |_| {
                                            renaming.set(Some(card.get_untracked().title));
                                            // Focus the box once it's on the page, with the name selected.
                                            #[cfg(feature = "hydrate")]
                                            {
                                                let id = format!("rename-{}", card.get_untracked().id);
                                                set_timeout(move || {
                                                    use leptos::wasm_bindgen::JsCast;
                                                    if let Some(el) = web_sys::window().and_then(|w| w.document()).and_then(|d| d.get_element_by_id(&id)).and_then(|e| e.dyn_into::<web_sys::HtmlInputElement>().ok()) {
                                                        let _ = el.focus();
                                                        el.select();
                                                    }
                                                }, std::time::Duration::from_millis(0));
                                            }
                                        }><crate::icons::Icon name="edit" size=14/></button>
                                </h3>
                            }.into_any(),
                        }}
                        {c.tweak_of_title.clone().filter(|_| c.status != "final").map(|t| view! { <p class="tweak-of">{format!("A tweak of “{t}”")}</p> })}
                        {(!c.reference_for.is_empty()).then(|| view! {
                            <p><span class="ref-badge" title="New images of this kind are drawn to match it">{format!("Style reference · {}", c.reference_for.iter().map(|r| style.label(r)).collect::<Vec<_>>().join(", "))}</span></p>
                        })}
                        // Kind and format at a glance; everything else behind "+".
                        <details class="asset-more" open=c.style_check.as_ref().is_some_and(|s| s.status == "fail")>
                            <summary title="More about this file" aria-label="More about this file">
                                <span class="asset-meta">{format!("{} · {}", label(&c.kind), format_of(&c.mime))}</span>
                                <span class="plus" aria-hidden="true">"+"</span>
                            </summary>
                            <dl class="spec">
                                <dt>"Made"</dt><dd>{day(c.created_at)}</dd>
                                <dt>"Status"</dt><dd class=format!("asset-status s-{status}")>{status_label(&status)}</dd>
                                {(!c.summary.is_empty()).then(|| view! { <dt>"Brand check"</dt><dd>{c.summary.clone()}</dd> })}
                                {(!c.origin.is_empty()).then(|| view! { <dt>"Origin"</dt><dd>{c.origin.clone()}</dd> })}
                            </dl>
                        {c.style_check.clone().map(|s| {
                                let checking = s.status == "checking";
                                let head = check_text(&crate::api::StyleCheckView { problems: vec![], ..s.clone() });
                                let problems = s.problems.clone();
                                view! {
                                    <div class="style-check" data-status=s.status.clone() role="status">
                                        <p>
                                            {if checking { view! { <span class="spinner"></span> }.into_any() } else { ().into_any() }}
                                            {head}
                                            {(!checking).then(|| view! { " " <button type="button" class="linkish" on:click=recheck>"Check again"</button> })}
                                        </p>
                                        {(!problems.is_empty()).then(|| view! {
                                            <details><summary>{format!("What it noticed ({})", problems.len())}</summary>
                                                <ul>{problems.into_iter().map(|p| view! { <li>{p}</li> }).collect_view()}</ul>
                                            </details>
                                        })}
                                    </div>
                                }
                            })}
                            {(!c.findings.is_empty()).then(|| view! {
                                <ul class="asset-findings">{c.findings.iter().take(4).map(|f| view! { <li>{f.clone()}</li> }).collect_view()}</ul>
                            })}
                            <crate::pages::rate::RateBar target=format!("asset:{}", c.id) score=c.score note=c.score_note.clone()/>
                        </details>
                        {c.needs_rights.then(|| {
                            let id = c.id.clone();
                            let say = move |r: &'static str| {
                                let id = id.clone();
                                working.set(true);
                                leptos::task::spawn_local(async move {
                                    match crate::api::set_asset_rights(id, r.to_string()).await {
                                        Ok(c) => card.set(c),
                                        Err(e) => note.set(Some(server_msg(e))),
                                    }
                                    working.set(false);
                                });
                            };
                            let say = StoredValue::new(say);
                            view! {
                                <div class="asset-rights">
                                    <p class="hint">"Where is this image from? It can't be downloaded or put on your site until you say."</p>
                                    <div class="row-actions">
                                        <button type="button" class="btn ghost small" disabled=move || working.get() on:click=move |_| say.with_value(|f| f("own"))>"Mine"</button>
                                        <button type="button" class="btn ghost small" disabled=move || working.get() on:click=move |_| say.with_value(|f| f("licensed"))>"Licensed"</button>
                                        <button type="button" class="btn ghost small" disabled=move || working.get() on:click=move |_| say.with_value(|f| f("ai"))>"Made with AI"</button>
                                    </div>
                                </div>
                            }
                        })}
                        {c.copy.clone().map(|r| {
                            let id = c.id.clone();
                            let done = Callback::new(move |made: Vec<AssetCard>| {
                                if !made.is_empty() {
                                    note.set(Some("A new version with those words is in Assets, marked as a tweak of this post. Approve it there and choose to replace this one or keep both.".into()));
                                }
                                let id = id.clone();
                                leptos::task::spawn_local(async move {
                                    if let Ok(c) = crate::api::get_asset_card(id).await {
                                        card.set(c);
                                    }
                                });
                            });
                            view! { <crate::pages::copy::CopySuggestions review=r done=done/> }
                        })}
                        // One main button; everything else in the ⋯ menu.
                        <div class="asset-actions">
                            {if undecided {
                                if rejected {
                                    view! { <button class="btn ghost small warn" disabled=move || working.get() on:click=move |_| decide(true)
                                        title="This doesn't match your brand rules. Using it anyway is recorded.">"Use anyway"</button> }.into_any()
                                } else {
                                    view! { <button class="btn primary small" disabled=move || working.get() on:click=move |_| decide(true)>"Approve"</button> }.into_any()
                                }
                            } else if status != "final" {
                                view! { <a class="btn ghost small" href=c.url.clone() target="_blank" rel="noopener" on:click=view_it title="Open it to review. It downloads once you approve it.">"Open"</a> }.into_any()
                            } else if c.kind == "icon_set" && c.mime.starts_with("image/svg") {
                                view! { <a class="btn primary small" download="" rel="external" href=format!("{}/icons.zip", c.url) title="Every icon as SVG, PNG at 24, 48, 96 and 512 px, and the sprite">"Download set"</a> }.into_any()
                            } else if !c.formats.is_empty() {
                                // One approved logo, every format made from it.
                                view! {
                                    <details class="formats">
                                        <summary class="btn primary small"><crate::icons::Icon name="download" size=14/>"Download"</summary>
                                        <ul>
                                            <li><a download="" rel="external" href=format!("{}/download", c.url)>"Original drawing"</a></li>
                                            {c.formats.iter().map(|(label, id)| view! { <li><a download="" rel="external" href=format!("/files/asset/{id}/download")>{label.clone()}</a></li> }).collect_view()}
                                        </ul>
                                    </details>
                                }.into_any()
                            } else {
                                view! { <a class="btn primary small" download="" rel="external" href=format!("{}/download", c.url)>"Download"</a> }.into_any()
                            }}
                            <details class="formats more-menu" on:toggle=move |_| logo_confirm.set(false)>
                                <summary class="icon-btn more-btn" title="More" aria-label="More actions"><span aria-hidden="true">"⋯"</span></summary>
                                <ul>
                                    {undecided.then(|| view! { <li><a href=c.url.clone() target="_blank" rel="noopener" on:click=view_it>"Open"</a></li> })}
                                    {(status == "final" && c.kind == "icon_set" && c.mime.starts_with("image/svg")).then(|| view! {
                                        <li><a download="" rel="external" href=format!("{}/download", c.url) title="One SVG sprite: <use href=\"#icon-name\"/>">"Download the sprite"</a></li>
                                    })}
                                    {(status == "final" && c.mime.starts_with("image/") && !c.mime.contains("svg") && c.kind != "logo").then(|| {
                                        // Main, then its own category first and the rest after it.
                                        let own = c.style_role.clone();
                                        let already = c.reference_for.clone();
                                        let mut choices: Vec<(String, String)> = vec![("main".into(), "Main style".into())];
                                        let mut cats = style.list.get();
                                        cats.retain(|(r, _)| r != "main");
                                        cats.sort_by_key(|(r, _)| Some(r) != own.as_ref());
                                        choices.extend(cats);
                                        let clip = format!("Make a short branded video featuring my image “{}” (asset {})", c.title, c.id);
                                        view! {
                                            <li><a href=crate::pages::panels::ask_link(&clip) title="A video built around this image, made on this machine">"Make a video"</a></li>
                                            <li><button type="button" class:warn=move || logo_confirm.get() disabled=move || working.get() on:click=move |_| use_as_logo()>
                                                {move || if logo_confirm.get() { "Make it the logo? Click again" } else { "Use as logo" }}</button></li>
                                            <li class="menu-label" aria-hidden="true">"Style reference for"</li>
                                            {choices.into_iter().map(|(r, l)| {
                                                let on = already.contains(&r);
                                                view! { <li><button type="button" disabled=on on:click=move |_| use_as_ref(r.clone())>{if on { format!("{l} ✓") } else { l }}</button></li> }
                                            }).collect_view()}
                                            <li class="menu-rule" aria-hidden="true"></li>
                                        }
                                    })}
                                    {
                                        let id = c.id.clone();
                                        match tweak_here {
                                            Some(TweakTarget(t)) => view! {
                                                <li><button type="button" title="Describe changes in chat; the original stays until you approve"
                                                    on:click=move |_| {
                                                        t.set(Some(id.clone()));
                                                        #[cfg(feature = "hydrate")]
                                                        if let Some(el) = web_sys::window().and_then(|w| w.document()).and_then(|d| d.get_element_by_id("composer-input")) {
                                                            use leptos::wasm_bindgen::JsCast;
                                                            if let Ok(el) = el.dyn_into::<web_sys::HtmlElement>() {
                                                                let _ = el.focus();
                                                            }
                                                        }
                                                    }>"Tweak"</button></li>
                                            }.into_any(),
                                            None => view! {
                                                <li><a href=format!("/?tweak={id}") title="Describe changes in chat; the original stays until you approve">"Tweak"</a></li>
                                            }.into_any(),
                                        }
                                    }
                                    <li><button type="button" class="menu-danger" disabled=move || working.get() on:click=move |_| discard(false)
                                        title="Hide it from Assets. You can undo this.">"Discard"</button></li>
                                </ul>
                            </details>
                        </div>
                        {c.tweak_of_title.clone().filter(|_| c.status == "final").map(|t| view! {
                            <div class="tweak-choice" role="group" aria-label="What to do with the original">
                                <p>{format!("This is a tweak of “{t}”. Keep both, or let this one replace it?")}</p>
                                <div class="row-actions">
                                    <button type="button" class="btn primary small" disabled=move || working.get() on:click=move |_| settle(true)
                                        title="This takes the original's name; the original is hidden from Assets (you can bring it back)">"Replace the original"</button>
                                    <button type="button" class="btn ghost small" disabled=move || working.get() on:click=move |_| settle(false)>"Keep both"</button>
                                </div>
                            </div>
                        })}
                        {(c.kind == "icon_set").then(|| {
                            let (id, title) = (StoredValue::new(c.id.clone()), StoredValue::new(c.title.clone()));
                            // Above the page, not inside the card (cards are transformed, which traps fixed overlays).
                            view! { <Show when=move || icon_sheet.get()>
                                <leptos::portal::Portal><IconSetSheet id=id.get_value() title=title.get_value() open=icon_sheet/></leptos::portal::Portal>
                            </Show> }
                        })}
                        {move || note.get().map(|n| view! { <p class="hint err" role="alert">{n}</p> })}
                    </div>
                    {move || making.get().then(|| view! {
                        <p class="logo-pack-status" role="status"><span class="spinner"></span>"Vectorizing and making your logo files…"</p>
                    })}
                    {move || pack.get().map(|r| match r {
                        Ok(files) => view! {
                            <div class="logo-pack">
                                <p class="ok-line">"Your logo files are ready, and it's now your brand logo."</p>
                                <ul>
                                    {files.into_iter().map(|f| {
                                        let label = f.title.rsplit(" · ").next().unwrap_or(&f.title).to_string();
                                        view! { <li><a class="btn ghost small" download="" rel="external" href=format!("{}/download", f.url)>{label}</a></li> }
                                    }).collect_view()}
                                </ul>
                            </div>
                        }.into_any(),
                        Err(e) => view! { <p class="hint err" role="alert">{format!("Couldn't make the logo files: {e}")}</p> }.into_any(),
                    })}
                </article>
            }.into_any()
        }}
    }
}

/// An icon set, opened: every icon, remove the ones you don't want, draw more.
#[component]
fn IconSetSheet(id: String, title: String, open: RwSignal<bool>) -> impl IntoView {
    let id = StoredValue::new(id);
    let icons = Resource::new(move || id.get_value(), crate::api::icon_set_icons);
    let picked = RwSignal::new(Vec::<String>::new());
    let more = RwSignal::new(String::new());
    let msg = RwSignal::new(None::<String>);
    let busy = RwSignal::new(false);
    let remove = move |_| {
        let names = picked.get_untracked().join(",");
        if names.is_empty() {
            return;
        }
        busy.set(true);
        msg.set(None);
        leptos::task::spawn_local(async move {
            match crate::api::remove_icons(id.get_value(), names).await {
                // A new version of the set: reload Assets to show it.
                Ok(_) => {
                    #[cfg(feature = "hydrate")]
                    if let Some(w) = web_sys::window() {
                        let _ = w.location().reload();
                    }
                }
                Err(e) => msg.set(Some(server_msg(e))),
            }
            busy.set(false);
        });
    };
    let add = move |_| {
        let text = more.get_untracked();
        busy.set(true);
        msg.set(None);
        leptos::task::spawn_local(async move {
            match crate::api::add_icons(id.get_value(), text).await {
                Ok(m) => {
                    more.set(String::new());
                    msg.set(Some(m));
                }
                Err(e) => msg.set(Some(server_msg(e))),
            }
            busy.set(false);
        });
    };
    view! {
        <div class="lightbox" role="dialog" aria-modal="true" aria-label=title.clone()
            on:keydown=move |ev| if ev.key() == "Escape" { open.set(false) }>
            <div class="lightbox-card icon-sheet">
                <header class="lightbox-head">
                    <h2>{title.clone()}</h2>
                    <button type="button" class="icon-btn lightbox-close" aria-label="Close" on:click=move |_| open.set(false)><crate::icons::Icon name="close" size=20/></button>
                </header>
                <p class="hint">"Tap icons to select the ones you don't want, then remove them. Or describe more to add: they're drawn in the same style and size."</p>
                <Suspense fallback=|| view! { <div class="skeleton"></div> }>
                    {move || Suspend::new(async move {
                        let list = icons.await.unwrap_or_default();
                        view! {
                            <ul class="icon-grid">{list.into_iter().map(|i| {
                                let name = i.name.clone();
                                let n2 = name.clone();
                                let on = move || picked.with(|p| p.contains(&n2));
                                view! {
                                    <li><button type="button" class="icon-cell" class:on=on.clone() aria-pressed=move || on().to_string() title=i.title.clone()
                                        on:click=move |_| picked.update(|p| if let Some(k) = p.iter().position(|x| x == &name) { p.remove(k); } else { p.push(name.clone()); })>
                                        <img src=i.svg.clone() alt=i.title.clone()/>
                                        <span>{i.name.clone()}</span>
                                        <i class="icon-x" aria-hidden="true"><crate::icons::Icon name="close" size=12/></i>
                                    </button></li>
                                }
                            }).collect_view()}</ul>
                        }
                    })}
                </Suspense>
                <div class="row-actions">
                    <button type="button" class="btn ghost small discard" disabled=move || busy.get() || picked.with(|p| p.is_empty()) on:click=remove>
                        {move || match picked.with(|p| p.len()) { 0 => "Remove selected".to_string(), 1 => "Remove 1 icon".to_string(), n => format!("Remove {n} icons") }}</button>
                </div>
                <label class="icon-add">"Add icons (one per line: name: what it shows)"
                    <textarea rows="3" placeholder="delivery: a delivery van\ngift: a gift box" prop:value=move || more.get() on:input=move |ev| more.set(event_target_value(&ev))></textarea>
                </label>
                <div class="row-actions">
                    <button type="button" class="btn primary small" disabled=move || busy.get() || more.with(|m| m.trim().is_empty()) on:click=add><crate::icons::Icon name="sparkle" size=14/>"Draw these"</button>
                </div>
                {move || msg.get().map(|m| view! { <p class="hint" role="status">{m}</p> })}
            </div>
        </div>
    }
}

/// A style check as one paragraph for the owner.
fn check_text(s: &crate::api::StyleCheckView) -> String {
    let head = match s.status.as_str() {
        "pass" => format!("On style ({}/10).", s.score),
        "fail" => format!("Off style ({}/10), so it was rejected.", s.score),
        "skipped" => "Not checked.".to_string(),
        _ => "Checking the style…".to_string(),
    };
    let problems = if s.problems.is_empty() { String::new() } else { format!(" Problems: {}.", s.problems.join("; ")) };
    format!("{head} {}{problems}", s.summary).trim().to_string()
}

/// What the viewer shows for an asset card.
fn shown_for(c: &AssetCard) -> crate::app::Shown {
    use crate::app::{Media, Shot, Shown};
    let final_ = c.status == "final";
    if c.formats.is_empty() {
        // The file itself where the viewer can show it (picture, clip, recording,
        // PDF or page); otherwise its preview picture, if it has one.
        let (src, media) = match (Media::of(&c.mime), &c.preview_url) {
            (Media::None, Some(p)) => (p.clone(), Media::Image),
            (m, _) => (c.url.clone(), m),
        };
        return Shown {
            title: c.title.clone(),
            shots: vec![Shot { label: c.title.clone(), src, dark: false, media, pdf: c.mime.starts_with("application/pdf") }],
            downloads: if final_ { vec![("Download".into(), format!("{}/download", c.url))] } else { vec![] },
            notes: c.style_check.as_ref().filter(|s| s.status != "checking").map(|s| vec![("Style check".to_string(), check_text(s))]).unwrap_or_default(),
        };
    }
    // The lockups, in the order people reach for them.
    let mut shots = Vec::new();
    for (want, label) in [("Vector (SVG)", "Main logo"), ("Reversed", "On dark backgrounds"), ("One colour", "One colour"), ("Icon", "Icon")] {
        if let Some((_, id)) = c.formats.iter().find(|(l, _)| l.starts_with(want)) {
            shots.push(Shot { label: label.into(), src: format!("/files/asset/{id}"), dark: want == "Reversed", media: Media::Image, pdf: false });
        }
    }
    if c.mime.starts_with("image/") && !c.mime.contains("svg") {
        shots.push(Shot { label: "Original drawing".into(), src: c.url.clone(), dark: false, media: Media::Image, pdf: false });
    }
    let mut downloads: Vec<(String, String)> = c.formats.iter().map(|(l, id)| (l.clone(), format!("/files/asset/{id}/download"))).collect();
    downloads.push(("Original drawing".into(), format!("{}/download", c.url)));
    Shown { title: c.title.clone(), shots, downloads, notes: vec![] }
}

const KINDS: &[(&str, &str)] = &[
    ("", "All"),
    ("logo_vector", "Logos"),
    ("business_card", "Business cards"),
    ("email_signature", "Email signatures"),
    ("social_post", "Social"),
    ("video", "Video"),
    ("image", "Images"),
    ("icon_set", "Icon sets"),
    ("pdf", "Documents"),
];

#[component]
pub fn AssetsPanel() -> impl IntoView {
    // Fresh categories each time Assets opens (in the browser; effects don't run on the server).
    let style = slots();
    Effect::new(move |prev: Option<()>| {
        if prev.is_none() {
            style.load();
        }
    });
    let kind = RwSignal::new(String::new());
    let query = RwSignal::new(String::new());
    // What the search asks the server for: settles 250 ms after typing stops.
    let asked = RwSignal::new(String::new());
    Effect::new(move |_| {
        let q = query.get();
        // `try_`: the owner may have left Assets before the timer fires.
        set_timeout(move || if query.try_get_untracked().as_ref() == Some(&q) { asked.set(q.trim().to_string()) }, std::time::Duration::from_millis(250));
    });
    let assets = Resource::new(move || (kind.get(), asked.get()), |(k, q)| list_assets(Some(k), (!q.is_empty()).then_some(q)));
    let jobs = Resource::new(|| (), |_| list_jobs());
    view! {
        <section class="panel">
            <crate::pages::panels::SectionPlate no="2" title="Assets" lede="Everything we've made. Each piece is checked against your brand first; approve it to make it final."/>
            <Suspense fallback=|| ()>
                {move || Suspend::new(async move {
                    let running = jobs.await.unwrap_or_default();
                    (!running.is_empty()).then(|| view! {
                        <ul class="jobs">{running.into_iter().map(|j| view! {
                            <li class=format!("job j-{}", j.status)>
                                <span class="job-dot" aria-hidden="true"></span>
                                <strong>{j.tool.replace('_', " ")}</strong>
                                <span>{match j.status.as_str() { "queued" => "Waiting".to_string(), "running" => "Working…".to_string(), _ => format!("Failed: {}", j.error.unwrap_or_default()) }}</span>
                            </li>
                        }).collect_view()}</ul>
                    })
                })}
            </Suspense>
            // One quiet toolbar: search, then the page's two actions.
            <div class="asset-toolbar">
                <div class="asset-search" role="search">
                <crate::icons::Icon name="search" size=18/>
                <label for="asset-q" class="sr-only">"Search assets"</label>
                <input id="asset-q" type="search" placeholder="Search by name or kind" autocomplete="off"
                    prop:value=move || query.get() on:input=move |ev| query.set(event_target_value(&ev))
                    on:keydown=move |ev: leptos::ev::KeyboardEvent| if ev.key() == "Escape" { query.set(String::new()); }/>
                {move || (!query.with(|q| q.is_empty())).then(|| view! {
                    <button type="button" class="asset-search-x" aria-label="Clear search" on:click=move |_| query.set(String::new())><crate::icons::Icon name="close" size=14/></button>
                })}
                </div>
                <a class="btn ghost small" href="/image-sets" title="Plan a whole set of brand images at once"><crate::icons::Icon name="image" size=14/>"Image set"</a>
                <a class="icon-btn" download="" rel="external" href="/files/assets.zip" title="Download every approved file (.zip)" aria-label="Download every approved file"><crate::icons::Icon name="download" size=18/></a>
            </div>
            <div class="filters kinds" role="group" aria-label="Show">
                {KINDS.iter().map(|(k, l)| {
                    let pict = kind_icon(k);
                    let k = k.to_string();
                    let (k2, k3) = (k.clone(), k.clone());
                    view! { <button class="chip" type="button" class:on=move || kind.with(|c| *c == k2) aria-pressed=move || kind.with(|c| *c == k).to_string()
                        on:click=move |_| kind.set(k3.clone())><crate::icons::Icon name=pict size=16/>{*l}</button> }
                }).collect_view()}
            </div>
            <Suspense fallback=|| view! { <div class="skeleton"></div> }>
                {move || Suspend::new(async move {
                    let items = assets.await.unwrap_or_default();
                    let searching = !asked.get_untracked().is_empty();
                    if items.is_empty() && searching {
                        view! {
                            <div class="empty-state">
                                <h2>"Nothing matches"</h2>
                                <p>{format!("No assets with “{}” in the name.", asked.get_untracked())}</p>
                                <button type="button" class="btn ghost" on:click=move |_| query.set(String::new())>"Clear the search"</button>
                            </div>
                        }.into_any()
                    } else if items.is_empty() {
                        view! {
                            <div class="empty-state">
                                <div class="empty-art" aria-hidden="true"><crate::icons::Icon name="assets" size=96 stroke=1.25/></div>
                                <h2>"Nothing here yet"</h2>
                                <p>"Ask in chat and it lands here, already checked against your brand."</p>
                                {move || {
                                    let k = kind.get();
                                    let ask = match k.as_str() {
                                        "business_card" => "Design a business card",
                                        "email_signature" => "Make my email signature",
                                        "social_post" => "Make a social post",
                                        "video" => "Make a short video",
                                        "image" => "Make an image",
                                        "icon_set" => "Make an icon set for my services",
                                        "pdf" => "Make a one-page flyer",
                                        _ => "Make me a logo",
                                    };
                                    view! { <a class="btn primary" href=format!("/?ask={}", ask.replace(' ', "%20"))><crate::icons::Icon name=kind_icon(&k) size=18/>{ask}</a> }
                                }}
                            </div>
                        }.into_any()
                    } else {
                        view! { <div class="asset-grid">{items.into_iter().map(|c| view! { <AssetTile card=c/> }).collect_view()}</div> }.into_any()
                    }
                })}
            </Suspense>
        </section>
    }
}

/// An action that waits for the owner (publish, roll back, …).
#[component]
pub fn ApprovalCard(item: ApprovalView) -> impl IntoView {
    let item = RwSignal::new(item);
    let working = RwSignal::new(false);
    let decide = move |approve: bool| {
        working.set(true);
        let id = item.get_untracked().id;
        leptos::task::spawn_local(async move {
            match decide_approval(id, approve).await {
                Ok(v) => item.set(v),
                Err(e) => item.update(|i| i.result = Some(e.to_string().replace("error running server function: ", ""))),
            }
            working.set(false);
        });
    };
    view! {
        {move || {
            let i = item.get();
            let pending = i.status == "pending";
            view! {
                <div class="approval" data-status=i.status.clone()>
                    <div class="approval-text">
                        <p class="approval-summary">{i.summary.clone()}</p>
                        <p class="note" data-tone=if pending { "needs" } else { "done" }>{if pending { "Needs your OK before it goes out." } else if i.status == "approved" { "Approved." } else { "Declined." }}</p>
                        {i.result.clone().map(|r| view! { <p class="approval-result">{r}</p> })}
                    </div>
                    {pending.then(|| view! {
                        <div class="approval-actions">
                            <button class="btn ghost small" disabled=move || working.get() on:click=move |_| decide(false)>"Not now"</button>
                            <button class="btn primary small" disabled=move || working.get() on:click=move |_| decide(true)>
                                {move || if working.get() { "Working…" } else { "Approve" }}
                            </button>
                        </div>
                    })}
                </div>
            }
        }}
    }
}

#[cfg(test)]
mod tests {
    #[test]
    fn spec_values() {
        assert_eq!(super::day(1_795_442_384), "23 Nov 2026");
        assert_eq!(super::day(0), "1 Jan 1970");
        assert_eq!(super::format_of("image/svg+xml"), "SVG");
        assert_eq!(super::format_of("application/postscript"), "EPS");
        assert_eq!(super::format_of("text/html; charset=utf-8"), "HTML");
    }
}
