use wasm_bindgen::prelude::*;

use crate::app::DashboardApp;

#[derive(Clone)]
#[wasm_bindgen]
pub struct WebHandle {
    runner: eframe::WebRunner,
}

impl Default for WebHandle {
    fn default() -> Self {
        Self {
            runner: eframe::WebRunner::new(),
        }
    }
}

#[wasm_bindgen]
impl WebHandle {
    #[wasm_bindgen(constructor)]
    pub fn new() -> Self {
        Self::default()
    }

    pub async fn start(&self, canvas: web_sys::HtmlCanvasElement) -> Result<(), JsValue> {
        let endpoint = web_sys::window()
            .ok_or_else(|| JsValue::from_str("No browser window"))?
            .location()
            .origin()?;
        self.runner
            .start(
                canvas,
                eframe::WebOptions::default(),
                Box::new(move |cc| Ok(Box::new(DashboardApp::new(cc, endpoint)))),
            )
            .await
    }

    pub fn inspect(&self) -> Result<String, JsValue> {
        let app = self
            .runner
            .app_mut::<DashboardApp>()
            .ok_or_else(|| JsValue::from_str("Dashboard is not running"))?;
        serde_json::to_string(&app.inspection())
            .map_err(|error| JsValue::from_str(&error.to_string()))
    }

    pub fn location_changed(&self) {
        if let Some(mut app) = self.runner.app_mut::<DashboardApp>() {
            app.location_changed();
        }
    }

    pub fn save_preferences(&self) {
        if let Some(app) = self.runner.app_mut::<DashboardApp>() {
            app.save_browser_preferences();
        }
    }

    pub fn destroy(&self) {
        self.runner.destroy();
    }

    pub fn has_panicked(&self) -> bool {
        self.runner.has_panicked()
    }
}
