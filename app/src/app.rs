use crate::pages::{assets::AssetsPanel, chat::ChatPage, login::LoginPage, panels::*, setup::SetupPage};
use leptos::prelude::*;
use leptos_meta::{provide_meta_context, Link, Meta, MetaTags, Stylesheet, Title};
use leptos_router::components::{Outlet, ParentRoute, Route, Router, Routes, A};
use leptos_router::path;

pub fn shell(options: LeptosOptions) -> impl IntoView {
    // Per-request CSP nonce minted by the security middleware; Leptos stamps it
    // on its hydration scripts so the admin CSP needs no 'unsafe-inline'.
    #[cfg(feature = "ssr")]
    let theme = use_context::<http::request::Parts>().and_then(|parts| {
        if let Some(n) = parts.extensions.get::<crate::server::CspNonce>() {
            provide_context(leptos::nonce::Nonce::from_value(n.0.clone()));
        }
        theme_from_cookies(&parts.headers)
    });
    #[cfg(not(feature = "ssr"))]
    let theme: Option<&'static str> = None;
    view! {
        <!DOCTYPE html>
        <html lang="en" data-theme=theme>
            <head>
                <meta charset="utf-8"/>
                <meta name="viewport" content="width=device-width, initial-scale=1"/>
                <meta name="color-scheme" content="light dark"/>
                <AutoReload options=options.clone()/>
                <HydrationScripts options/>
                <MetaTags/>
            </head>
            <body>
                <App/>
            </body>
        </html>
    }
}

/// The light/dark choice from the switch (`jugg_theme` cookie), so the page is
/// drawn in it from the first paint. `None` follows the system setting.
#[cfg(feature = "ssr")]
fn theme_from_cookies(headers: &http::HeaderMap) -> Option<&'static str> {
    headers
        .get_all(http::header::COOKIE)
        .iter()
        .filter_map(|v| v.to_str().ok())
        .flat_map(|h| h.split(';'))
        .filter_map(|kv| kv.trim().split_once('='))
        .find(|(k, _)| *k == THEME_COOKIE)
        .and_then(|(_, v)| match v {
            "light" => Some("light"),
            "dark" => Some("dark"),
            _ => None,
        })
}

const THEME_COOKIE: &str = "jugg_theme";

/// The light/dark switch (bottom left). `allowed` false (a brand without a dark
/// version) hides it and keeps pages light.
#[component]
pub fn ThemeSwitch(#[prop(into)] allowed: Signal<bool>) -> impl IntoView {
    let dark = RwSignal::new(false);
    Effect::new(move |_| dark.set(theme_is_dark()));
    // Callers create the switch once they know the answer (after the overview loads).
    Effect::new(move |_| {
        if !allowed.get() {
            set_theme("light");
            dark.set(false);
        }
    });
    let flip = move |_| {
        let next = !dark.get_untracked();
        set_theme(if next { "dark" } else { "light" });
        dark.set(next);
    };
    view! {
        <Show when=move || allowed.get()>
            <button type="button" class="theme-switch" on:click=flip aria-pressed=move || dark.get().to_string()
                title=move || if dark.get() { "Switch to light mode" } else { "Switch to dark mode" }>
                <span class="sr-only">"Dark mode"</span>
                <svg viewBox="0 0 24 24" width="18" height="18" aria-hidden="true" fill="none" stroke="currentColor" stroke-width="2" stroke-linecap="round">
                    {move || if dark.get() {
                        view! { <path d="M20 14.5A8 8 0 0 1 9.5 4 8 8 0 1 0 20 14.5z"/> }.into_any()
                    } else {
                        view! { <circle cx="12" cy="12" r="4"/><path d="M12 2v2M12 20v2M4.9 4.9l1.4 1.4M17.7 17.7l1.4 1.4M2 12h2M20 12h2M4.9 19.1l1.4-1.4M17.7 6.3l1.4-1.4"/> }.into_any()
                    }}
                </svg>
            </button>
        </Show>
    }
}

/// Is the page dark now (the switch's choice, else the system setting)?
fn theme_is_dark() -> bool {
    #[cfg(feature = "hydrate")]
    {
        let win = web_sys::window();
        let attr = win.as_ref().and_then(|w| w.document()).and_then(|d| d.document_element()).and_then(|e| e.get_attribute("data-theme"));
        match attr.as_deref() {
            Some("dark") => return true,
            Some("light") => return false,
            _ => {}
        }
        win.and_then(|w| w.match_media("(prefers-color-scheme: dark)").ok().flatten()).is_some_and(|m| m.matches())
    }
    #[cfg(not(feature = "hydrate"))]
    false
}

/// Apply a theme now and remember it for the next page load (a year).
fn set_theme(theme: &str) {
    #[cfg(feature = "hydrate")]
    {
        let Some(doc) = web_sys::window().and_then(|w| w.document()) else { return };
        if let Some(el) = doc.document_element() {
            let _ = el.set_attribute("data-theme", theme);
        }
        let cookie = format!("{THEME_COOKIE}={theme}; Path=/; Max-Age=31536000; SameSite=Strict");
        let _ = js_sys::Reflect::set(&doc, &"cookie".into(), &cookie.into());
    }
    #[cfg(not(feature = "hydrate"))]
    let _ = theme;
}

/// Adds a class to `<html>` in the browser (no-op on the server).
pub fn mark_root(class: &str) {
    #[cfg(feature = "hydrate")]
    if let Some(el) = web_sys::window().and_then(|w| w.document()).and_then(|d| d.document_element()) {
        let now = el.class_name();
        if !now.split_whitespace().any(|c| c == class) {
            el.set_class_name(format!("{now} {class}").trim());
        }
    }
    #[cfg(not(feature = "hydrate"))]
    let _ = class;
}

#[component]
pub fn App() -> impl IntoView {
    provide_meta_context();
    // Decorative pictograms wait for the browser, then draw themselves in.
    Effect::new(|_| mark_root("hydrated"));
    view! {
        <Stylesheet id="leptos" href="/pkg/juggernaught.css"/>
        <Stylesheet id="brand" href="/brand.css"/>
        <Link rel="preload" href="/fonts/PlusJakartaSans-Variable.woff2" as_="font" type_="font/woff2" crossorigin="anonymous"/>
        <Link rel="icon" href="/juggernaught.svg" type_="image/svg+xml"/>
        <Meta name="robots" content="noindex, nofollow"/>
        <Title text="Juggernaught"/>
        <Router>
            <Routes fallback=|| view! { <div class="empty">"Not found."</div> }>
                <Route path=path!("/setup") view=SetupPage/>
                <Route path=path!("/login") view=LoginPage/>
                <Route path=path!("/discover") view=crate::pages::discover::DiscoverPage/>
                <ParentRoute path=path!("") view=Workspace>
                    <Route path=path!("") view=ChatPage/>
                    <Route path=path!("assets") view=AssetsPanel/>
                    <Route path=path!("website") view=WebsitePanel/>
                    <Route path=path!("brand") view=BrandPanel/>
                    <Route path=path!("security") view=SecurityPanel/>
                    <Route path=path!("settings") view=SettingsPanel/>
                    <Route path=path!("go-live") view=crate::pages::golive::GoLivePage/>
                    <Route path=path!("image-sets") view=crate::pages::image_sets::ImageSetsPage/>
                </ParentRoute>
            </Routes>
        </Router>
        // First load: the Juggernaught mark draws itself in while the app wakes up,
        // then fades (see #boot in main.css). A fixed overlay, so it sits last: the
        // head tags above must be followed by the router for hydration to line up.
        <div id="boot" aria-hidden="true">
            <svg viewBox=crate::icons::APP_MARK_VIEWBOX width="120" height="120">
                <path class="boot-ink" d=crate::icons::APP_MARK_PATH pathLength="1"/>
            </svg>
        </div>
    }
}

/// The two-column workspace: sidebar + whatever route is active.
#[component]
fn Workspace() -> impl IntoView {
    let (open, set_open) = signal(false);
    let lightbox = LightboxCtx(RwSignal::new(None));
    provide_context(lightbox);
    let overview = Resource::new(|| (), |_| crate::api::get_overview());
    // Panels (e.g. Settings → Intelligence) refetch this to update the sidebar pill.
    provide_context(overview);
    // The chat in progress lives here, not in the chat page, so it's still there
    // after a look at Assets or Settings.
    let chat = crate::pages::chat::ChatSession::new();
    provide_context(chat);
    // Image categories for asset cards everywhere (chat included).
    let style_slots = crate::pages::assets::StyleSlots::new();
    provide_context(style_slots);
    Effect::new(move |prev: Option<()>| {
        if prev.is_none() {
            style_slots.load();
        }
    });
    let navigate = leptos_router::hooks::use_navigate();
    Effect::new(move |prev: Option<()>| {
        if prev.is_none() {
            section_shortcuts(navigate.clone());
        }
    });
    // Entrances play on in-app navigation only: the first, server-rendered paint is
    // already final, so a slow hydration never shows a half-drawn page. Each new
    // section also opens at its top.
    let location = leptos_router::hooks::use_location();
    Effect::new(move |prev: Option<String>| {
        let path = location.pathname.get();
        if prev.as_ref().is_some_and(|p| *p != path) {
            mark_root("went");
            // The viewer belongs to the page that opened it.
            lightbox.0.set(None);
            #[cfg(feature = "hydrate")]
            if let Some(main) = web_sys::window().and_then(|w| w.document()).and_then(|d| d.query_selector(".main").ok().flatten()) {
                main.set_scroll_top(0);
            }
        }
        path
    });
    view! {
        <div class="workspace" class:sidebar-open=open on:keydown=move |ev| if ev.key() == "Escape" && open.get_untracked() { set_open.set(false) }
            // Any link marked data-lightbox opens in the viewer instead of taking over the window.
            on:click=move |ev| open_marked_link(&ev, lightbox)>
            <aside class="sidebar" aria-label="Main">
                <div class="sidebar-top">
                    <A href="/" attr:class="mark-link">
                        <Suspense fallback=|| view! { <img class="mark-logo" src="/juggernaught.svg" alt="" width="56" height="56"/><span class="wordmark">"Juggernaught"</span> }>
                            {move || Suspend::new(async move {
                                match overview.await {
                                    Ok(o) if o.has_logo => view! {
                                        <img class="mark-img" src="/brand-mark.svg" alt="" width="72" height="72"/>
                                        <span class="wordmark">{o.business}</span>
                                    }.into_any(),
                                    _ => view! { <img class="mark-logo" src="/juggernaught.svg" alt="" width="56" height="56"/><span class="wordmark">"Juggernaught"</span> }.into_any(),
                                }
                            })}
                        </Suspense>
                    </A>
                    <button class="icon-btn only-mobile" aria-label="Close menu" on:click=move |_| set_open.set(false)><crate::icons::Icon name="close"/></button>
                </div>
                <A href="/" attr:class="new-chat" on:click=move |_| chat.reset()>
                    <span class="plus"><crate::icons::Icon name="plus" size=14/></span>"New chat"
                </A>
                <nav class="nav">
                    <NavItem href="/" no="1" label="Chat"/>
                    <NavItem href="/assets" no="2" label="Assets"/>
                    <NavItem href="/website" no="3" label="Website"/>
                    <NavItem href="/brand" no="4" label="Brand"/>
                    // No Security section: the app opens signed in. Sign-in methods and
                    // the audit log stay reachable from Settings (for browser sign-in).
                    <NavItem href="/settings" no="5" label="Settings"/>
                    <A href="/go-live" attr:class="nav-item" attr:aria-keyshortcuts="6">
                        <span class="nav-no" aria-hidden="true">"6"</span>
                        <crate::icons::Icon name="golive" size=20/>
                        <span class="nav-label">"Go live"</span>
                        <Suspense fallback=|| ()>
                            {move || Suspend::new(async move {
                                overview.await.ok().filter(|o| o.go_live_needs_you).map(|_| view! { <span class="nav-note">"needs you"</span> })
                            })}
                        </Suspense>
                    </A>
                </nav>
                <div class="sidebar-foot">
                    <Suspense fallback=|| view! { <span class="pill">"…"</span> }>
                        {move || Suspend::new(async move {
                            match overview.await {
                                Ok(o) => view! {
                                    <ThemeSwitch allowed=o.theme_switch/>
                                    <A href="/settings" attr:class="pill" attr:data-ready=o.provider_ready.to_string()>
                                        <span class="dot" aria-hidden="true"></span>{o.provider}
                                    </A>
                                }.into_any(),
                                Err(_) => view! { <span class="pill">"Offline"</span> }.into_any(),
                            }
                        })}
                    </Suspense>
                </div>
            </aside>
            <div class="scrim only-mobile" on:click=move |_| set_open.set(false)></div>
            <main class="main">
                <button class="icon-btn menu-btn only-mobile" aria-label="Open menu" on:click=move |_| set_open.set(true)><crate::icons::Icon name="menu" size=20/></button>
                <Outlet/>
            </main>
            <Lightbox/>
            <DownloadNote/>
            <crate::pages::account::PasskeyNudge/>
            <a class="app-mark" href="/settings" title="Juggernaught" aria-label="Juggernaught settings"><crate::icons::AppMark size=26/></a>
        </div>
    }
}

/// One picture, clip, recording or document in the viewer.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Shot {
    pub label: String,
    pub src: String,
    /// Shown on a dark ground (reversed logos).
    pub dark: bool,
    pub media: Media,
    /// A PDF (framed without a sandbox so the browser's PDF viewer runs).
    pub pdf: bool,
}

/// How the viewer shows a file.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Media {
    #[default]
    Image,
    Video,
    Audio,
    /// A PDF or HTML page, framed.
    Page,
    /// Nothing the viewer can draw (a ZIP, an EPS…): say so, offer the download.
    None,
}

impl Media {
    /// From a MIME type.
    pub fn of(mime: &str) -> Self {
        match mime.split(';').next().unwrap_or_default().trim() {
            m if m.starts_with("image/") => Media::Image,
            m if m.starts_with("video/") => Media::Video,
            m if m.starts_with("audio/") => Media::Audio,
            "application/pdf" | "text/html" | "text/plain" => Media::Page,
            _ => Media::None,
        }
    }
}

/// What the viewer shows: a title, one or more pictures, and downloads.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Shown {
    pub title: String,
    pub shots: Vec<Shot>,
    /// (label, url) — each a real download.
    pub downloads: Vec<(String, String)>,
    /// Text that goes with the picture: (heading, text), e.g. a style reference's
    /// notes and the prompt it was made with.
    pub notes: Vec<(String, String)>,
}

/// The workspace's one viewer; any page can open it.
#[derive(Clone, Copy)]
pub struct LightboxCtx(pub RwSignal<Option<Shown>>);

impl LightboxCtx {
    pub fn show(&self, s: Shown) {
        self.0.set(Some(s));
    }
}

/// `<a data-lightbox href=… data-title=… data-src=…>`: open it in the viewer.
fn open_marked_link(ev: &leptos::ev::MouseEvent, lb: LightboxCtx) {
    #[cfg(feature = "hydrate")]
    {
        use leptos::wasm_bindgen::JsCast;
        if ev.default_prevented() || ev.meta_key() || ev.ctrl_key() || ev.shift_key() || ev.button() != 0 {
            return;
        }
        let Some(a) = ev.target().and_then(|t| t.dyn_into::<web_sys::Element>().ok()).and_then(|el| el.closest("a[data-lightbox]").ok().flatten()) else { return };
        let Some(src) = a.get_attribute("data-src").or_else(|| a.get_attribute("href")) else { return };
        ev.prevent_default();
        let title = a.get_attribute("data-title").unwrap_or_default();
        let media = match a.get_attribute("data-lightbox").as_deref() {
            Some("video") => Media::Video,
            Some("audio") => Media::Audio,
            Some("page") => Media::Page,
            _ => Media::Image,
        };
        let downloads = a.get_attribute("data-download").map(|d| vec![("Download".to_string(), d)]).unwrap_or_default();
        let pdf = media == Media::Page && a.get_attribute("data-pdf").is_some();
        lb.show(Shown { title: title.clone(), shots: vec![Shot { label: title, src, dark: false, media, pdf }], downloads, notes: vec![] });
    }
    #[cfg(not(feature = "hydrate"))]
    let _ = (ev, lb);
}

/// A calm in-app viewer: the picture large on a dimmed page, other versions as
/// thumbnails, downloads underneath. Esc, the close button or the backdrop close it.
#[component]
fn Lightbox() -> impl IntoView {
    let lb = expect_context::<LightboxCtx>();
    let at = RwSignal::new(0usize);
    Effect::new(move |_| {
        if lb.0.with(|s| s.is_some()) {
            at.set(0);
            #[cfg(feature = "hydrate")]
            set_timeout(
                || {
                    use leptos::wasm_bindgen::JsCast;
                    if let Some(el) = web_sys::window().and_then(|w| w.document()).and_then(|d| d.query_selector(".lightbox-close").ok().flatten()).and_then(|e| e.dyn_into::<web_sys::HtmlElement>().ok()) {
                        let _ = el.focus();
                    }
                },
                std::time::Duration::from_millis(20),
            );
        }
    });
    let close = move || lb.0.set(None);
    let count = move || lb.0.with(|s| s.as_ref().map(|s| s.shots.len()).unwrap_or(0));
    let on_key = move |ev: leptos::ev::KeyboardEvent| match ev.key().as_str() {
        "Escape" => {
            ev.stop_propagation();
            close()
        }
        "ArrowRight" if count() > 1 => at.update(|a| *a = (*a + 1) % count()),
        "ArrowLeft" if count() > 1 => at.update(|a| *a = (*a + count() - 1) % count()),
        _ => {}
    };
    move || {
        lb.0.get().map(|s| {
            let shots = s.shots.clone();
            let many = shots.len() > 1;
            let shots2 = shots.clone();
            view! {
                <div class="lightbox" role="dialog" aria-modal="true" aria-label=s.title.clone() on:keydown=on_key
                    on:click=move |ev| {
                        #[cfg(feature = "hydrate")]
                        {
                            use leptos::wasm_bindgen::JsCast;
                            if ev.target().and_then(|t| t.dyn_into::<web_sys::Element>().ok()).is_some_and(|el| el.class_list().contains("lightbox")) {
                                close();
                            }
                        }
                        #[cfg(not(feature = "hydrate"))]
                        let _ = ev;
                    }>
                    <div class="lightbox-card">
                        <header class="lightbox-head">
                            <h2>{s.title.clone()}</h2>
                            <button type="button" class="icon-btn lightbox-close" aria-label="Close" on:click=move |_| close()><crate::icons::Icon name="close" size=20/></button>
                        </header>
                        {move || {
                            // A viewer of text only (a category's prompt seed) has no picture.
                            if shots.is_empty() {
                                return ().into_any();
                            }
                            let shot = shots.get(at.get()).cloned().unwrap_or_default();
                            view! {
                                <figure class="lightbox-stage" class:dark=shot.dark>
                                    {match shot.media {
                                        Media::Video => view! { <video src=shot.src.clone() controls=true autoplay=true playsinline=true preload="metadata"></video> }.into_any(),
                                        Media::Audio => view! {
                                            <div class="lightbox-audio">
                                                <crate::icons::Icon name="mic" size=56 stroke=1.5/>
                                                <audio src=shot.src.clone() controls=true autoplay=true preload="metadata"></audio>
                                            </div>
                                        }.into_any(),
                                        // HTML stays sandboxed; a PDF needs the browser's own viewer, which won't run sandboxed.
                                        Media::Page if shot.pdf => view! { <iframe class="lightbox-page" src=shot.src.clone() title=shot.label.clone()></iframe> }.into_any(),
                                        Media::Page => view! { <iframe class="lightbox-page" src=shot.src.clone() title=shot.label.clone() sandbox=""></iframe> }.into_any(),
                                        Media::None => view! {
                                            <div class="lightbox-none">
                                                <crate::icons::Icon name="doc" size=56 stroke=1.5/>
                                                <p>"There's no preview for this kind of file."</p>
                                            </div>
                                        }.into_any(),
                                        Media::Image => view! { <img src=shot.src.clone() alt=shot.label.clone()/> }.into_any(),
                                    }}
                                    {(many && !shot.label.is_empty()).then(|| view! { <figcaption>{shot.label.clone()}</figcaption> })}
                                </figure>
                            }.into_any()
                        }}
                        {many.then(|| view! {
                            <ul class="lightbox-thumbs" aria-label="Versions">
                                {shots2.into_iter().enumerate().map(|(i, sh)| view! {
                                    <li><button type="button" class:dark=sh.dark aria-pressed=move || (at.get() == i).to_string() aria-label=sh.label.clone() title=sh.label.clone()
                                        on:click=move |_| at.set(i)><img src=sh.src.clone() alt=""/></button></li>
                                }).collect_view()}
                            </ul>
                        })}
                        {(!s.notes.is_empty()).then(|| view! {
                            <div class="lightbox-notes">
                                {s.notes.iter().map(|(h, t)| view! {
                                    <section><h3>{h.clone()}</h3>{t.lines().map(|l| view! { <p>{l.to_string()}</p> }).collect_view()}</section>
                                }).collect_view()}
                            </div>
                        })}
                        {(!s.downloads.is_empty()).then(|| view! {
                            <div class="lightbox-downloads">
                                <span class="lightbox-label"><crate::icons::Icon name="download" size=16/>"Download"</span>
                                {s.downloads.iter().map(|(label, url)| view! { <a class="btn ghost small" download="" rel="external" href=url.clone()>{label.clone()}</a> }).collect_view()}
                            </div>
                        })}
                    </div>
                </div>
            }
        })
    }
}

/// The notice on screen: (file name, saved?, which download).
type Note = RwSignal<Option<(String, bool, u32)>>;
#[cfg(feature = "hydrate")]
static DOWNLOAD_NOTE: std::sync::Mutex<Option<Note>> = std::sync::Mutex::new(None);
#[cfg(feature = "hydrate")]
static DOWNLOAD_LISTENING: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);

/// The desktop app's word that a download landed (WebKit shows nothing itself):
/// "Saved … to Downloads", with Show in Finder. The shell sends a `jugg-download`
/// event with `{name, ok}`; in a browser the browser's own download UI does this.
#[component]
fn DownloadNote() -> impl IntoView {
    let note: Note = RwSignal::new(None);
    // The one window listener (added once per page load) shows the notice in
    // whichever workspace is on screen: it remounts after /discover or /login.
    #[cfg(feature = "hydrate")]
    {
        *DOWNLOAD_NOTE.lock().unwrap_or_else(|e| e.into_inner()) = Some(note);
        Effect::new(move |prev: Option<()>| {
            if prev.is_some() || DOWNLOAD_LISTENING.swap(true, std::sync::atomic::Ordering::Relaxed) {
                return;
            }
            use leptos::wasm_bindgen::{closure::Closure, JsCast};
            let Some(win) = web_sys::window() else { return };
            let seq = std::rc::Rc::new(std::cell::Cell::new(0u32));
            let handler = Closure::<dyn Fn(web_sys::CustomEvent)>::new(move |ev: web_sys::CustomEvent| {
                let Some(note) = *DOWNLOAD_NOTE.lock().unwrap_or_else(|e| e.into_inner()) else { return };
                let d = ev.detail();
                let name = js_sys::Reflect::get(&d, &"name".into()).ok().and_then(|v| v.as_string()).unwrap_or_default();
                let ok = js_sys::Reflect::get(&d, &"ok".into()).ok().and_then(|v| v.as_bool()).unwrap_or(false);
                let n = seq.get() + 1;
                seq.set(n);
                note.set(Some((name, ok, n)));
                // Fade after a while unless a newer download replaced it (or the page went).
                set_timeout(move || if note.try_with_untracked(|x| x.as_ref().is_some_and(|x| x.2 == n)) == Some(true) { note.set(None) }, std::time::Duration::from_secs(7));
            });
            let _ = win.add_event_listener_with_callback("jugg-download", handler.as_ref().unchecked_ref());
            handler.forget();
        });
    }
    move || {
        note.get().map(|(name, ok, _)| {
            let reveal = format!("/native/reveal?f={}", query_encode(&name));
            view! {
                <div class="dl-note" role="status" data-ok=ok.to_string()>
                    <crate::icons::Icon name=if ok { "download" } else { "warning" } size=20/>
                    <p>{if ok { format!("Saved “{name}” to Downloads.") } else { "That download didn't finish. Try again.".to_string() }}</p>
                    {(ok && !name.is_empty()).then(|| view! { <a class="btn ghost small" rel="external" href=reveal>"Show in Finder"</a> })}
                    <button type="button" class="icon-btn" aria-label="Dismiss" on:click=move |_| note.set(None)><crate::icons::Icon name="close" size=16/></button>
                </div>
            }
        })
    }
}

/// Percent-encode a file name for a query string.
fn query_encode(s: &str) -> String {
    s.bytes()
        .map(|b| match b {
            b'A'..=b'Z' | b'a'..=b'z' | b'0'..=b'9' | b'-' | b'_' | b'.' | b'~' => (b as char).to_string(),
            _ => format!("%{b:02X}"),
        })
        .collect()
}

/// One manual section. Its number is also its keyboard shortcut (press 1–6).
#[component]
fn NavItem(href: &'static str, no: &'static str, label: &'static str) -> impl IntoView {
    view! {
        <A href=href attr:class="nav-item" attr:aria-keyshortcuts=no exact=true>
            <span class="nav-no" aria-hidden="true">{no}</span>
            <crate::icons::Icon name=crate::icons::section_icon(no) size=20/>
            <span class="nav-label">{label}</span>
        </A>
    }
}

/// Section numbers double as shortcuts, like a manual's tabs: 1 Chat … 6 Go live.
/// Ignored while typing, and with any modifier held.
fn section_shortcuts(navigate: impl Fn(&str, leptos_router::NavigateOptions) + Clone + 'static) {
    #[cfg(not(feature = "hydrate"))]
    let _ = navigate;
    #[cfg(feature = "hydrate")]
    {
        use leptos::wasm_bindgen::{closure::Closure, JsCast};
        // Once per page load: the workspace remounts after /discover or /login, and
        // the router (and so `navigate`) outlives it.
        static ADDED: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);
        if ADDED.swap(true, std::sync::atomic::Ordering::Relaxed) {
            return;
        }
        let Some(win) = web_sys::window() else { return };
        let handler = Closure::<dyn Fn(web_sys::KeyboardEvent)>::new(move |ev: web_sys::KeyboardEvent| {
            if ev.ctrl_key() || ev.meta_key() || ev.alt_key() || ev.default_prevented() {
                return;
            }
            let typing = ev.target().and_then(|t| t.dyn_into::<web_sys::Element>().ok()).is_some_and(|el| {
                matches!(el.tag_name().as_str(), "INPUT" | "TEXTAREA" | "SELECT") || el.closest("[contenteditable]").ok().flatten().is_some()
            });
            if typing {
                return;
            }
            let to = match ev.key().as_str() {
                "1" => "/",
                "2" => "/assets",
                "3" => "/website",
                "4" => "/brand",
                "5" => "/settings",
                "6" => "/go-live",
                _ => return,
            };
            ev.prevent_default();
            navigate(to, Default::default());
        });
        let _ = win.add_event_listener_with_callback("keydown", handler.as_ref().unchecked_ref());
        handler.forget();
    }
}

#[cfg(all(test, feature = "ssr"))]
mod tests {
    use super::*;

    #[test]
    fn theme_cookie_is_light_dark_or_system() {
        let h = |v: &str| {
            let mut m = http::HeaderMap::new();
            m.insert(http::header::COOKIE, v.parse().unwrap());
            m
        };
        assert_eq!(theme_from_cookies(&h("a=b; jugg_theme=dark")), Some("dark"));
        assert_eq!(theme_from_cookies(&h("jugg_theme=light")), Some("light"));
        assert_eq!(theme_from_cookies(&h("jugg_theme=\"><script>")), None, "only the two values");
        assert_eq!(theme_from_cookies(&h("other=dark")), None);
    }
}
