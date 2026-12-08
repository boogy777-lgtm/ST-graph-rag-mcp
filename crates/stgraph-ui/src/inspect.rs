use egui::{Context, Id, Response, Ui};
use serde::Serialize;

#[derive(Clone, Debug, Serialize)]
pub struct Control {
    pub label: String,
    pub rect: [f32; 4],
    pub hit_rect: [f32; 4],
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
        hit_rect: [
            response.interact_rect.min.x,
            response.interact_rect.min.y,
            response.interact_rect.width().max(0.0),
            response.interact_rect.height().max(0.0),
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
    if response.clicked_by(egui::PointerButton::Primary) {
        response.request_focus();
    }
    record(ui.ctx(), label, &response);
    response
}

pub fn selectable(ui: &mut Ui, selected: bool, label: &str) -> Response {
    let response = ui.selectable_label(selected, label);
    if response.clicked_by(egui::PointerButton::Primary) {
        response.request_focus();
    }
    record(ui.ctx(), label, &response);
    response
}

pub fn text_edit(ui: &mut Ui, text: &mut String, label: &str) -> Response {
    let response = ui.add(egui::TextEdit::singleline(text).hint_text(label));
    record(ui.ctx(), label, &response);
    response
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::model::DashboardModel;
    use crate::views::{ActivityMode, ActivityViewState, show_activity};

    fn frame(ctx: &Context, events: Vec<egui::Event>, mut render: impl FnMut(&mut Ui)) {
        ctx.run_ui(
            egui::RawInput {
                screen_rect: Some(egui::Rect::from_min_size(
                    egui::Pos2::ZERO,
                    egui::vec2(960.0, 960.0),
                )),
                events,
                ..Default::default()
            },
            |ui| {
                begin(ctx);
                render(ui);
            },
        )
        .drop_without_applying_deltas();
    }

    fn pointer(pos: egui::Pos2, pressed: bool) -> Vec<egui::Event> {
        vec![
            egui::Event::PointerMoved(pos),
            egui::Event::PointerButton {
                pos,
                button: egui::PointerButton::Primary,
                pressed,
                modifiers: egui::Modifiers::NONE,
            },
        ]
    }

    fn key_event(key: egui::Key, pressed: bool) -> Vec<egui::Event> {
        vec![egui::Event::Key {
            key,
            physical_key: None,
            pressed,
            repeat: false,
            modifiers: egui::Modifiers::NONE,
        }]
    }

    #[test]
    fn pointer_focus_continues_to_keyboard_pause_and_resume_without_inspection() {
        for inspection_enabled in [false, true] {
            let ctx = Context::default();
            enable(&ctx);
            let model = DashboardModel::default();
            let mut state = ActivityViewState::default();
            for _ in 0..2 {
                frame(&ctx, Vec::new(), |ui| {
                    show_activity(ui, &mut state, &model);
                });
            }
            let raw = controls(&ctx)
                .into_iter()
                .find(|control| control.label == "Raw events")
                .unwrap();
            let position = egui::pos2(
                raw.hit_rect[0] + raw.hit_rect[2] * 0.5,
                raw.hit_rect[1] + raw.hit_rect[3] * 0.5,
            );
            ctx.data_mut(|data| {
                data.get_temp_mut_or_default::<Trace>(key()).enabled = inspection_enabled;
            });
            for pressed in [true, false] {
                frame(&ctx, pointer(position, pressed), |ui| {
                    show_activity(ui, &mut state, &model);
                });
            }
            assert_eq!(state.mode, ActivityMode::Raw);
            assert!(ctx.memory(|memory| memory.focused()).is_some());
            if inspection_enabled {
                assert!(
                    controls(&ctx)
                        .iter()
                        .any(|control| control.label == "Raw events" && control.focused)
                );
            }
            for pressed in [true, false] {
                frame(&ctx, key_event(egui::Key::Tab, pressed), |ui| {
                    show_activity(ui, &mut state, &model);
                });
            }
            if inspection_enabled {
                assert!(
                    controls(&ctx)
                        .iter()
                        .any(|control| control.label == "Pause updates" && control.focused)
                );
            }
            for paused in [true, false] {
                for pressed in [true, false] {
                    frame(&ctx, key_event(egui::Key::Enter, pressed), |ui| {
                        show_activity(ui, &mut state, &model);
                    });
                }
                assert_eq!(state.is_paused(), paused);
            }
        }
    }

    #[test]
    fn recorded_hit_rect_preserves_clipping_and_empty_intersections() {
        let ctx = Context::default();
        enable(&ctx);
        let clip = egui::Rect::from_min_max(egui::pos2(0.0, 0.0), egui::pos2(100.0, 60.0));
        frame(&ctx, Vec::new(), |ui| {
            ui.set_clip_rect(clip);
            for (label, y) in [("partial", 45.0), ("outside", 70.0)] {
                let rect = egui::Rect::from_min_size(egui::pos2(10.0, y), egui::vec2(80.0, 30.0));
                let response = ui.interact(rect, Id::unique(label), egui::Sense::click());
                record(&ctx, label, &response);
            }
        });
        let recorded = controls(&ctx);
        assert_eq!(recorded[0].rect, [10.0, 45.0, 80.0, 30.0]);
        assert_eq!(recorded[0].hit_rect, [10.0, 45.0, 80.0, 15.0]);
        assert_eq!(recorded[1].rect, [10.0, 70.0, 80.0, 30.0]);
        assert_eq!(recorded[1].hit_rect, [10.0, 70.0, 80.0, 0.0]);
    }
}
