use std::sync::mpsc::{self, Receiver};

pub fn now_ms() -> f64 {
    web_time::SystemTime::now()
        .duration_since(web_time::UNIX_EPOCH)
        .map_or(0.0, |time| time.as_secs_f64() * 1000.0)
}

pub fn location() -> Option<url::Url> {
    #[cfg(target_arch = "wasm32")]
    {
        url::Url::parse(&web_sys::window()?.location().href().ok()?).ok()
    }
    #[cfg(not(target_arch = "wasm32"))]
    None
}

pub fn navigate(url: &url::Url, push: bool) {
    #[cfg(target_arch = "wasm32")]
    if let Some(window) = web_sys::window()
        && let Ok(history) = window.history()
    {
        if push {
            let _ =
                history.push_state_with_url(&wasm_bindgen::JsValue::NULL, "", Some(url.as_str()));
        } else {
            let _ = history.replace_state_with_url(
                &wasm_bindgen::JsValue::NULL,
                "",
                Some(url.as_str()),
            );
        }
    }
    #[cfg(not(target_arch = "wasm32"))]
    let _ = (url, push);
}

pub fn saved_dark_theme() -> Option<bool> {
    #[cfg(target_arch = "wasm32")]
    {
        let window = web_sys::window()?;
        if let Some(storage) = window.local_storage().ok().flatten()
            && let Some(theme) = storage.get_item("st-graph-theme").ok().flatten()
        {
            match theme.as_str() {
                "dark" => return Some(true),
                "light" => return Some(false),
                _ => {}
            }
        }
        window
            .match_media("(prefers-color-scheme: dark)")
            .ok()
            .flatten()
            .map(|media| media.matches())
    }
    #[cfg(not(target_arch = "wasm32"))]
    None
}

pub fn load_preferences() -> Option<String> {
    #[cfg(target_arch = "wasm32")]
    {
        web_sys::window()?
            .local_storage()
            .ok()??
            .get_item("stgraph-ui-preferences")
            .ok()?
    }
    #[cfg(not(target_arch = "wasm32"))]
    None
}

pub fn save_preferences(value: &str) {
    #[cfg(target_arch = "wasm32")]
    if let Some(window) = web_sys::window()
        && let Some(storage) = window.local_storage().ok().flatten()
    {
        let _ = storage.set_item("stgraph-ui-preferences", value);
    }
    #[cfg(not(target_arch = "wasm32"))]
    let _ = value;
}

pub fn apply_browser_theme(dark: bool) {
    #[cfg(target_arch = "wasm32")]
    if let Some(window) = web_sys::window() {
        let theme = if dark { "dark" } else { "light" };
        if let Some(storage) = window.local_storage().ok().flatten() {
            let _ = storage.set_item("st-graph-theme", theme);
        }
        if let Some(document) = window.document() {
            if let Some(root) = document.document_element() {
                let _ = root.set_attribute("data-theme", theme);
            }
            if let Ok(Some(meta)) = document.query_selector("meta[name='theme-color']") {
                let _ = meta.set_attribute("content", if dark { "#111b29" } else { "#f3f6fa" });
            }
        }
    }
    #[cfg(not(target_arch = "wasm32"))]
    let _ = dark;
}

pub fn export_json(contents: String, ctx: egui::Context) -> Receiver<Result<String, String>> {
    let (sender, receiver) = mpsc::sync_channel(1);
    #[cfg(not(target_arch = "wasm32"))]
    std::thread::spawn(move || {
        let result = match rfd::FileDialog::new()
            .set_title("Export retained telemetry events")
            .add_filter("JSON", &["json"])
            .set_file_name("st-activity.json")
            .save_file()
        {
            Some(path) => std::fs::write(&path, contents)
                .map(|()| format!("Saved {}", path.display()))
                .map_err(|error| error.to_string()),
            None => Ok("Export cancelled".to_owned()),
        };
        let _ = sender.send(result);
        ctx.request_repaint();
    });
    #[cfg(target_arch = "wasm32")]
    {
        let _ = sender.send(download_json(&contents));
        ctx.request_repaint();
    }
    receiver
}

#[cfg(target_arch = "wasm32")]
fn download_json(contents: &str) -> Result<String, String> {
    use wasm_bindgen::{JsCast, JsValue, closure::Closure};
    let download = || -> Result<(), JsValue> {
        let window = web_sys::window().ok_or_else(|| JsValue::from_str("No browser window"))?;
        let document = window
            .document()
            .ok_or_else(|| JsValue::from_str("No document"))?;
        let data = js_sys::Array::new();
        data.push(&JsValue::from_str(contents));
        let options = web_sys::BlobPropertyBag::new();
        options.set_type("application/json;charset=utf-8");
        let blob = web_sys::Blob::new_with_str_sequence_and_options(&data, &options)?;
        let url = web_sys::Url::create_object_url_with_blob(&blob)?;
        let anchor = document
            .create_element("a")?
            .dyn_into::<web_sys::HtmlAnchorElement>()?;
        anchor.set_href(&url);
        anchor.set_download("st-activity.json");
        document
            .body()
            .ok_or_else(|| JsValue::from_str("No document body"))?
            .append_child(&anchor)?;
        anchor.click();
        anchor.remove();
        let cleanup = Closure::once(move || {
            let _ = web_sys::Url::revoke_object_url(&url);
        });
        window.set_timeout_with_callback_and_timeout_and_arguments_0(
            cleanup.as_ref().unchecked_ref(),
            1000,
        )?;
        cleanup.forget();
        Ok(())
    };
    download()
        .map(|()| "Activity JSON download started".to_owned())
        .map_err(|error| format!("Export failed: {error:?}"))
}
