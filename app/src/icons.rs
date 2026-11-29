//! The workspace's pictograms: one rounded line family.
//!
//! Drawn on a 24px grid with an even 2px stroke, round caps and joins, rounded
//! corners and generous inner space, in `currentColor`. One idea per icon, no fills,
//! so they read at 16px and sit quietly beside text.
use leptos::prelude::*;

/// The path for a pictogram (stroked, never filled).
fn glyph(name: &str) -> &'static str {
    match name {
        "chat" => "M12 4c4.97 0 9 3.13 9 7s-4.03 7-9 7c-1.1 0-2.15-.15-3.12-.43L4 20l1.3-3.9C3.85 14.8 3 13 3 11c0-3.87 4.03-7 9-7z",
        "assets" => "M12 3l9 4.5-9 4.5-9-4.5zM3 12l9 4.5 9-4.5M3 16.5l9 4.5 9-4.5",
        "website" => "M5.5 4h13a2.5 2.5 0 0 1 2.5 2.5v11a2.5 2.5 0 0 1 -2.5 2.5h-13a2.5 2.5 0 0 1 -2.5 -2.5v-11a2.5 2.5 0 0 1 2.5 -2.5zM3 9h18M6.5 6.5h.01M9.5 6.5h.01M12.5 6.5h.01",
        "brand" => "M6 4h12l4 5-10 12L2 9zM2 9h20M10 4L8 9l4 12 4-12-2-5",
        "security" => "M12 3c2.7 1.5 5.4 2.3 8 2.5V12c0 4.4-3.4 7.6-8 9-4.6-1.4-8-4.6-8-9V5.5C6.6 5.3 9.3 4.5 12 3zM8.5 12l2.5 2.5 4.5-5",
        "settings" => "M10.61 5.14L10.92 3.06L13.08 3.06L13.39 5.14L15.87 6.17L17.56 4.92L19.08 6.44L17.83 8.13L18.86 10.61L20.94 10.92L20.94 13.08L18.86 13.39L17.83 15.87L19.08 17.56L17.56 19.08L15.87 17.83L13.39 18.86L13.08 20.94L10.92 20.94L10.61 18.86L8.13 17.83L6.44 19.08L4.92 17.56L6.17 15.87L5.14 13.39L3.06 13.08L3.06 10.92L5.14 10.61L6.17 8.13L4.92 6.44L6.44 4.92L8.13 6.17zM12 9a3 3 0 1 1 0 6a3 3 0 1 1 0 -6z",
        "golive" => "M10 14.5L9.5 14 6 10.5c2.5-5 7-7.5 15-7.5 0 8-2.5 12.5-7.5 15zM6 10.5H3l2.5-4h4.5M13.5 18v3l4-2.5V14M6.5 14.5c-1.5.5-2.6 2.6-3 6 3.4-.4 5.5-1.5 6-3M16.5 6a1.75 1.75 0 1 1 0 3.5 1.75 1.75 0 0 1 0-3.5z",
        "logo" => "M12 21l-5-8 2-6h6l2 6zM9 3h6v4H9zM12 21v-7M12 11a1.5 1.5 0 1 1 0 3a1.5 1.5 0 1 1 0 -3z",
        "card" => "M4.5 5h15a2.5 2.5 0 0 1 2.5 2.5v9a2.5 2.5 0 0 1 -2.5 2.5h-15a2.5 2.5 0 0 1 -2.5 -2.5v-9a2.5 2.5 0 0 1 2.5 -2.5zM6.5 9h3a1 1 0 0 1 1 1v3a1 1 0 0 1 -1 1h-3a1 1 0 0 1 -1 -1v-3a1 1 0 0 1 1 -1zM13.5 10h5M13.5 13.5h3.5",
        "mail" => "M12 8a4 4 0 1 1 0 8a4 4 0 1 1 0 -8zM16 8v5a2.5 2.5 0 0 0 5 0v-1a9 9 0 1 0-3.5 7.1",
        "social" => "M3 10v4a1 1 0 0 0 1 1h3l6 4V5L7 9H4a1 1 0 0 0-1 1zM7 15l1.5 5h2.5L10 16.3M17 9.5a3.5 3.5 0 0 1 0 5M19.5 6.5L21 5M19.5 17.5L21 19",
        "video" => "M6 5h12a3 3 0 0 1 3 3v8a3 3 0 0 1 -3 3h-12a3 3 0 0 1 -3 -3v-8a3 3 0 0 1 3 -3zM10 9.5v5l4.5-2.5z",
        "image" => "M5.5 4h13a2.5 2.5 0 0 1 2.5 2.5v11a2.5 2.5 0 0 1 -2.5 2.5h-13a2.5 2.5 0 0 1 -2.5 -2.5v-11a2.5 2.5 0 0 1 2.5 -2.5zM3 16l5-5 4 4 2.5-2.5L21 19M16 7a1.5 1.5 0 1 1 0 3a1.5 1.5 0 1 1 0 -3z",
        "doc" => "M7 3h7l5 5v11a2 2 0 0 1-2 2H7a2 2 0 0 1-2-2V5a2 2 0 0 1 2-2zM14 3v5h5M9 12h6M9 16h4",
        "page" => "M5.5 4h13a2.5 2.5 0 0 1 2.5 2.5v11a2.5 2.5 0 0 1 -2.5 2.5h-13a2.5 2.5 0 0 1 -2.5 -2.5v-11a2.5 2.5 0 0 1 2.5 -2.5zM3 9h18M7 13h10M7 16.5h6",
        "edit" => "M16.5 3.5a2.12 2.12 0 0 1 3 3L8 18l-4 1 1-4zM14.5 5.5l3 3",
        "search" => "M10.5 4a6.5 6.5 0 1 1 0 13a6.5 6.5 0 1 1 0 -13zM15.5 15.5L20 20",
        "iconset" => "M6 4h3a2 2 0 0 1 2 2v3a2 2 0 0 1 -2 2h-3a2 2 0 0 1 -2 -2v-3a2 2 0 0 1 2 -2zM15 4h3a2 2 0 0 1 2 2v3a2 2 0 0 1 -2 2h-3a2 2 0 0 1 -2 -2v-3a2 2 0 0 1 2 -2zM6 13h3a2 2 0 0 1 2 2v3a2 2 0 0 1 -2 2h-3a2 2 0 0 1 -2 -2v-3a2 2 0 0 1 2 -2zM15 13h3a2 2 0 0 1 2 2v3a2 2 0 0 1 -2 2h-3a2 2 0 0 1 -2 -2v-3a2 2 0 0 1 2 -2z",
        "grid" => "M6 4h3a2 2 0 0 1 2 2v3a2 2 0 0 1 -2 2h-3a2 2 0 0 1 -2 -2v-3a2 2 0 0 1 2 -2zM15 4h3a2 2 0 0 1 2 2v3a2 2 0 0 1 -2 2h-3a2 2 0 0 1 -2 -2v-3a2 2 0 0 1 2 -2zM6 13h3a2 2 0 0 1 2 2v3a2 2 0 0 1 -2 2h-3a2 2 0 0 1 -2 -2v-3a2 2 0 0 1 2 -2zM15 13h3a2 2 0 0 1 2 2v3a2 2 0 0 1 -2 2h-3a2 2 0 0 1 -2 -2v-3a2 2 0 0 1 2 -2z",
        "sparkle" => "M10 4c.5 3.5 2.5 5.5 6 6-3.5.5-5.5 2.5-6 6-.5-3.5-2.5-5.5-6-6 3.5-.5 5.5-2.5 6-6zM18.5 3c.2 1.2.8 1.8 2 2-1.2.2-1.8.8-2 2-.2-1.2-.8-1.8-2-2 1.2-.2 1.8-.8 2-2zM18 15c.3 1.6 1 2.3 2.5 2.5-1.5.3-2.2 1-2.5 2.5-.3-1.5-1-2.2-2.5-2.5 1.5-.2 2.2-.9 2.5-2.5z",
        "menu" => "M4 6h16M4 12h16M4 18h16",
        "plus" => "M12 5v14M5 12h14",
        "send" => "M21 3L3 10.5l7 2.5 2.5 7zM21 3L10 13",
        "next" => "M5 12h14M13 6l6 6-6 6",
        "back" => "M19 12H5M11 6l-6 6 6 6",
        "check" => "M5 12.5l4.5 4.5L19 7.5",
        "close" => "M6 6l12 12M18 6L6 18",
        "thumb-up" => "M7 11v9H4v-9zM7 11l4-7a2 2 0 0 1 2.5 2.4L12.5 10H18a2 2 0 0 1 2 2.3l-1.2 6A2 2 0 0 1 16.8 20H7",
        "thumb-down" => "M7 13V4H4v9zM7 13l4 7a2 2 0 0 0 2.5-2.4L12.5 14H18a2 2 0 0 0 2-2.3l-1.2-6A2 2 0 0 0 16.8 4H7",
        "cards" => "M9 4h9a2 2 0 0 1 2 2v12a2 2 0 0 1-2 2H9a2 2 0 0 1-2-2V6a2 2 0 0 1 2-2zM4 7v10.5A2.5 2.5 0 0 0 6.5 20",
        "mic" => "M12 3a3 3 0 0 1 3 3v6a3 3 0 0 1 -6 0v-6a3 3 0 0 1 3 -3zM5.5 11.5a6.5 6.5 0 0 0 13 0M12 18v3M9 21h6",
        "stop" => "M8 6h8a2 2 0 0 1 2 2v8a2 2 0 0 1 -2 2h-8a2 2 0 0 1 -2 -2v-8a2 2 0 0 1 2 -2z",
        "attach" => "M20 11.5l-8.2 8.2a5 5 0 0 1-7-7L13 4.5a3.3 3.3 0 0 1 4.7 4.7l-8.2 8.2a1.7 1.7 0 0 1-2.4-2.4l7.5-7.5",
        "download" => "M7 18a4.5 4.5 0 0 1-.6-9A6 6 0 0 1 18 8.5a4 4 0 0 1-.5 9.5M12 12v8M9 17l3 3 3-3",
        "external" => "M14 4h6v6M20 4l-9 9M19 14v4a2 2 0 0 1-2 2H6a2 2 0 0 1-2-2V7a2 2 0 0 1 2-2h4",
        "copy" => "M10 8h8a2 2 0 0 1 2 2v8a2 2 0 0 1 -2 2h-8a2 2 0 0 1 -2 -2v-8a2 2 0 0 1 2 -2zM16 8V6a2 2 0 0 0-2-2H6a2 2 0 0 0-2 2v8a2 2 0 0 0 2 2h2",
        "undo" => "M9 14L4 9l5-5M4 9h10.5a5.5 5.5 0 0 1 0 11H11",
        "trash" => "M4 7h16M10 3.5h4M6 7l1 12a2 2 0 0 0 2 2h6a2 2 0 0 0 2-2l1-12M10 11v6M14 11v6",
        "stamp" => "M12 3H5a2 2 0 0 0-2 2v7l9 9 9-9zM7.5 6a1.5 1.5 0 1 1 0 3a1.5 1.5 0 1 1 0 -3z",
        "rollback" => "M20 11a8 8 0 0 0-14.6-4.5M4 4v4h4M4 13a8 8 0 0 0 14.6 4.5M20 20v-4h-4",
        "globe" => "M12 3a9 9 0 1 1 0 18a9 9 0 1 1 0 -18zM3 12h18M4.5 7.5h15M4.5 16.5h15M12 3c2.5 2.6 3.8 5.6 3.8 9s-1.3 6.4-3.8 9c-2.5-2.6-3.8-5.6-3.8-9S9.5 5.6 12 3z",
        "key" => "M15.5 4a4.5 4.5 0 1 1 0 9a4.5 4.5 0 1 1 0 -9zM12.3 11.7L4 20M6.5 17.5l2 2M9 15l2 2",
        "lock" => "M7 11h10a2 2 0 0 1 2 2v6a2 2 0 0 1 -2 2h-10a2 2 0 0 1 -2 -2v-6a2 2 0 0 1 2 -2zM8 11V7a4 4 0 0 1 8 0v4M12 15v2",
        "phone" => "M9 3h6a3 3 0 0 1 3 3v12a3 3 0 0 1 -3 3h-6a3 3 0 0 1 -3 -3v-12a3 3 0 0 1 3 -3zM10.5 18h3",
        "warning" => "M12 4L2.5 20h19zM12 10v4.5M12 17.5h.01",
        "bolt" => "M13 3L5 14h6l-1 7 8-11h-6z",
        "eye" => "M2.5 12C4.5 7.5 8 5 12 5s7.5 2.5 9.5 7c-2 4.5-5.5 7-9.5 7s-7.5-2.5-9.5-7zM12 9a3 3 0 1 1 0 6a3 3 0 1 1 0 -6z",
        "inbox" => "M4.5 4h15A1.5 1.5 0 0 1 21 5.5V9H3V5.5A1.5 1.5 0 0 1 4.5 4zM5 9v9a2 2 0 0 0 2 2h10a2 2 0 0 0 2-2V9M10 13h4",
        "wrench" => "M15 3.5a5 5 0 0 0-4.6 6.8L3.8 16.9a2.12 2.12 0 0 0 3 3l6.6-6.6A5 5 0 0 0 20.5 9l-3 3-3-.5-.5-3z",
        "server" => "M10.5 3h3a1.5 1.5 0 0 1 1.5 1.5v2a1.5 1.5 0 0 1 -1.5 1.5h-3a1.5 1.5 0 0 1 -1.5 -1.5v-2a1.5 1.5 0 0 1 1.5 -1.5zM3.5 16h3a1.5 1.5 0 0 1 1.5 1.5v2a1.5 1.5 0 0 1 -1.5 1.5h-3a1.5 1.5 0 0 1 -1.5 -1.5v-2a1.5 1.5 0 0 1 1.5 -1.5zM10.5 16h3a1.5 1.5 0 0 1 1.5 1.5v2a1.5 1.5 0 0 1 -1.5 1.5h-3a1.5 1.5 0 0 1 -1.5 -1.5v-2a1.5 1.5 0 0 1 1.5 -1.5zM17.5 16h3a1.5 1.5 0 0 1 1.5 1.5v2a1.5 1.5 0 0 1 -1.5 1.5h-3a1.5 1.5 0 0 1 -1.5 -1.5v-2a1.5 1.5 0 0 1 1.5 -1.5zM12 8v8M5 16v-2.5h14V16",
        _ => "",
    }
}

/// Juggernaught's own mark (the "J."), from `logo.svg` / `logo-darkmode.svg`.
pub const APP_MARK_VIEWBOX: &str = "417 432 420 420";
pub const APP_MARK_PATH: &str = "M710,550l.3,50.5c.2,39,2.4,79.9-5.8,118.4-10.2,48-38.4,91.9-85.8,109.6-12.3,4.6-25.2,8.6-38.4,9.1-20.3.8-40.2.9-59.8-4.6-46.6-13.1-92.1-57-85.5-109.2,1.5-11.9,7.2-22.6,14.1-32.2,13.2-18.5,38.3-28,60.4-22.5,16.5,4.1,27.7,21.1,30.5,36.9,2,1.1,3.5,5.1,5,7.5,2.8,4,6.4,7.7,11,9.5,4.2,1.7,8.4,2.7,13,2.7,30.4-.1,33.1-35.4,34.1-58.2l.4-16.3v-75.8c0-7.6.2-14.9-.5-22.4-5.2-1.9-10.8-1.7-17.4-2-11.8-.5-24.7-.8-35.7-6-38.3-18-35.7-72.8.1-92,12.5-6.7,28.1-7.4,41.7-7.5l56.5-.3,55.8.3,14,.5-1.1.5c0,0,13.2,3.8,16.1,5.5,24.8,14.2,30.7,55.5,13.5,77-6.8,8.5-14.9,14.2-25.3,17.5C717.4,547.8,713.6,548.4,710,550ZM686,533c2.3-1.2,4.1-4.3,7.2-5.5,5.6-2.1,12.1-1.7,18-3,10.8-2.2,18.3-10.5,19.9-21.3.7-4.3.6-8.4,0-12.7-.8-5-2.6-9.2-5.7-13.2-4.7-6.2-8.9-4.7-13.7-7.8l.4-.5-15.1-.6-57.1-.3-56.7.3-14.2.6,1.3.5-8.3,3c-3.2,1.7-6.4,3.5-8.8,6.2-1.7,1.9-3.4,5.4-5.2,6.3-.9,5-2,9.1-2,14.5,0,3.9,0,6.9,1,10.5,4.4,16.6,27.9,16.6,40.3,17.1l12.9.4c7.3.3,19.4-.6,24.3,6.7l1.5,2.7.5,1.5.5-1.7c2,21.9.8,43.9.8,65.9,0,31.9,2.5,66.2-4.3,98-4.5,21.1-17.7,43.9-40.6,48.4-6.5,1.2-13.6.9-20.2.5-8.1-.5-16.7-3.6-23.5-8-8.2-5.2-15.6-14.4-19.2-23.4-2-5-3.2-10.3-5.5-15.1-2.1-4.5-6.9-6.9-8.5-10-5.7-.9-10.9-2.1-16.7-1.1-23.9,4.4-31.9,29.1-27.3,50.7,7.3,33.7,41.1,58.5,73,65.9,14.9,3.5,30.6,3.9,45.7,2,11.3-1.3,23-4.8,33.3-9.5,34.2-15.7,56.5-48.9,64.5-85,8.4-37.7,6.1-76.4,6.4-114.9.1-16.6,0-48.9,1.1-70.8v2.7ZM769,719.2c32.7,0,55.6,28.5,50,61-4.6,26.6-30.8,44.1-56.6,42.3-30.7-2.1-50.1-35-43.4-63.6C724.3,736.3,746.2,719.2,769,719.2ZM742,784c2,1,4.1,5.3,6.1,7.4,3.7,3.8,9.2,6.6,14.3,7.7,22.7,4.5,42.7-19.8,32.6-41.2-8.8-18.7-36-22.3-49-5.9C737.4,762.8,739.7,771.6,742,784Z";

/// The Juggernaught mark in `currentColor` (the bottom-right badge, the loader).
#[component]
pub fn AppMark(#[prop(default = 28)] size: u32, #[prop(optional)] class: &'static str) -> impl IntoView {
    view! {
        <svg class=format!("app-mark-svg {class}") width=size height=size viewBox=APP_MARK_VIEWBOX aria-hidden="true" focusable="false">
            <path d=APP_MARK_PATH fill="currentColor"/>
        </svg>
    }
}

/// The pictogram for a manual section, by its rail number.
pub fn section_icon(no: &str) -> &'static str {
    match no {
        "1" => "chat",
        "2" => "assets",
        "3" => "website",
        "4" => "brand",
        "5" => "security",
        "6" => "settings",
        "7" => "golive",
        _ => "sparkle",
    }
}

/// A fitting pictogram for a suggestion or request, by the words in it.
pub fn icon_for_words(text: &str) -> &'static str {
    let t = text.to_ascii_lowercase();
    let has = |words: &[&str]| words.iter().any(|w| t.contains(w));
    if has(&["icon set", "icons", "pictogram"]) {
        "iconset"
    } else if has(&["signature", "email", "newsletter"]) {
        "mail"
    } else if has(&["business card", "card"]) {
        "card"
    } else if has(&["pdf", "flyer", "poster", "brochure", "document"]) {
        "doc"
    } else if has(&["post", "instagram", "social", "facebook", "story"]) {
        "social"
    } else if has(&["logo", "brand", "colour", "color", "font"]) {
        "logo"
    } else if has(&["site", "online", "page", "website", "domain", "live"]) {
        "website"
    } else if has(&["video", "clip", "reel"]) {
        "video"
    } else if has(&["photo", "image", "picture"]) {
        "image"
    } else if has(&["menu"]) {
        "doc"
    } else if has(&["connect", "claude", "codex", "intelligence", "api key"]) {
        "bolt"
    } else if has(&["secure", "security", "backup", "passkey"]) {
        "security"
    } else {
        "sparkle"
    }
}

/// A pictogram. `size` is the rendered square in px; `stroke` the ink weight in grid
/// units (2 for UI icons, lighter for the large plate pictograms).
#[component]
pub fn Icon(
    name: &'static str,
    #[prop(default = 18)] size: u32,
    #[prop(default = 2.0)] stroke: f32,
    #[prop(optional)] class: &'static str,
) -> impl IntoView {
    let ink = glyph(name);
    let class = if class.is_empty() { format!("icon i-{name}") } else { format!("icon i-{name} {class}") };
    view! {
        <svg class=class width=size height=size viewBox="0 0 24 24" fill="none" stroke="currentColor"
            stroke-width=stroke.to_string() stroke-linecap="round" stroke-linejoin="round" aria-hidden="true" focusable="false">
            <path class="ink" d=ink pathLength="1"/>
        </svg>
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_named_icon_has_ink() {
        for n in [
            "chat", "assets", "website", "brand", "security", "settings", "golive", "logo", "card", "mail", "social", "video", "image", "doc", "page", "grid",
            "sparkle", "menu", "plus", "send", "next", "check", "back", "close", "mic", "stop", "attach", "download", "external", "copy", "undo", "trash", "stamp", "rollback",
            "globe", "key", "lock", "phone", "warning", "bolt", "eye", "inbox", "server", "wrench",
        ] {
            assert!(!glyph(n).is_empty(), "{n} has no ink");
        }
    }

    #[test]
    fn words_pick_pictograms() {
        assert_eq!(icon_for_words("Make my email signature"), "mail");
        assert_eq!(icon_for_words("Design a business card"), "card");
        assert_eq!(icon_for_words("Write a launch post for Instagram"), "social");
        assert_eq!(icon_for_words("Put my site online"), "website");
        assert_eq!(icon_for_words("Something else"), "sparkle");
        assert_eq!(icon_for_words("a poster for the gym"), "doc");
        assert_eq!(icon_for_words("a short video"), "video");
        assert_eq!(icon_for_words("Make an icon set for my services"), "iconset");
        assert_eq!(section_icon("7"), "golive");
    }
}
