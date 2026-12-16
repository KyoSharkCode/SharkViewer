//! The pieces the interface is made of, as SharkCut's own (`Boton.qml`,
//! `BotonIcono.qml`, `Selector.qml`, `Deslizador.qml`, `Chip.qml`), so both
//! applications look and behave alike.

use eframe::egui::{
    self, pos2, vec2, Align2, Color32, CornerRadius, CursorIcon, Frame, Id, Margin, Popup, PopupCloseBehavior, Rect, Response, RichText, Sense,
    Stroke, StrokeKind, Ui,
};

use crate::icons;
use crate::theme;

fn hover_help(response: Response, help: &str) -> Response {
    if help.is_empty() {
        return response;
    }
    response.on_hover_ui(|ui| {
        ui.label(RichText::new(help).font(theme::body(theme::TAM_TEXTO_PEQUENO)).color(theme::TEXTO));
    })
}

/// `Boton.qml`: a plain button; `accented` for the main action.
pub fn button(ui: &mut Ui, text: &str, accented: bool, enabled: bool) -> Response {
    let color = if accented { theme::ACENTO } else { theme::TEXTO };
    let galley = ui.painter().layout_no_wrap(text.to_string(), theme::body(theme::TAM_TEXTO), color);
    let size = vec2((galley.size().x + 20.0).max(36.0), 30.0);
    let sense = if enabled { Sense::click() } else { Sense::hover() };
    let (rect, response) = ui.allocate_exact_size(size, sense);
    if ui.is_rect_visible(rect) {
        let fade = if enabled { 1.0 } else { 0.4 };
        let fill = if enabled && response.is_pointer_button_down_on() {
            theme::BORDE
        } else if (enabled && response.hovered()) || accented {
            theme::PANEL_ELEVADO
        } else {
            Color32::TRANSPARENT
        };
        let border = if accented { theme::ACENTO } else { theme::BORDE };
        ui.painter().rect(rect, theme::RADIO, fill.gamma_multiply(fade), Stroke::new(1.0, border.gamma_multiply(fade)), StrokeKind::Inside);
        ui.painter().galley_with_override_text_color(rect.center() - galley.size() / 2.0, galley, color.gamma_multiply(fade));
    }
    if enabled {
        response.on_hover_cursor(CursorIcon::PointingHand)
    } else {
        response
    }
}

/// `BotonIcono.qml`: an icon with an optional text. `active` for a mode that
/// is on; `help` (name and shortcut) shows under the pointer.
pub fn icon_button(ui: &mut Ui, icon: &str, text: &str, help: &str, active: bool) -> Response {
    let color = if active { theme::ACENTO } else { theme::TEXTO };
    let galley = (!text.is_empty()).then(|| ui.painter().layout_no_wrap(text.to_string(), theme::body(theme::TAM_TEXTO), color));
    let content = 16.0 + galley.as_ref().map_or(0.0, |g| 7.0 + g.size().x);
    let width = if galley.is_some() { content + 22.0 } else { 34.0 };
    let (rect, response) = ui.allocate_exact_size(vec2(width, 30.0), Sense::click());
    if ui.is_rect_visible(rect) {
        let fill = if response.is_pointer_button_down_on() {
            theme::BORDE
        } else if active || response.hovered() {
            theme::PANEL_ELEVADO
        } else {
            Color32::TRANSPARENT
        };
        let border = if active { theme::ACENTO } else { theme::BORDE };
        ui.painter().rect(rect, theme::RADIO, fill, Stroke::new(1.0, border), StrokeKind::Inside);
        let left = rect.center().x - content / 2.0;
        let icon_rect = Rect::from_min_size(pos2(left, rect.center().y - 8.0), vec2(16.0, 16.0));
        icons::paint(ui.painter(), icon_rect, icon, color);
        if let Some(galley) = galley {
            let origin = pos2(left + 23.0, rect.center().y - galley.size().y / 2.0);
            ui.painter().galley(origin, galley, color);
        }
    }
    hover_help(response.on_hover_cursor(CursorIcon::PointingHand), help)
}

/// The button to record: a red dot in a ring, or a red square to stop.
pub fn record_button(ui: &mut Ui, recording: bool, help: &str) -> Response {
    let (rect, response) = ui.allocate_exact_size(vec2(34.0, 30.0), Sense::click());
    if ui.is_rect_visible(rect) {
        let fill = if response.is_pointer_button_down_on() {
            theme::BORDE
        } else if recording || response.hovered() {
            theme::PANEL_ELEVADO
        } else {
            Color32::TRANSPARENT
        };
        let border = if recording { theme::ERROR } else { theme::BORDE };
        ui.painter().rect(rect, theme::RADIO, fill, Stroke::new(1.0, border), StrokeKind::Inside);
        let center = rect.center();
        if recording {
            ui.painter().rect_filled(Rect::from_center_size(center, vec2(10.0, 10.0)), 2.0, theme::ERROR);
        } else {
            ui.painter().circle_stroke(center, 7.0, Stroke::new(1.7, theme::TEXTO));
            ui.painter().circle_filled(center, 4.0, theme::ERROR);
        }
    }
    hover_help(response.on_hover_cursor(CursorIcon::PointingHand), help)
}

/// The heading of a section of a panel ("TRANSICIÓN" in SharkCut): capitals,
/// small, in the disabled-text colour, letter spacing 0.6.
pub fn section(ui: &mut Ui, text: &str) {
    let mut job = egui::text::LayoutJob::default();
    job.append(
        &text.to_uppercase(),
        0.0,
        egui::TextFormat { font_id: theme::body(theme::TAM_TEXTO_PEQUENO), color: theme::TEXTO_DESACTIVADO, extra_letter_spacing: 0.6, ..Default::default() },
    );
    ui.label(job);
}

/// A quiet action written as text, underlined under the pointer (as in SharkTools).
pub fn text_button(ui: &mut Ui, text: &str, color: Color32) -> Response {
    let galley = ui.painter().layout_no_wrap(text.to_string(), theme::body(theme::TAM_TEXTO), color);
    let (rect, response) = ui.allocate_exact_size(galley.size() + vec2(4.0, 8.0), Sense::click());
    if ui.is_rect_visible(rect) {
        let origin = rect.center() - galley.size() / 2.0;
        let (width, height) = (galley.size().x, galley.size().y);
        ui.painter().galley(origin, galley, color);
        if response.hovered() {
            let y = origin.y + height + 0.5;
            ui.painter().line_segment([pos2(origin.x, y), pos2(origin.x + width, y)], Stroke::new(1.0, color));
        }
    }
    response.on_hover_cursor(CursorIcon::PointingHand)
}

/// The small label in capitals over a control, with SharkCut's spacing.
pub fn caption(ui: &mut Ui, text: &str) {
    let mut job = egui::text::LayoutJob::default();
    job.append(
        &text.to_uppercase(),
        0.0,
        egui::TextFormat { font_id: theme::body(theme::TAM_TEXTO_PEQUENO), color: theme::TEXTO_SECUNDARIO, extra_letter_spacing: 1.0, ..Default::default() },
    );
    ui.label(job);
}

/// `Selector.qml`: a drop-down list with its label. Returns the option picked.
pub fn selector(ui: &mut Ui, id: &str, label: &str, options: &[String], selected: Option<usize>) -> Option<usize> {
    let mut picked = None;
    ui.vertical(|ui| {
        ui.spacing_mut().item_spacing.y = 4.0;
        caption(ui, label);
        let width = ui.available_width();
        let (rect, response) = ui.allocate_exact_size(vec2(width, 32.0), Sense::click());
        let response = response.on_hover_cursor(CursorIcon::PointingHand);
        let popup_id = Id::unique(("selector", id));
        let open = Popup::is_id_open(ui.ctx(), popup_id);
        if ui.is_rect_visible(rect) {
            let fill = if response.hovered() { theme::PANEL_ELEVADO } else { theme::FONDO };
            let border = if open { theme::ACENTO } else { theme::BORDE };
            ui.painter().rect(rect, theme::RADIO, fill, Stroke::new(1.0, border), StrokeKind::Inside);
            let text = selected.and_then(|i| options.get(i)).map_or("—", String::as_str);
            let text_rect = Rect::from_min_max(rect.min + vec2(10.0, 0.0), rect.max - vec2(26.0, 0.0));
            let galley = ui.painter().layout(text.to_string(), theme::body(theme::TAM_TEXTO), theme::TEXTO, f32::INFINITY);
            let painter = ui.painter().with_clip_rect(text_rect);
            painter.galley(pos2(text_rect.left(), rect.center().y - galley.size().y / 2.0), galley, theme::TEXTO);
            // SharkCut's "desplegar" icon, 12 px.
            let arrow = Rect::from_center_size(pos2(rect.right() - 16.0, rect.center().y), vec2(12.0, 12.0));
            icons::paint(ui.painter(), arrow, "desplegar", theme::TEXTO_SECUNDARIO);
        }
        let frame = Frame::NONE
            .fill(theme::PANEL)
            .stroke(Stroke::new(1.0, theme::BORDE))
            .corner_radius(theme::RADIO)
            .inner_margin(Margin::same(2));
        Popup::menu(&response)
            .id(popup_id)
            .width(width)
            .gap(2.0)
            .frame(frame)
            .close_behavior(PopupCloseBehavior::CloseOnClickOutside)
            .show(|ui| {
                ui.set_min_width(width - 4.0);
                // Long lists stop at 360 px and scroll, as in SharkCut.
                egui::ScrollArea::vertical().max_height(360.0).show(ui, |ui| {
                    for (index, option) in options.iter().enumerate() {
                        let (row, row_response) = ui.allocate_exact_size(vec2(width - 4.0, 30.0), Sense::click());
                        let highlighted = row_response.hovered() || selected == Some(index);
                        // List rows: corner radius 3, as in the family's lists.
                        ui.painter().rect_filled(row, 3.0, if highlighted { theme::PANEL_ELEVADO } else { theme::PANEL });
                        let color = if selected == Some(index) { theme::ACENTO } else { theme::TEXTO };
                        let clipped = ui.painter().with_clip_rect(row.shrink2(vec2(10.0, 0.0)));
                        clipped.text(pos2(row.left() + 10.0, row.center().y), Align2::LEFT_CENTER, option, theme::body(theme::TAM_TEXTO), color);
                        if row_response.on_hover_cursor(CursorIcon::PointingHand).clicked() {
                            picked = Some(index);
                            Popup::close_id(ui.ctx(), popup_id);
                        }
                    }
                });
            });
    });
    picked
}

/// `Deslizador.qml`: a slider with its label and value. Returns whether it moved.
pub fn slider(ui: &mut Ui, label: &str, value_text: &str, value: &mut f32, range: std::ops::RangeInclusive<f32>) -> Response {
    let mut response = None;
    ui.vertical(|ui| {
        ui.spacing_mut().item_spacing.y = 2.0;
        ui.horizontal(|ui| {
            caption(ui, label);
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                ui.label(RichText::new(value_text).font(theme::body(theme::TAM_TEXTO_PEQUENO)).color(theme::TEXTO));
            });
        });
        let width = ui.available_width();
        let (rect, mut sliding) = ui.allocate_exact_size(vec2(width, 22.0), Sense::click_and_drag());
        let (min, max) = (*range.start(), *range.end());
        let track = Rect::from_center_size(rect.center(), vec2(rect.width() - 14.0, 4.0));
        if let Some(pointer) = sliding.interact_pointer_pos() {
            if sliding.dragged() || sliding.clicked() || sliding.is_pointer_button_down_on() {
                let t = ((pointer.x - track.left()) / track.width()).clamp(0.0, 1.0);
                let new = min + (max - min) * t;
                if new != *value {
                    *value = new;
                    sliding.mark_changed();
                }
            }
        }
        if ui.is_rect_visible(rect) {
            let t = if max > min { ((*value - min) / (max - min)).clamp(0.0, 1.0) } else { 0.0 };
            ui.painter().rect_filled(track, 2.0, theme::PANEL_ELEVADO);
            let filled = Rect::from_min_max(track.min, pos2(track.left() + track.width() * t, track.bottom()));
            ui.painter().rect_filled(filled, 2.0, theme::ACENTO);
            let knob = pos2(track.left() + track.width() * t, rect.center().y);
            let pressed = sliding.is_pointer_button_down_on() || sliding.dragged();
            ui.painter().circle(knob, 7.0, if pressed { theme::CABEZAL } else { theme::TEXTO }, Stroke::new(1.0, theme::FONDO));
        }
        response = Some(sliding.on_hover_cursor(CursorIcon::PointingHand));
    });
    response.expect("el deslizador se dibujó")
}

/// `Chip.qml`: a discreet label in capitals, in a pill with a border.
pub fn chip(ui: &mut Ui, text: &str, color: Color32) -> Response {
    let mut job = egui::text::LayoutJob::default();
    job.append(
        &text.to_uppercase(),
        0.0,
        egui::TextFormat { font_id: theme::bold(theme::TAM_TEXTO_PEQUENO), color, extra_letter_spacing: 1.0, ..Default::default() },
    );
    let galley = ui.painter().layout_job(job);
    let (rect, response) = ui.allocate_exact_size(galley.size() + vec2(14.0, 6.0), Sense::hover());
    if ui.is_rect_visible(rect) {
        let radius = CornerRadius::from(rect.height() / 2.0);
        ui.painter().rect(rect, radius, theme::PANEL_ELEVADO, Stroke::new(1.0, theme::BORDE), StrokeKind::Inside);
        ui.painter().galley(rect.center() - galley.size() / 2.0, galley, color);
    }
    response
}

/// An on/off switch with its text to the left.
pub fn switch(ui: &mut Ui, text: &str, on: &mut bool) -> Response {
    let mut changed = None;
    ui.horizontal(|ui| {
        ui.label(RichText::new(text).font(theme::body(theme::TAM_TEXTO)).color(theme::TEXTO));
        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
            let (rect, mut response) = ui.allocate_exact_size(vec2(38.0, 20.0), Sense::click());
            if response.clicked() {
                *on = !*on;
                response.mark_changed();
            }
            response.widget_info(|| egui::WidgetInfo::selected(egui::Role::CheckBox, true, *on, text));
            if ui.is_rect_visible(rect) {
                let how_on = ui.ctx().animate_bool_responsive(response.id, *on);
                let (track, border) = if *on { (theme::ACENTO.gamma_multiply(0.3), theme::ACENTO) } else { (theme::FONDO, theme::BORDE) };
                let radius = CornerRadius::from(rect.height() / 2.0);
                ui.painter().rect(rect, radius, track, Stroke::new(1.0, border), StrokeKind::Inside);
                let x = egui::lerp((rect.left() + 10.0)..=(rect.right() - 10.0), how_on);
                let knob = if *on { theme::ACENTO } else { theme::TEXTO_SECUNDARIO };
                ui.painter().circle_filled(pos2(x, rect.center().y), 6.0, knob);
            }
            changed = Some(response.on_hover_cursor(CursorIcon::PointingHand));
        });
    });
    changed.expect("el interruptor se dibujó")
}
