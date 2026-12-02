//! Juggernaught admin app: chat-first, Leptos SSR + hydration.
#![recursion_limit = "512"]

pub mod api;
pub mod app;
pub mod icons;
pub mod client;
pub mod markdown;
pub mod pages;
pub mod sfx;
#[cfg(feature = "ssr")]
pub mod assets;
#[cfg(feature = "ssr")]
pub mod chat_images;
#[cfg(feature = "ssr")]
pub mod copy_review;
#[cfg(feature = "ssr")]
pub mod discover;
#[cfg(feature = "ssr")]
pub mod elements;
#[cfg(feature = "ssr")]
pub mod export;
#[cfg(feature = "ssr")]
pub mod folder;
#[cfg(feature = "ssr")]
pub mod golive;
#[cfg(feature = "ssr")]
pub mod hosting;
#[cfg(feature = "ssr")]
pub mod media;
#[cfg(feature = "ssr")]
pub mod haru;
#[cfg(feature = "ssr")]
pub mod icon_sets;
#[cfg(feature = "ssr")]
pub mod local_voice;
#[cfg(feature = "ssr")]
pub mod image_sets;
#[cfg(feature = "ssr")]
pub mod images;
#[cfg(feature = "ssr")]
pub mod keys;
#[cfg(feature = "ssr")]
pub mod native;
#[cfg(feature = "ssr")]
pub mod people;
#[cfg(feature = "ssr")]
pub mod portable;
#[cfg(feature = "ssr")]
pub mod provenance;
#[cfg(feature = "ssr")]
pub mod ratings;
#[cfg(feature = "ssr")]
pub mod routes;
#[cfg(feature = "ssr")]
pub mod speech;
#[cfg(feature = "ssr")]
pub mod server;
#[cfg(feature = "ssr")]
pub mod site;
#[cfg(feature = "ssr")]
pub mod studio;
#[cfg(feature = "ssr")]
pub mod style_refs;
#[cfg(feature = "ssr")]
pub mod style_check;
#[cfg(feature = "ssr")]
pub mod video;
#[cfg(feature = "ssr")]
pub mod voice;
#[cfg(feature = "ssr")]
pub mod web;
#[cfg(feature = "ssr")]
pub mod writing_samples;

#[cfg(feature = "hydrate")]
#[wasm_bindgen::prelude::wasm_bindgen]
pub fn hydrate() {
    console_error_panic_hook::set_once();
    leptos::mount::hydrate_body(app::App);
}
