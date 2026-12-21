//! Mode Comparaison : deux volets modifiables, blocs reliés, défilement aligné.
use super::editor::{Editor, Mark, Paint};
use super::theme::Theme;
use super::widgets::{icon, bar_icon, link, pill};
use super::{split, App, Job, MenuAction, Side};
use crate::diff::{Change, Diff};
use crate::lang::{count, tr};
use eframe::egui::{self, pos2, vec2, Color32, Id, Mesh, Rect, Shape, Ui, UiBuilder};
use std::ops::Range;
use zeroize::Zeroize;

#[derive(Default)]
pub struct Compare {
    pub texts: [String; 2],
    pub names: [String; 2],
    pub diff: Diff,
    pub editors: [Editor; 2],
    pub job: Job,
    current: Option<usize>,
}

fn color(t: &Theme, c: Change) -> Color32 {
    match c {
        Change::Added => t.added.0,
        Change::Removed => t.removed.0,
        Change::Modified => t.changed.0,
    }
}

impl Compare {
    /// Efface textes et résultats, sans perdre le fil d'un calcul en cours.
    pub fn wipe(&mut self) {
        self.texts.iter_mut().chain(&mut self.names).for_each(Zeroize::zeroize);
        *self = Self { job: std::mem::take(&mut self.job), ..Default::default() };
    }

    pub fn set(&mut self, diff: Diff) {
        let marks = |words: &dyn Fn(usize) -> Vec<Range<usize>>| {
            let all = (0..diff.blocks.len()).flat_map(words);
            all.map(|range| Mark { range, paint: Paint::ChangedWord, link: 0 }).collect::<Vec<_>>()
        };
        self.editors[0].set_marks(&self.texts[0], marks(&|i| diff.blocks[i].left_words.clone()));
        self.editors[1].set_marks(&self.texts[1], marks(&|i| diff.blocks[i].right_words.clone()));
        self.current = self.current.filter(|c| *c < diff.blocks.len());
        self.diff = diff;
    }

    /// Différence suivante (1) ou précédente (-1), en boucle.
    pub fn step(&mut self, by: isize) {
        let n = self.diff.blocks.len() as isize;
        if n == 0 {
            return;
        }
        let i = match self.current {
            Some(c) => (c as isize + by).rem_euclid(n),
            None if by > 0 => 0,
            None => n - 1,
        } as usize;
        self.current = Some(i);
        let b = &self.diff.blocks[i];
        self.editors[0].show_line(b.left.start);
        self.editors[1].show_line(b.right.start);
    }
}

impl App {
    pub(super) fn compare_view(&mut self, ui: &mut Ui, t: &Theme) {
        let [left, mid, right] = split(ui.available_rect_before_wrap(), 56.0);
        let mut action = None;
        for (side, rect) in [(Side::Left, left), (Side::Right, right)] {
            let i = side.i();
            let name = self.compare.names[i].clone();
            let body = self.pane(ui, t, rect, side, [tr("Gauche"), tr("Droite")][i], &name);
            let look = self.look(t);
            let c = &mut self.compare;
            let bands: Vec<(Range<usize>, Color32)> = c
                .diff
                .blocks
                .iter()
                .map(|b| {
                    let r = if i == 0 { &b.left } else { &b.right };
                    // Sans ligne de ce côté, un simple trait marque l'endroit.
                    let strong = if b.change == Change::Added { t.added.1 } else { t.removed.1 };
                    (r.clone(), if r.is_empty() { strong } else { color(t, b.change) })
                })
                .collect();
            let hint = [tr("Coller, ouvrir ou déposer le premier texte"), tr("Coller, ouvrir ou déposer le second texte")][i];
            let mut child = ui.new_child(UiBuilder::new().max_rect(body).id_salt(("compare", i)));
            let out = c.editors[i].show(&mut child, Id::new(("compare", i)), &mut c.texts[i], &look, &bands, None, hint);
            if out.changed {
                c.job.touch();
            }
            if out.scrolled && self.settings.sync_scroll {
                let (line, k) = c.editors[i].anchor();
                let line = c.diff.project(line, i == 0);
                let x = c.editors[i].offset().x;
                c.editors[1 - i].align(line, k, x);
            }
            action = out.action.or(action);
        }
        match action {
            Some(MenuAction::AddKeyword(v)) => self.start_keyword(&v),
            Some(MenuAction::Exclude(v)) => self.exclude(&v),
            None => {}
        }
        self.links(ui, t, mid);
    }

    /// Formes reliant les blocs, avec les flèches de recopie.
    fn links(&mut self, ui: &mut Ui, t: &Theme, mid: Rect) {
        let c = &mut self.compare;
        let Some(view) = c.editors[0].view else { return };
        let clip = Rect::from_x_y_ranges(mid.x_range(), view.top()..=view.bottom());
        let mut ui = ui.new_child(UiBuilder::new().max_rect(clip).id_salt("links"));
        ui.set_clip_rect(clip.intersect(ui.clip_rect()));
        let mut apply = None;
        for (i, b) in c.diff.blocks.iter().enumerate() {
            let y = |e: &Editor, r: &Range<usize>| {
                let (a, z) = (e.screen_y(r.start), e.screen_y(r.end));
                if r.is_empty() { (a - 1.0, a + 1.0) } else { (a, z) }
            };
            let (l, r) = (y(&c.editors[0], &b.left), y(&c.editors[1], &b.right));
            if l.1.max(r.1) < clip.top() || l.0.min(r.0) > clip.bottom() {
                continue;
            }
            const STEPS: u32 = 16;
            let mut m = Mesh::default();
            for s in 0..=STEPS {
                let k = s as f32 / STEPS as f32;
                let ease = k * k * (3.0 - 2.0 * k);
                let x = egui::lerp(mid.x_range(), k);
                m.colored_vertex(pos2(x, egui::lerp(l.0..=r.0, ease)), color(t, b.change));
                m.colored_vertex(pos2(x, egui::lerp(l.1..=r.1, ease)), color(t, b.change));
                if s > 0 {
                    let n = s * 2;
                    m.add_triangle(n - 2, n - 1, n);
                    m.add_triangle(n - 1, n, n + 1);
                }
            }
            ui.painter().add(Shape::mesh(m));
            if c.current == Some(i) {
                let bar = |x: f32, y: (f32, f32)| Rect::from_min_max(pos2(x, y.0), pos2(x + 2.0, y.1));
                ui.painter().rect_filled(bar(mid.left(), l), 0.0, t.accent);
                ui.painter().rect_filled(bar(mid.right() - 2.0, r), 0.0, t.accent);
            }
            // Tant que le calcul est en retard sur la saisie, recopier serait faux.
            if c.job.stale || c.job.running {
                continue;
            }
            let at = |x, y: f32| Rect::from_min_size(pos2(x, y), vec2(18.0, 18.0));
            if arrow(&mut ui, t, at(mid.left() + 5.0, l.0 + 1.0), i, "", icon::RIGHT, tr("Recopier vers la droite")) {
                apply = Some((i, true));
            }
            if arrow(&mut ui, t, at(mid.right() - 23.0, r.0 + 1.0), i, "d", icon::LEFT, tr("Recopier vers la gauche")) {
                apply = Some((i, false));
            }
        }
        if let Some((i, to_right)) = apply {
            let new = c.diff.apply(i, to_right, &c.texts[0], &c.texts[1]);
            c.texts[usize::from(to_right)] = new;
            c.job.touch();
        }
    }

    pub(super) fn compare_status(&mut self, ui: &mut Ui, t: &Theme) {
        let c = &mut self.compare;
        let n = c.diff.blocks.len();
        let empty = c.texts.iter().all(String::is_empty);
        let text = match (n, c.current) {
            _ if empty => tr("Aucun texte").to_owned(),
            (0, _) if c.job.stale || c.job.running => tr("Calcul…").into(),
            (0, _) => tr("Textes identiques").into(),
            (_, Some(i)) => format!("{} / {}", i + 1, count(n, "différence", "différences")),
            _ => count(n, "différence", "différences"),
        };
        if link(ui, t, &text, t.text).clicked() {
            c.step(1);
        }
        ui.add_enabled_ui(n > 0, |ui| {
            if bar_icon(ui, t, icon::UP, tr("Différence précédente (Maj+F7)"), false).clicked() {
                c.step(-1);
            }
            if bar_icon(ui, t, icon::DOWN, tr("Différence suivante (F7)"), false).clicked() {
                c.step(1);
            }
        });
        if bar_icon(ui, t, icon::SWAP, tr("Échanger gauche et droite"), false).clicked() {
            c.texts.swap(0, 1);
            c.names.swap(0, 1);
            c.current = None;
            c.job.touch();
        }
        ui.add_space(8.0);
        ui.label(egui::RichText::new(tr("Ignorer")).size(12.0).color(t.muted));
        let ig = &mut self.settings.ignore;
        let mut changed = false;
        for (on, label) in [(&mut ig.spaces, tr("espaces")), (&mut ig.case, tr("casse")), (&mut ig.times, tr("horodatages"))] {
            let r = if *on { pill(ui, label, (t.accent, t.accent_bg), true) } else { link(ui, t, label, t.muted) };
            if r.clicked() {
                *on = !*on;
                changed = true;
            }
        }
        if changed {
            c.job.touch();
        }
    }
}

/// Petit bouton posé sur un bloc ; vrai si cliqué.
fn arrow(ui: &mut Ui, t: &Theme, r: Rect, i: usize, salt: &str, glyph: &str, tip: &str) -> bool {
    super::widgets::icon_at(ui, t, r, ui.id().with((i, salt)), glyph, tip).clicked()
}
