//! Petits composants dessinés à la main, communs à toute l'interface.
use super::theme::{bold, icons, Theme};
use eframe::egui::{self, vec2, Align2, Color32, FontId, Rect, Response, Sense, Stroke, StrokeKind, Ui, WidgetInfo, WidgetType};

/// Glyphes de la police d'icônes de Windows.
pub mod icon {
    pub const TAG: &str = "\u{E8EC}";
    pub const SHIELD: &str = "\u{EA18}";
    pub const LINK: &str = "\u{E71B}";
    pub const HISTORY: &str = "\u{E81C}";
    pub const WRAP: &str = "\u{E751}";
    pub const NUMBERS: &str = "#";
    pub const GEAR: &str = "\u{E713}";
    pub const OPEN: &str = "\u{E8E5}";
    pub const SAVE: &str = "\u{E74E}";
    pub const PASTE: &str = "\u{E77F}";
    pub const COPY: &str = "\u{E8C8}";
    pub const CLOSE: &str = "\u{E711}";
    pub const TRASH: &str = "\u{E74D}";
    pub const UP: &str = "\u{E70E}";
    pub const DOWN: &str = "\u{E70D}";
    pub const RIGHT: &str = "\u{E72A}";
    pub const LEFT: &str = "\u{E72B}";
    pub const SWAP: &str = "\u{E8AB}";
    pub const COMPARE: &str = "\u{E89A}";
    pub const WARN: &str = "\u{E7BA}";
pub const IDEA: &str = "\u{E82F}";
}

pub fn icon_button(ui: &mut Ui, t: &Theme, glyph: &str, tip: &str, on: bool) -> Response {
    sized_icon(ui, t, glyph, tip, on, 28.0)
}

/// À la hauteur de la barre d'état.
pub fn bar_icon(ui: &mut Ui, t: &Theme, glyph: &str, tip: &str, on: bool) -> Response {
    sized_icon(ui, t, glyph, tip, on, 22.0)
}

pub fn small_icon(ui: &mut Ui, t: &Theme, glyph: &str, tip: &str) -> Response {
    sized_icon(ui, t, glyph, tip, false, 20.0)
}

fn sized_icon(ui: &mut Ui, t: &Theme, glyph: &str, tip: &str, on: bool, size: f32) -> Response {
    let (r, resp) = ui.allocate_exact_size(vec2(size, size), Sense::click());
    paint_icon(ui, t, r, &resp, glyph, on);
    name(resp, ui, tip)
}

/// Bouton-icône posé à un endroit précis.
pub fn icon_at(ui: &mut Ui, t: &Theme, r: Rect, id: egui::Id, glyph: &str, tip: &str) -> Response {
    let resp = ui.interact(r, id, Sense::click());
    paint_icon(ui, t, r, &resp, glyph, false);
    name(resp, ui, tip)
}

fn name(resp: Response, ui: &Ui, tip: &str) -> Response {
    let enabled = ui.is_enabled();
    resp.widget_info(|| WidgetInfo::labeled(WidgetType::Button, enabled, tip));
    resp.on_hover_text(tip)
}

fn paint_icon(ui: &Ui, t: &Theme, r: Rect, resp: &Response, glyph: &str, on: bool) {
    let hot = resp.hovered() || resp.has_focus();
    if on || hot {
        ui.painter().rect_filled(r, 6.0, if on { t.accent_bg } else { t.hover });
    }
    let col = if on { t.accent } else if hot { t.text } else { t.muted };
    let size = (r.height() * 0.54).clamp(10.0, 15.0);
    ui.painter().text(r.center(), Align2::CENTER_CENTER, glyph, FontId::new(size, icons()), col);
}

/// Sélecteur à plusieurs positions ; rend vrai si la valeur change.
pub fn segmented<T: PartialEq + Copy>(ui: &mut Ui, t: &Theme, value: &mut T, items: &[(T, &str)]) -> bool {
    let font = FontId::proportional(13.0);
    let widths: Vec<f32> =
        items.iter().map(|(_, s)| ui.painter().layout_no_wrap((*s).into(), font.clone(), t.text).size().x + 26.0).collect();
    let (r, _) = ui.allocate_exact_size(vec2(widths.iter().sum::<f32>() + 4.0, 28.0), Sense::hover());
    ui.painter().rect_filled(r, 7.0, t.hover);
    let mut x = r.left() + 2.0;
    let mut changed = false;
    for ((v, label), w) in items.iter().zip(widths) {
        let cell = Rect::from_min_size(egui::pos2(x, r.top() + 2.0), vec2(w, 24.0));
        x += w;
        let resp = ui.interact(cell, ui.id().with(("segment", *label)), Sense::click());
        let on = *value == *v;
        resp.widget_info(|| WidgetInfo::selected(WidgetType::RadioButton, true, on, *label));
        if on {
            ui.painter().rect_filled(cell, 5.0, if t.dark { t.accent_bg } else { t.edit });
        }
        if resp.has_focus() {
            ui.painter().rect_stroke(cell, 5.0, Stroke::new(1.0_f32, t.accent), StrokeKind::Inside);
        }
        let col = if on || resp.hovered() { t.text } else { t.muted };
        ui.painter().text(cell.center(), Align2::CENTER_CENTER, *label, font.clone(), col);
        if resp.clicked() && !on {
            *value = *v;
            changed = true;
        }
    }
    changed
}

/// Interrupteur avec libellé, sur toute la largeur. Vrai si modifié.
pub fn switch(ui: &mut Ui, t: &Theme, on: &mut bool, label: &str) -> bool {
    let (r, mut resp) = ui.allocate_exact_size(vec2(ui.available_width(), 26.0), Sense::click());
    if resp.clicked() {
        *on = !*on;
        resp.mark_changed();
    }
    let (enabled, state) = (ui.is_enabled(), *on);
    resp.widget_info(|| WidgetInfo::selected(WidgetType::Checkbox, enabled, state, label));
    let p = ui.painter().with_clip_rect(ui.clip_rect());
    let track = Rect::from_center_size(egui::pos2(r.right() - 15.0, r.center().y), vec2(28.0, 16.0));
    let k = ui.ctx().animate_bool(resp.id, *on);
    let fade = |c: Color32| if enabled { c } else { c.gamma_multiply(0.45) };
    p.rect_filled(track, 8.0, fade(t.number.lerp_to_gamma(t.accent, k)));
    p.circle_filled(egui::pos2(egui::lerp(track.left() + 8.0..=track.right() - 8.0, k), track.center().y), 6.0, Color32::WHITE);
    if resp.has_focus() {
        p.rect_stroke(track.expand(2.0), 10.0, Stroke::new(1.0_f32, t.accent), StrokeKind::Outside);
    }
    elide(ui, Rect::from_min_max(r.min, egui::pos2(track.left() - 8.0, r.bottom())), label, FontId::proportional(13.0), fade(t.text));
    resp.changed()
}

/// Interrupteur compact pour une barre : libellé puis glissière, à sa largeur. `dot` :
/// pastille d'état à gauche du libellé (couleur), par exemple pour un service.
pub fn bar_switch(ui: &mut Ui, t: &Theme, on: &mut bool, label: &str, dot: Option<Color32>) -> Response {
    let font = FontId::proportional(12.5);
    let galley = ui.painter().layout_no_wrap(label.to_owned(), font.clone(), t.text);
    let lead = if dot.is_some() { 12.0 } else { 0.0 };
    let width = lead + galley.size().x + 8.0 + 28.0;
    let (r, mut resp) = ui.allocate_exact_size(vec2(width, 24.0), Sense::click());
    if resp.clicked() {
        *on = !*on;
        resp.mark_changed();
    }
    let (enabled, state) = (ui.is_enabled(), *on);
    resp.widget_info(|| WidgetInfo::selected(WidgetType::Checkbox, enabled, state, label));
    let p = ui.painter();
    let fade = |c: Color32| if enabled { c } else { c.gamma_multiply(0.45) };
    if let Some(c) = dot {
        p.circle_filled(egui::pos2(r.left() + 4.0, r.center().y), 3.5, fade(c));
    }
    let color = if resp.hovered() { t.text } else { t.text.gamma_multiply(0.85) };
    p.text(egui::pos2(r.left() + lead, r.center().y), Align2::LEFT_CENTER, label, font, fade(color));
    let track = Rect::from_center_size(egui::pos2(r.right() - 14.0, r.center().y), vec2(28.0, 16.0));
    let k = ui.ctx().animate_bool(resp.id, *on);
    p.rect_filled(track, 8.0, fade(t.number.lerp_to_gamma(t.accent, k)));
    p.circle_filled(egui::pos2(egui::lerp(track.left() + 8.0..=track.right() - 8.0, k), track.center().y), 6.0, Color32::WHITE);
    if resp.has_focus() {
        p.rect_stroke(track.expand(2.0), 10.0, Stroke::new(1.0_f32, t.accent), StrokeKind::Outside);
    }
    resp
}

/// Texte sur une ligne, coupé par « … » s'il dépasse.
pub fn elide(ui: &Ui, r: Rect, text: &str, font: FontId, color: Color32) {
    let mut job = egui::text::LayoutJob::simple_singleline(text.replace(['\n', '\r', '\t'], " "), font, color);
    job.wrap = egui::text::TextWrapping::truncate_at_width(r.width().max(0.0));
    let g = ui.painter().layout_job(job);
    ui.painter().galley(egui::pos2(r.left(), r.center().y - g.size().y / 2.0), g, color);
}

pub fn pill(ui: &mut Ui, text: &str, (fg, bg): (Color32, Color32), selected: bool) -> Response {
    let g = ui.painter().layout_no_wrap(text.into(), FontId::proportional(12.0), fg);
    let (r, resp) = ui.allocate_exact_size(g.size() + vec2(14.0, 3.0), Sense::click());
    ui.painter().rect_filled(r, 5.0, bg);
    if selected || resp.hovered() || resp.has_focus() {
        ui.painter().rect_stroke(r, 5.0, Stroke::new(1.0_f32, fg), StrokeKind::Inside);
    }
    ui.painter().galley(r.center() - g.size() / 2.0, g, fg);
    resp.widget_info(|| WidgetInfo::labeled(WidgetType::Button, true, text));
    resp
}

/// Texte cliquable sans cadre (barre d'état).
pub fn link(ui: &mut Ui, t: &Theme, text: &str, color: Color32) -> Response {
    let g = ui.painter().layout_no_wrap(text.into(), FontId::proportional(12.0), color);
    let (r, resp) = ui.allocate_exact_size(g.size() + vec2(10.0, 4.0), Sense::click());
    if resp.hovered() || resp.has_focus() {
        ui.painter().rect_filled(r, 5.0, t.hover);
    }
    ui.painter().galley(r.center() - g.size() / 2.0, g, color);
    resp.widget_info(|| WidgetInfo::labeled(WidgetType::Button, true, text));
    resp
}

pub fn primary(ui: &mut Ui, t: &Theme, text: &str) -> Response {
    let b = egui::Button::new(egui::RichText::new(text).color(Color32::WHITE));
    ui.add(b.fill(if t.dark { Color32::from_rgb(0x35, 0x74, 0xf0) } else { t.accent }).stroke(Stroke::NONE))
}

pub fn section(ui: &mut Ui, t: &Theme, text: &str) {
    ui.add_space(10.0);
    ui.label(egui::RichText::new(text).color(t.muted).font(FontId::new(12.0, bold())));
}

pub fn field(ui: &mut Ui, text: &mut String, hint: &str, width: f32) -> Response {
    ui.add(egui::TextEdit::singleline(text).hint_text(hint).desired_width(width).margin(vec2(8.0, 5.0)))
}

/// Ligne de liste de hauteur fixe : fond au survol, contenu dessiné par l'appelant.
pub fn row(ui: &mut Ui, t: &Theme, selected: bool, height: f32) -> (Rect, Response) {
    let (r, resp) = ui.allocate_exact_size(vec2(ui.available_width(), height), Sense::click());
    if selected || resp.hovered() || resp.has_focus() || resp.contains_pointer() {
        ui.painter().rect_filled(r, 5.0, if selected { t.accent_bg } else { t.hover });
    }
    (r, resp)
}
