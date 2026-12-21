//! Éditeur de texte : numéros de ligne fixes, surlignage, bandes de couleur, défilement pilotable.
use super::theme::Theme;
use crate::engine::Kind;
use eframe::egui::{
    self,
    text::{CCursor, LayoutJob, LayoutSection},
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
        line_height: Some((look.font_size * t.line_height).round()),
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
            digits.max(3.0) * look.font_size * 0.56 + 22.0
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
                (look.highlight, t.dark, t.line_height.to_bits()),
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
                .margin(Margin { left: 4, right: 24, top: 8, bottom: 24 })
                .desired_width(f32::INFINITY)
                .min_size(egui::vec2(0.0, area.height()))
                .hint_text(egui::RichText::new(hint).color(t.muted).font(FontId::proportional(13.0)))
                .layouter(&mut layouter)
                .show(ui);
            (edit, bg, ui.painter().clone())
        });
        let (edit, bg, painter) = shown.inner;
        let (galley, origin, resp) = (edit.galley, edit.galley_pos, edit.response);
        out.changed = resp.changed();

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
        out.scrolled = forced.is_none() && (new - self.offset).length() > 0.5;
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
                let row_h = (look.font_size * t.line_height).round();
                let y = origin.y + a + row_h / 2.0;
                if y > full.bottom() + row_h {
                    break;
                }
                let on = current.is_some_and(|c| c >= a && c < b);
                let pos = Pos2::new(gutter_rect.right() - 12.0, y);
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
                ui.label(egui::RichText::new("Sélectionner un mot d'abord").color(t.muted));
                return;
            }
            let short: String = target.chars().take(36).collect();
            ui.label(egui::RichText::new(short).monospace().color(t.muted));
            ui.separator();
            if ui.button("Ajouter comme mot-clé").clicked() {
                out.action = Some(MenuAction::AddKeyword(target.clone()));
                ui.close();
            }
            if ui.button("Ne jamais remplacer").clicked() {
                out.action = Some(MenuAction::Exclude(target.clone()));
                ui.close();
            }
            if ui.button("Copier").clicked() {
                ui.ctx().copy_text(target.clone());
                ui.close();
            }
        });
        out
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
