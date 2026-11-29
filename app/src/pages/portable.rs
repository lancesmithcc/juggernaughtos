//! Brand JSON export and import controls.

use leptos::prelude::*;

#[component]
pub fn BrandBackup() -> impl IntoView {
    let busy = RwSignal::new(false);
    let message = RwSignal::new(None::<Result<String, String>>);

    let import = move |event: leptos::ev::Event| {
        #[cfg(feature = "hydrate")]
        {
            use wasm_bindgen_futures::JsFuture;

            if busy.get_untracked() {
                return;
            }
            let input = event_target::<web_sys::HtmlInputElement>(&event);
            let upload = import_brand_file(&input);
            busy.set(true);
            message.set(Some(Ok("Importing brand…".into())));
            leptos::task::spawn_local(async move {
                let result = JsFuture::from(upload).await;
                match result {
                    Ok(uploaded) if uploaded.as_bool() == Some(false) => {
                        message.try_set(None);
                    }
                    Ok(_) => {
                        if message
                            .try_set(Some(Ok("Brand imported.".into())))
                            .is_none()
                        {
                            crate::client::sleep_ms(750).await;
                            if message.try_get_untracked().is_some() {
                                if let Some(window) = web_sys::window() {
                                    let _ = window.location().reload();
                                }
                            }
                        }
                    }
                    Err(error) => {
                        message.try_set(Some(Err(error
                            .as_string()
                            .unwrap_or_else(|| "Could not import the brand.".into()))));
                    }
                }
                busy.try_set(false);
            });
        }
        #[cfg(not(feature = "hydrate"))]
        let _ = event;
    };

    view! {
        <div class="brand-backup">
            <div class="row-actions">
                <a class="btn ghost small" href="/files/brand.json" download="" rel="external">"Export brand (.json)"</a>
                <label>
                    "Import a brand "
                    <input type="file" accept=".json,application/json" disabled=move || busy.get() on:change=import />
                </label>
            </div>
            <p>"Importing replaces your colours, fonts, voice and logo settings. You can undo it in chat."</p>
            <div role="status">
                {move || message.get().map(|result| match result {
                    Ok(text) => view! { <p>{text}</p> }.into_any(),
                    Err(text) => view! { <p class="error">{text}</p> }.into_any(),
                })}
            </div>
        </div>
    }
}

#[cfg(feature = "hydrate")]
use wasm_bindgen::prelude::*;

#[cfg(feature = "hydrate")]
#[wasm_bindgen(inline_js = r#"
export async function importBrandFile(input) {
    const file = input.files[0];
    input.value = "";
    if (!file) return false;
    let response;
    let result;
    try {
        response = await fetch("/files/brand-import", {
            method: "POST",
            mode: "same-origin",
            headers: { "Content-Type": "application/json" },
            body: file,
        });
        result = await response.json();
    } catch {
        throw "Could not import the brand.";
    }
    if (!response.ok || result?.ok !== true) {
        throw result?.error || "Could not import the brand.";
    }
    return true;
}
"#)]
extern "C" {
    #[wasm_bindgen(js_name = importBrandFile)]
    fn import_brand_file(input: &web_sys::HtmlInputElement) -> js_sys::Promise;
}
