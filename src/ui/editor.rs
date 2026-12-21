//! Éditeur de texte : numéros de ligne fixes, surlignage, bandes de couleur, défilement pilotable.
use super::carets::{Caret, Carets, Move};
use super::theme::{Theme, LINE_HEIGHT};
use crate::engine::Kind;
use crate::lang::tr;
use eframe::egui::{
    self,
    text::{CCursor, CCursorRange, LayoutJob, LayoutSection},
    text_edit::TextEditState,
    Align2, Color32, FontId, Galley, Id, Margin, Pos2, Rect, ScrollArea, Shape, Stroke, StrokeKind, TextBuffer, TextEdit,
    TextFormat, Ui, Vec2,
};
use std::ops::Range;
use std::sync::Arc;

#[derive(Clone, Copy, PartialEq, Debug)]
pub enum Paint {
    Token(Kind),
    ChangedWord,
}

/// Portion surlignée ; `link` relie les deux côtés d'un même remplacement.
#[derive(Clone, Debug)]
pub struct Mark {
    pub range: Range<usize>,
    pub paint: Paint,
    pub link: usize,
}

pub struct Look<'a> {
    pub theme: &'a Theme,
    pub font_size: f32,
    pub wrap: bool,
    pub numbers: bool,
    pub highlight: bool,
}

#[derive(Default)]
pub struct Editor {
    marks: Vec<Mark>,
    /// Texte pour lequel `marks` a été calculé.
    base: String,
    revision: u64,
    cache: Option<(u64, Arc<Galley>)>,
    /// Témoin issu du cache d'egui : s'il change, l'atlas de glyphes a été refait et nos
    /// textes mis en page pointent vers des images périmées.
    probe: Option<Arc<Galley>>,
    /// Haut de chaque ligne logique, puis bas du texte, dans le repère du texte.
    tops: Vec<f32>,
    tops_key: u64,
    origin: Pos2,
    offset: Vec2,
    max_offset: Vec2,
    pub view: Option<Rect>,
    force: Option<Vec2>,
    selection: String,
    menu_text: String,
    carets: Carets,
    /// Point de départ d'une sélection en colonne, dans le repère du texte.
    column: Option<Pos2>,
    /// Sélection en colonne au bouton du milieu : point de départ à l'écran.
    middle: Option<Pos2>,
    refocus: bool,
    /// Taille du texte à la dernière image : s'il change ailleurs, les curseurs sont périmés.
    seen_len: usize,
    /// Résultats de la recherche, en caractères, et celui qui est choisi.
    found: Arc<Vec<Range<usize>>>,
    found_current: Option<usize>,
    /// Le prochain défilement imposé compte comme un geste : l'autre volet suit.
    report_force: bool,
}

pub enum MenuAction {
    AddKeyword(String),
    Exclude(String),
}

#[derive(Default)]
pub struct EditorOut {
    pub changed: bool,
    /// L'utilisateur a fait défiler (et non le programme).
    pub scrolled: bool,
    pub hovered: Option<usize>,
    pub action: Option<MenuAction>,
}

/// Recale les portions après une frappe, en attendant le nouveau calcul.
fn shifted(marks: &[Mark], old: &str, new: &str) -> Vec<Mark> {
    let (a, b) = (old.as_bytes(), new.as_bytes());
    let head = a.iter().zip(b).take_while(|(x, y)| x == y).count();
    let room = a.len().min(b.len()) - head;
    let tail = a.iter().rev().zip(b.iter().rev()).take(room).take_while(|(x, y)| x == y).count();
    marks
        .iter()
        .filter_map(|m| {
            let range = if m.range.end <= head {
                m.range.clone()
            } else if m.range.start >= a.len() - tail {
                m.range.start + b.len() - a.len()..m.range.end + b.len() - a.len()
            } else {
                return None;
            };
            Some(Mark { range, ..m.clone() })
        })
        .collect()
}

fn build_job(text: &str, marks: &[Mark], look: &Look, wrap_width: f32) -> LayoutJob {
    let t = look.theme;
    let font = FontId::new(look.font_size, super::theme::code());
    let format = |color, background| TextFormat {
        font_id: font.clone(),
        color,
        background,
        line_height: Some((look.font_size * LINE_HEIGHT).round()),
        valign: egui::Align::Center,
        ..Default::default()
    };
    let mut job = LayoutJob { text: text.to_owned(), ..Default::default() };
    job.wrap.max_width = wrap_width;
    let mut push = |r: Range<usize>, f| {
        if !r.is_empty() {
            job.sections.push(LayoutSection { leading_space: 0.0, byte_range: r, format: f });
        }
    };
    let mut at = 0;
    for m in marks.iter().filter(|_| look.highlight) {
        let r = m.range.clone();
        if r.start < at || r.end > text.len() || !text.is_char_boundary(r.start) || !text.is_char_boundary(r.end) {
            continue;
        }
        let (fg, bg) = match m.paint {
            Paint::Token(Kind::Ip) => t.ip,
            Paint::Token(Kind::Keyword) => t.keyword,
            Paint::Token(Kind::Detection) => t.detection,
            Paint::ChangedWord => (t.text, t.changed.1),
        };
        push(at..r.start, format(t.text, Color32::TRANSPARENT));
        push(r.clone(), format(fg, bg));
        at = r.end;
    }
    push(at..text.len(), format(t.text, Color32::TRANSPARENT));
    if text.is_empty() {
        // Une section vide fixe la hauteur du curseur dans un texte vide.
        job.sections.push(LayoutSection { leading_space: 0.0, byte_range: 0..0, format: format(t.text, Color32::TRANSPARENT) });
    }
    job
}

fn byte_of(text: &str, chars: usize) -> usize {
    text.char_indices().nth(chars).map_or(text.len(), |(i, _)| i)
}

fn mark_rect(g: &Galley, text: &str, r: &Range<usize>) -> Option<Rect> {
    let start = text.get(..r.start)?.chars().count();
    let len = text.get(r.clone())?.chars().count();
    let a = g.pos_from_cursor(CCursor::new(start));
    let b = g.pos_from_cursor(CCursor::new(start + len));
    (a.top() == b.top()).then(|| Rect::from_min_max(a.left_top(), b.right_bottom()))
}

/// Mot sous une position, au sens large : noms d'hôtes et adresses compris.
fn word_at(text: &str, byte: usize) -> &str {
    let part = |c: char| c.is_alphanumeric() || "_-.@".contains(c);
    let s = text[..byte].char_indices().rev().take_while(|(_, c)| part(*c)).last().map_or(byte, |(i, _)| i);
    let e = text[byte..].find(|c| !part(c)).map_or(text.len(), |i| byte + i);
    text[s..e].trim_matches(['.', '-'])
}

impl Editor {
    pub fn set_marks(&mut self, text: &str, marks: Vec<Mark>) {
        self.marks = marks;
        self.base = text.to_owned();
        self.revision += 1;
    }

    pub fn line_count(&self) -> usize {
        self.tops.len().saturating_sub(1)
    }

    fn top(&self, line: usize) -> f32 {
        self.tops.get(line).or(self.tops.last()).copied().unwrap_or(0.0)
    }

    /// Position à l'écran du haut d'une ligne.
    pub fn screen_y(&self, line: usize) -> f32 {
        self.origin.y + self.top(line)
    }

    pub fn offset(&self) -> Vec2 {
        self.offset
    }

    pub fn scroll_to(&mut self, offset: Vec2) {
        let o = offset.clamp(Vec2::ZERO, self.max_offset);
        if (o - self.offset).length() > 0.5 {
            self.force = Some(o);
        }
    }

    pub fn show_line(&mut self, line: usize) {
        let h = self.view.map_or(0.0, |r| r.height());
        self.scroll_to(Vec2::new(self.offset.x, self.top(line) - h / 3.0));
    }

    pub fn selection(&self) -> &str {
        &self.selection
    }

    pub fn set_found(&mut self, found: Arc<Vec<Range<usize>>>, current: Option<usize>) {
        (self.found, self.found_current) = (found, current);
    }

    /// Amène un caractère dans la vue, sans bouger s'il y est déjà.
    pub fn show_char(&mut self, at: usize) {
        let (Some((_, g)), Some(view)) = (&self.cache, self.view) else { return };
        let r = g.pos_from_cursor(CCursor::new(at));
        let mut to = self.offset;
        if r.top() < to.y || r.bottom() > to.y + view.height() - 40.0 {
            to.y = r.top() - view.height() / 3.0;
        }
        if r.left() < to.x || r.left() > to.x + view.width() - 60.0 {
            to.x = r.left() - view.width() / 2.0;
        }
        let before = self.force;
        self.scroll_to(to);
        self.report_force = self.force != before;
    }

    /// Ligne (fractionnaire) au point d'ancrage, et position de ce point dans la vue.
    /// L'ancre glisse du haut vers le bas de la vue : les deux extrémités restent alignées.
    pub fn anchor(&self) -> (f32, f32) {
        let k = if self.max_offset.y > 0.0 { self.offset.y / self.max_offset.y } else { 0.0 };
        (self.line_at(self.offset.y + k * self.height()), k)
    }

    fn height(&self) -> f32 {
        self.view.map_or(0.0, |r| r.height())
    }

    fn line_at(&self, y: f32) -> f32 {
        let i = self.tops.partition_point(|t| *t <= y).saturating_sub(1);
        let (a, b) = (self.top(i), self.top(i + 1));
        i as f32 + if b > a { ((y - a) / (b - a)).clamp(0.0, 1.0) } else { 0.0 }
    }

    pub fn align(&mut self, line: f32, k: f32, x: f32) {
        let i = line.max(0.0) as usize;
        let y = egui::lerp(self.top(i)..=self.top(i + 1), line.fract().max(0.0));
        self.scroll_to(Vec2::new(x, y - k * self.height()));
    }

    /// `bands` : lignes à colorer. Une bande vide trace un trait entre deux lignes.
    #[allow(clippy::too_many_arguments)]
    pub fn show(
        &mut self,
        ui: &mut Ui,
        id: Id,
        text: &mut String,
        look: &Look,
        bands: &[(Range<usize>, Color32)],
        linked: Option<usize>,
        hint: &str,
    ) -> EditorOut {
        let t = look.theme;
        let full = ui.available_rect_before_wrap();
        let mut out = EditorOut::default();
        let num_font = FontId::monospace(look.font_size - 1.0);
        let gutter = if look.numbers {
            let digits = self.line_count().max(1).ilog10() as f32 + 1.0;
            digits.max(2.0) * look.font_size * 0.56 + 14.0
        } else {
            8.0
        };
        let area = Rect::from_min_max(Pos2::new(full.left() + gutter, full.top()), full.max);
        let gutter_rect = Rect::from_min_max(full.min, Pos2::new(area.left(), full.bottom()));
        let gutter_bg = ui.painter().add(Shape::Noop);

        let probe = ui.fonts_mut(|f| f.layout_no_wrap("0".into(), num_font.clone(), Color32::WHITE));
        if !self.probe.as_ref().is_some_and(|p| Arc::ptr_eq(p, &probe)) {
            self.cache = None;
            self.probe = Some(probe);
        }
        let (marks, base, revision, cache) = (&self.marks, &self.base, self.revision, &mut self.cache);
        let mut layouter = |ui: &Ui, buf: &dyn TextBuffer, width: f32| {
            let s = buf.as_str();
            let width = if look.wrap { width } else { f32::INFINITY };
            let key = egui::util::hash((
                s,
                revision,
                width.to_bits(),
                look.font_size.to_bits(),
                (look.highlight, t.dark),
                ui.ctx().pixels_per_point().to_bits(),
            ));
            if let Some((k, g)) = cache.as_ref() {
                if *k == key {
                    return g.clone();
                }
            }
            let job = if s == base { build_job(s, marks, look, width) } else { build_job(s, &shifted(marks, base, s), look, width) };
            let g = ui.fonts_mut(|f| f.layout_job(job));
            *cache = Some((key, g.clone()));
            g
        };

        if self.carets.is_active() && (self.seen_len != text.len() || !self.carets.is_valid(text)) {
            self.carets.clear();
        }
        // Pendant un geste du milieu, l'éditeur est inerte et egui lui retire le clavier.
        if self.middle.is_some() || std::mem::take(&mut self.refocus) {
            ui.memory_mut(|m| m.request_focus(id));
        }
        let before = ui.ctx().memory(|m| m.has_focus(id)).then(|| cursor_bytes(ui, id, text)).flatten();
        let typed = keys(ui, id, &mut self.carets, text);
        if let Some(c) = self.carets.main() {
            place_cursor(ui, id, text, c.head, c.head);
        }
        let (down, pressed, pointer) = ui.input(|i| {
            let middle = egui::PointerButton::Middle;
            (i.pointer.button_down(middle), i.pointer.button_pressed(middle), i.pointer.interact_pos())
        });
        if pressed && ui.rect_contains_pointer(area) {
            self.middle = pointer;
        }
        let middle = self.middle;
        if !down && self.middle.take().is_some() {
            self.refocus = true;
        }
        let (carets, column) = (&mut self.carets, &mut self.column);
        let (found, found_current) = (&self.found, self.found_current);

        let mut scroll = ScrollArea::both().id_salt(id).auto_shrink(false);
        let forced = self.force.take();
        if let Some(o) = forced {
            scroll = scroll.scroll_offset(o);
        }
        let mut inner = ui.new_child(egui::UiBuilder::new().max_rect(area));
        inner.set_clip_rect(area.intersect(ui.clip_rect()));
        let shown = scroll.show(&mut inner, |ui| {
            let bg = ui.painter().add(Shape::Noop);
            let edit = TextEdit::multiline(text)
                .id(id)
                .frame(false)
                .code_editor()
                // Sinon egui ferait sa propre sélection, ligne à ligne, avec ce bouton.
                .interactive(middle.is_none())
                .margin(Margin { left: 4, right: 24, top: 8, bottom: 24 })
                .desired_width(f32::INFINITY)
                .min_size(egui::vec2(0.0, area.height()))
                .hint_text(egui::RichText::new(hint).color(t.muted).font(FontId::proportional(13.0)))
                .layouter(&mut layouter)
                .show(ui);
            if typed.moved {
                if let Some(c) = carets.main() {
                    let at = text.get(..c.head).map_or(0, |s| s.chars().count());
                    let r = edit.galley.pos_from_cursor(CCursor::new(at)).translate(edit.galley_pos.to_vec2());
                    ui.scroll_to_rect(r.expand(12.0), None);
                }
            }
            match (middle, pointer) {
                (Some(from), Some(to)) => middle_drag(ui, id, &edit, text, carets, column, (from, to), pressed, down),
                _ => mouse(ui, id, &edit, text, carets, column, before),
            }
            paint_found(ui, t, &edit.galley, edit.galley_pos, found, found_current);
            if carets.is_active() && ui.memory(|m| m.has_focus(id)) {
                paint_carets(ui, t, &edit.galley, edit.galley_pos, text, carets);
                // Échap quitte les curseurs multiples, pas l'éditeur.
                let keep = egui::EventFilter { tab: true, horizontal_arrows: true, vertical_arrows: true, escape: true };
                ui.memory_mut(|m| m.set_focus_lock_filter(id, keep));
            }
            (edit, bg, ui.painter().clone())
        });
        let (edit, bg, painter) = shown.inner;
        let (galley, origin, resp) = (edit.galley, edit.galley_pos, edit.response);
        out.changed = resp.changed() || typed.changed;
        self.seen_len = text.len();

        // Lignes logiques (une ligne repliée compte pour une).
        let key = self.cache.as_ref().map_or(0, |c| c.0);
        if key != self.tops_key || self.tops.is_empty() {
            self.tops_key = key;
            self.tops.clear();
            let mut first = true;
            for r in &galley.rows {
                if first {
                    self.tops.push(r.pos.y);
                }
                first = r.row.ends_with_newline;
            }
            self.tops.push(galley.size().y);
        }
        self.origin = origin;
        self.view = Some(shown.inner_rect);
        self.max_offset = (shown.content_size - shown.inner_rect.size()).max(Vec2::ZERO);
        let new = shown.state.offset;
        out.scrolled = (forced.is_none() || std::mem::take(&mut self.report_force)) && (new - self.offset).length() > 0.5;
        self.offset = new;

        // Bandes, sous le texte et sous les numéros.
        let visible = shown.inner_rect.y_range();
        let strips = |x: egui::Rangef| {
            let one = |(l, color): &(Range<usize>, Color32)| {
                let (a, b) = (origin.y + self.top(l.start), origin.y + self.top(l.end));
                let r = Rect::from_x_y_ranges(x, if l.is_empty() { a - 1.0..=a + 1.0 } else { a..=b });
                r.y_range().intersects(visible).then(|| Shape::rect_filled(r, 0.0, *color))
            };
            Shape::Vec(bands.iter().filter_map(one).collect())
        };
        painter.set(bg, strips(full.x_range()));
        ui.painter().set(gutter_bg, strips(gutter_rect.x_range()));
        if look.numbers {
            let p = ui.painter().with_clip_rect(gutter_rect.intersect(ui.clip_rect()));
            let current = edit.cursor_range.filter(|_| resp.has_focus()).map(|c| galley.pos_from_cursor(c.primary).center().y);
            let from = self.line_at(self.offset.y - 40.0) as usize;
            for i in from..self.line_count() {
                let (a, b) = (self.tops[i], self.tops[i + 1]);
                let row_h = (look.font_size * LINE_HEIGHT).round();
                let y = origin.y + a + row_h / 2.0;
                if y > full.bottom() + row_h {
                    break;
                }
                let on = current.is_some_and(|c| c >= a && c < b);
                let pos = Pos2::new(gutter_rect.right() - 8.0, y);
                p.text(pos, Align2::RIGHT_CENTER, i + 1, num_font.clone(), if on { t.text } else { t.number });
            }
        }

        // Survol lié
        let in_sync = self.base == *text;
        let pointer = resp.hover_pos();
        let byte_under = |p: Pos2| byte_of(text, galley.cursor_from_pos(p - origin).index);
        if in_sync && look.highlight && !self.marks.is_empty() {
            if let Some(p) = pointer {
                let b = byte_under(p);
                let i = self.marks.partition_point(|m| m.range.end < b);
                out.hovered = self.marks[i..].iter().take(2).find_map(|m| {
                    let hit = mark_rect(&galley, text, &m.range).is_some_and(|r| r.contains(p - origin.to_vec2()));
                    (hit && matches!(m.paint, Paint::Token(_))).then_some(m.link)
                });
            }
            if let Some(m) = linked.and_then(|l| self.marks.iter().find(|m| m.link == l && matches!(m.paint, Paint::Token(_)))) {
                if let Some(r) = mark_rect(&galley, text, &m.range) {
                    let r = r.translate(origin.to_vec2()).expand2(egui::vec2(1.5, 0.0));
                    painter.rect_stroke(r, 3.0, Stroke::new(1.5_f32, t.accent), StrokeKind::Outside);
                }
            }
        }

        // Le clic droit efface la sélection dans egui : on garde celle d'avant l'appui.
        if resp.secondary_clicked() {
            self.menu_text = if self.selection.is_empty() {
                pointer.map(|p| word_at(text, byte_under(p)).to_owned()).unwrap_or_default()
            } else {
                self.selection.clone()
            };
        }
        if !ui.input(|i| i.pointer.any_pressed() || i.pointer.any_down() || i.pointer.any_released()) && !resp.context_menu_opened() {
            self.selection.clear();
            if let Some(c) = edit.cursor_range.filter(|c| !c.is_empty()) {
                let r = c.as_sorted_char_range();
                if r.len() <= 200 {
                    let s: String = text.chars().skip(r.start).take(r.len()).collect();
                    if !s.contains('\n') {
                        self.selection = s.trim().to_owned();
                    }
                }
            }
        }
        let target = self.menu_text.clone();
        resp.context_menu(|ui| {
            if target.is_empty() {
                ui.label(egui::RichText::new(tr("Sélectionner un mot d'abord")).color(t.muted));
                return;
            }
            let short: String = target.chars().take(36).collect();
            ui.label(egui::RichText::new(short).monospace().color(t.muted));
            ui.separator();
            if ui.button(tr("Ajouter comme mot-clé")).clicked() {
                out.action = Some(MenuAction::AddKeyword(target.clone()));
                ui.close();
            }
            if ui.button(tr("Ne jamais remplacer")).clicked() {
                out.action = Some(MenuAction::Exclude(target.clone()));
                ui.close();
            }
            if ui.button(tr("Copier")).clicked() {
                ui.ctx().copy_text(target.clone());
                ui.close();
            }
        });
        out
    }
}

#[derive(Default)]
struct Typed {
    changed: bool,
    moved: bool,
}

/// Sélection ordinaire d'egui, en octets.
fn cursor_bytes(ui: &Ui, id: Id, text: &str) -> Option<Caret> {
    let r = TextEditState::load(ui.ctx(), id)?.cursor.char_range()?;
    Some(Caret::new(byte_of(text, r.secondary.index), byte_of(text, r.primary.index)))
}

fn place_cursor(ui: &Ui, id: Id, text: &str, anchor: usize, head: usize) {
    let at = |b: usize| CCursor::new(text.get(..b).map_or(0, |s| s.chars().count()));
    let mut s = TextEditState::load(ui.ctx(), id).unwrap_or_default();
    s.cursor.set_char_range(Some(CCursorRange::two(at(anchor), at(head))));
    s.store(ui.ctx(), id);
}

/// Applique le clavier à tous les curseurs, avant que l'éditeur d'egui ne le voie.
fn keys(ui: &Ui, id: Id, carets: &mut Carets, text: &mut String) -> Typed {
    use egui::{Event, Key};
    let mut done = Typed::default();
    if !carets.is_active() || !ui.memory(|m| m.has_focus(id)) {
        return done;
    }
    let events = ui.input_mut(|i| std::mem::take(&mut i.events));
    let mut rest = Vec::with_capacity(events.len());
    let mut leave = None;
    for e in events {
        if leave.is_some() {
            rest.push(e);
            continue;
        }
        match &e {
            Event::Text(s) | Event::Ime(egui::ImeEvent::Commit(s)) => {
                // Entrée et Tab arrivent aussi comme touches.
                if !s.is_empty() && s != "\n" && s != "\r" {
                    done.changed |= carets.insert(text, s);
                    done.moved = true;
                }
            }
            Event::Paste(s) => {
                done.changed |= carets.paste(text, &s.replace("\r\n", "\n"));
                done.moved = true;
            }
            Event::Copy | Event::Cut => {
                let s = carets.selected(text);
                if !s.is_empty() {
                    ui.ctx().copy_text(s);
                    if matches!(e, Event::Cut) {
                        done.changed |= carets.delete_selected(text);
                        done.moved = true;
                    }
                }
            }
            Event::Key { key, pressed: true, modifiers: m, .. } => {
                let word = m.command && !m.alt; // Ctrl+Alt : AltGr
                let go = match key {
                    Key::ArrowLeft => Some(if word { Move::WordLeft } else { Move::Left }),
                    Key::ArrowRight => Some(if word { Move::WordRight } else { Move::Right }),
                    Key::ArrowUp => Some(Move::Up),
                    Key::ArrowDown => Some(Move::Down),
                    Key::Home if !word => Some(Move::Home),
                    Key::End if !word => Some(Move::End),
                    _ => None,
                };
                done.moved = true;
                match key {
                    _ if go.is_some() => carets.go(text, go.unwrap(), m.shift),
                    Key::Backspace => done.changed |= carets.delete(text, if word { Move::WordLeft } else { Move::Left }),
                    Key::Delete => done.changed |= carets.delete(text, if word { Move::WordRight } else { Move::Right }),
                    Key::Enter if !word => done.changed |= carets.insert(text, "\n"),
                    Key::Tab if !word && !m.shift => done.changed |= carets.insert(text, "\t"),
                    Key::Escape => leave = Some(false),
                    // Annuler, tout sélectionner, début ou fin du texte : retour au curseur ordinaire.
                    Key::Z | Key::Y | Key::A | Key::Home | Key::End if word => leave = Some(true),
                    _ => {
                        done.moved = false;
                        rest.push(e.clone());
                    }
                }
                if leave == Some(true) {
                    rest.push(e.clone());
                }
            }
            _ => rest.push(e),
        }
    }
    ui.input_mut(|i| i.events = rest);
    if leave.is_some() {
        if let Some(c) = carets.main() {
            place_cursor(ui, id, text, c.anchor, c.head);
        }
        carets.clear();
    }
    done
}

/// Alt+clic ajoute ou retire un curseur ; Alt+glisser sélectionne une colonne.
fn mouse(
    ui: &Ui,
    id: Id,
    edit: &egui::text_edit::TextEditOutput,
    text: &str,
    carets: &mut Carets,
    column: &mut Option<Pos2>,
    before: Option<Caret>,
) {
    // Windows rapporte AltGr comme Ctrl+Alt : il sert à écrire, pas à cliquer.
    let (alt, pressed) = ui.input(|i| (i.modifiers.alt && !i.modifiers.ctrl, i.pointer.primary_pressed()));
    if !alt && column.is_none() {
        if pressed && edit.response.contains_pointer() {
            carets.clear();
        }
        return;
    }
    // Posé au-dessus de l'éditeur, qui ne déplace donc pas son propre curseur.
    let r = ui.interact(edit.response.rect.intersect(ui.clip_rect()), id.with("carets"), egui::Sense::click_and_drag());
    let r = r.on_hover_cursor(egui::CursorIcon::Crosshair);
    let Some(p) = r.interact_pointer_pos().map(|p| p - edit.galley_pos.to_vec2()) else {
        *column = None;
        return;
    };
    if r.clicked() {
        if !carets.is_active() {
            carets.set(before.into_iter().collect());
        }
        carets.toggle(byte_of(text, edit.galley.cursor_from_pos(p.to_vec2()).index));
    }
    if r.drag_started() {
        *column = ui.input(|i| i.pointer.press_origin()).map(|o| o - edit.galley_pos.to_vec2());
    }
    if let (Some(from), true) = (*column, r.dragged()) {
        carets.set(column_carets(&edit.galley, text, from, p));
        ui.scroll_to_rect(Rect::from_center_size(p + edit.galley_pos.to_vec2(), Vec2::splat(4.0)), None);
    }
    if r.drag_stopped() {
        *column = None;
    }
    if r.clicked() || r.dragged() || r.drag_stopped() {
        ui.memory_mut(|m| m.request_focus(id));
        ui.ctx().request_repaint();
    }
}

/// Bouton du milieu : glisser sélectionne une colonne, un simple clic place le curseur.
#[allow(clippy::too_many_arguments)]
fn middle_drag(
    ui: &Ui,
    id: Id,
    edit: &egui::text_edit::TextEditOutput,
    text: &str,
    carets: &mut Carets,
    column: &mut Option<Pos2>,
    (from, to): (Pos2, Pos2),
    pressed: bool,
    down: bool,
) {
    let origin = edit.galley_pos.to_vec2();
    if pressed {
        // Repère du texte : le départ reste juste si la vue défile pendant le geste.
        *column = Some(from - origin);
    }
    let start = column.unwrap_or(from - origin);
    let end = if (to - from).length() < 4.0 { start } else { to - origin };
    carets.set(column_carets(&edit.galley, text, start, end));
    if !carets.is_active() {
        // Sous la dernière ligne : fin du texte.
        carets.toggle(text.len());
    }
    ui.scroll_to_rect(Rect::from_center_size(to, Vec2::splat(4.0)), None);
    ui.memory_mut(|m| m.request_focus(id));
    ui.ctx().request_repaint();
    if !down {
        *column = None;
        if let ([c], true) = (carets.all(), carets.is_active()) {
            place_cursor(ui, id, text, c.anchor, c.head);
            carets.clear();
        }
    }
}

/// Un curseur par ligne affichée entre deux points ; le principal est sur la ligne d'arrivée.
fn column_carets(g: &Galley, text: &str, from: Pos2, to: Pos2) -> Vec<Caret> {
    let (y0, y1) = (from.y.min(to.y), from.y.max(to.y));
    let mut chars = Vec::new();
    let mut start = 0;
    for r in &g.rows {
        let (top, bottom) = (r.pos.y, r.pos.y + r.size.y);
        if bottom > y0 && top <= y1 {
            let at = |x: f32| start + r.char_at(x - r.pos.x);
            chars.push((at(from.x), at(to.x)));
        }
        start += r.char_count_including_newline();
    }
    // Conversion en octets en un seul parcours : les lignes sont dans l'ordre.
    let mut it = text.char_indices().map(|(i, _)| i).chain([text.len()]).enumerate().peekable();
    let mut byte = |n: usize| {
        while it.peek().is_some_and(|(k, _)| *k < n) {
            it.next();
        }
        it.peek().map_or(text.len(), |(_, b)| *b)
    };
    let mut out: Vec<Caret> = chars
        .into_iter()
        .map(|(a, h)| {
            let (lo, hi) = (byte(a.min(h)), byte(a.max(h)));
            if a <= h { Caret::new(lo, hi) } else { Caret::new(hi, lo) }
        })
        .collect();
    // Les lignes trop courtes ne comptent que si rien n'est sélectionné ailleurs.
    if out.iter().any(|c| !c.is_empty()) {
        out.retain(|c| !c.is_empty());
    }
    if to.y < from.y {
        out.reverse();
    }
    out
}

/// Surligne les résultats de recherche visibles.
fn paint_found(ui: &Ui, t: &Theme, g: &Galley, origin: Pos2, found: &[Range<usize>], current: Option<usize>) {
    if found.is_empty() {
        return;
    }
    let clip = ui.clip_rect().y_range();
    let mut start = 0;
    for r in &g.rows {
        let end = start + r.char_count_excluding_newline();
        let y = egui::Rangef::new(origin.y + r.pos.y, origin.y + r.pos.y + r.size.y);
        if y.min > clip.max {
            break;
        }
        if y.intersects(clip) {
            let x = |c: usize| origin.x + r.pos.x + r.x_offset(c - start);
            let first = found.partition_point(|m| m.end <= start);
            for (i, m) in found.iter().enumerate().skip(first).take_while(|(_, m)| m.start < end) {
                let (a, b) = (m.start.max(start), m.end.min(end));
                if a >= b {
                    continue;
                }
                let rect = Rect::from_x_y_ranges(x(a)..=x(b), y);
                let on = current == Some(i);
                ui.painter().rect_filled(rect, 2.0, t.warn.gamma_multiply(if on { 0.45 } else { 0.22 }));
                if on {
                    ui.painter().rect_stroke(rect, 2.0, Stroke::new(1.5_f32, t.warn), StrokeKind::Outside);
                }
            }
        }
        start += r.char_count_including_newline();
    }
}

fn paint_carets(ui: &Ui, t: &Theme, g: &Galley, origin: Pos2, text: &str, carets: &Carets) {
    // Octets vers caractères, en un parcours des bornes triées.
    let mut edges: Vec<usize> = carets.all().iter().flat_map(|c| [c.anchor, c.head]).collect();
    edges.sort_unstable();
    edges.dedup();
    let (mut n, mut last) = (0, 0);
    let chars: Vec<usize> = edges
        .iter()
        .map(|b| {
            n += text[last..*b].chars().count();
            last = *b;
            n
        })
        .collect();
    let char_of = |b: usize| chars[edges.binary_search(&b).unwrap()];
    let list: Vec<_> = carets.all().iter().map(|c| (char_of(c.range().start), char_of(c.range().end), char_of(c.head))).collect();
    let clip = ui.clip_rect().y_range();
    let fill = t.accent.gamma_multiply(0.35);
    let mut start = 0;
    for (k, r) in g.rows.iter().enumerate() {
        let end = start + r.char_count_excluding_newline();
        let y = egui::Rangef::new(origin.y + r.pos.y, origin.y + r.pos.y + r.size.y);
        if y.intersects(clip) {
            // Au bord d'une ligne repliée, le curseur appartient à la ligne suivante.
            let wrapped = !r.ends_with_newline && k + 1 < g.rows.len();
            let x = |c: usize| origin.x + r.pos.x + r.x_offset(c - start);
            for (a, b, head) in &list {
                let (s, e) = ((*a).max(start), (*b).min(end));
                if s < e {
                    ui.painter().rect_filled(Rect::from_x_y_ranges(x(s)..=x(e), y), 0.0, fill);
                }
                if *head >= start && (*head < end || *head == end && !wrapped) {
                    ui.painter().vline(x(*head), y, Stroke::new(1.5_f32, t.accent));
                }
            }
        }
        start += r.char_count_including_newline();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn marks_follow_an_edit() {
        let m = |r| Mark { range: r, paint: Paint::ChangedWord, link: 0 };
        let got = |a: &str, b: &str| shifted(&[m(0..2), m(3..5), m(6..8)], a, b).into_iter().map(|m| m.range).collect::<Vec<_>>();
        assert_eq!(got("aa bb cc", "aa Xbb cc"), vec![0..2, 4..6, 7..9]);
        assert_eq!(got("aa bb cc", "aa b cc"), vec![0..2, 5..7]);
        assert_eq!(got("aa bb cc", ""), Vec::<Range<usize>>::new());
    }

    #[test]
    fn word_under_pointer() {
        assert_eq!(word_at("x é srv-a.b. y", 6), "srv-a.b");
        assert_eq!(word_at("", 0), "");
    }
}
