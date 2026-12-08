use egui::{Context, Id, Response, Ui};
use serde::Serialize;

#[derive(Clone, Debug, Serialize)]
pub struct Control {
    pub label: String,
    pub rect: [f32; 4],
    pub enabled: bool,
    pub focused: bool,
}

#[derive(Clone, Default)]
struct Trace {
    enabled: bool,
    controls: Vec<Control>,
    texts: Vec<String>,
}

fn key() -> Id {
    Id::unique("stgraph-inspection")
}

pub fn enable(ctx: &Context) {
    let newly_enabled = ctx.data_mut(|data| {
        let trace = data.get_temp_mut_or_default::<Trace>(key());
        let changed = !trace.enabled;
        trace.enabled = true;
        changed
    });
    if newly_enabled {
        ctx.request_repaint();
    }
}

pub fn begin(ctx: &Context) {
    ctx.data_mut(|data| {
        data.get_temp_mut_or_default::<Trace>(key())
            .controls
            .clear();
    });
}

pub fn controls(ctx: &Context) -> Vec<Control> {
    ctx.data(|data| {
        data.get_temp::<Trace>(key())
            .map_or_else(Vec::new, |trace| trace.controls)
    })
}

pub fn texts(ctx: &Context) -> Vec<String> {
    ctx.data(|data| {
        data.get_temp::<Trace>(key())
            .map_or_else(Vec::new, |trace| trace.texts)
    })
}

pub fn finish(ctx: &Context) {
    if !ctx.data_mut(|data| data.get_temp_mut_or_default::<Trace>(key()).enabled) {
        return;
    }
    fn collect(shape: &egui::Shape, clip: egui::Rect, texts: &mut Vec<String>) {
        if !clip.intersects(shape.visual_bounding_rect()) {
            return;
        }
        match shape {
            egui::Shape::Text(text) => texts.push(text.galley.text().to_owned()),
            egui::Shape::Vec(shapes) => {
                for shape in shapes {
                    collect(shape, clip, texts);
                }
            }
            _ => {}
        }
    }
    let mut texts = Vec::new();
    ctx.graphics(|graphics| {
        for clipped in graphics.clone().drain(&[], &Default::default()) {
            collect(&clipped.shape, clipped.clip_rect, &mut texts);
        }
    });
    ctx.data_mut(|data| data.get_temp_mut_or_default::<Trace>(key()).texts = texts);
}

pub fn record(ctx: &Context, label: &str, response: &Response) {
    if !ctx.data_mut(|data| data.get_temp_mut_or_default::<Trace>(key()).enabled) {
        return;
    }
    let control = Control {
        label: label.to_owned(),
        rect: [
            response.rect.min.x,
            response.rect.min.y,
            response.rect.width(),
            response.rect.height(),
        ],
        enabled: response.enabled(),
        focused: response.has_focus(),
    };
    ctx.data_mut(|data| {
        let trace = data.get_temp_mut_or_default::<Trace>(key());
        trace.controls.push(control);
    });
}

pub fn button(ui: &mut Ui, label: &str) -> Response {
    let response = ui.button(label);
    record(ui.ctx(), label, &response);
    response
}

pub fn selectable(ui: &mut Ui, selected: bool, label: &str) -> Response {
    let response = ui.selectable_label(selected, label);
    record(ui.ctx(), label, &response);
    response
}

pub fn text_edit(ui: &mut Ui, text: &mut String, label: &str) -> Response {
    let response = ui.add(egui::TextEdit::singleline(text).hint_text(label));
    record(ui.ctx(), label, &response);
    response
}
