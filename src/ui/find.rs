//! Recherche dans les deux volets du mode courant (Ctrl+F).
use super::theme::Theme;
use super::widgets::{bar_icon, icon, pill};
use super::{App, Mode, Side};
use crate::lang::tr;
use eframe::egui::{
    self,
    text::{CCursor, CCursorRange},
    text_edit::TextEditState,
    Context, Frame, Id, Key, Margin, Modifiers, RichText,
};
use fancy_regex::Regex;
use std::ops::Range;
use std::sync::Arc;

/// Au-delà, les résultats ne sont plus comptés.
const MAX_HITS: usize = 100_000;

#[derive(Default)]
pub(super) struct Find {
    query: String,
    case: bool,
    /// Résultats de chaque volet, en caractères.
    hits: [Arc<Vec<Range<usize>>>; 2],
    /// Résultat choisi, compté à travers les deux volets : gauche puis droite.
    current: usize,
    /// Empreinte de ce qui a été cherché.
    key: u64,
    /// Amener le résultat choisi à l'écran.
    jump: bool,
    /// Donner le clavier au champ, texte sélectionné.
    focus: bool,
}

fn field_id() -> Id {
    Id::new("find-field")
}

/// Positions, en caractères, de chaque occurrence sans recouvrement.
fn search(text: &str, query: &str, case: bool) -> Vec<Range<usize>> {
    if query.is_empty() {
        return vec![];
    }
    let pattern = format!("{}{}", if case { "" } else { "(?i)" }, fancy_regex::escape(query));
    let Ok(rx) = Regex::new(&pattern) else { return vec![] };
    let (mut byte, mut chars) = (0, 0);
    let mut at = |to: usize| {
        chars += text[byte..to].chars().count();
        byte = to;
        chars
    };
    rx.find_iter(text).map_while(Result::ok).take(MAX_HITS).map(|m| at(m.start())..at(m.end())).collect()
}

impl Find {
    fn total(&self) -> usize {
        self.hits[0].len() + self.hits[1].len()
    }

    /// Volet et rang dans ce volet du résultat choisi.
    fn located(&self) -> Option<(usize, usize)> {
        let left = self.hits[0].len();
        (self.current < self.total()).then(|| if self.current < left { (0, self.current) } else { (1, self.current - left) })
    }

    fn step(&mut self, forward: bool) {
        let n = self.total();
        if n > 0 {
            self.current = (self.current + if forward { 1 } else { n - 1 }) % n;
            self.jump = true;
        }
    }
}

impl App {
    /// Résultat choisi (à partir de 1) et nombre total ; `None` si la barre est fermée.
    pub fn search_status(&self) -> Option<(usize, usize)> {
        self.find.as_ref().map(|f| (f.located().map_or(0, |_| f.current + 1), f.total()))
    }

    /// Ouvre la barre avec une recherche, ou la ferme si elle est vide (captures).
    pub fn open_search(&mut self, query: &str) {
        self.find = (!query.is_empty()).then(|| Find { query: query.into(), ..Default::default() });
    }

    /// Avant les champs, pour qu'ils ne voient pas ces touches.
    pub(super) fn find_keys(&mut self, ctx: &Context) {
        let hit = |m: Modifiers, k: Key| ctx.input_mut(|i| i.consume_key(m, k));
        if hit(Modifiers::COMMAND, Key::F) {
            let editors = if self.mode == Mode::Compare { &self.compare.editors } else { &self.editors };
            let selected = editors.iter().map(|e| e.selection()).find(|s| !s.is_empty()).map(str::to_owned);
            let f = self.find.get_or_insert_with(Find::default);
            if let Some(s) = selected {
                f.query = s;
            }
            f.focus = true;
            return;
        }
        let Some(f) = &mut self.find else { return };
        let focused = ctx.memory(|m| m.focused());
        // Échap revient d'abord au curseur unique : l'éditeur garde alors le clavier.
        if focused.is_none_or(|id| id == field_id()) && hit(Modifiers::NONE, Key::Escape) {
            self.find = None;
        } else if focused == Some(field_id()) {
            if hit(Modifiers::SHIFT, Key::Enter) {
                f.step(false);
            } else if hit(Modifiers::NONE, Key::Enter) {
                f.step(true);
            }
        }
    }

    /// Barre de recherche, puis report des résultats dans les éditeurs.
    pub(super) fn find_bar(&mut self, ctx: &Context, t: &Theme) {
        let Some(mut f) = self.find.take() else {
            for e in self.editors.iter_mut().chain(&mut self.compare.editors) {
                e.set_found(Default::default(), None);
            }
            return;
        };
        let mut open = true;
        let frame = Frame::new().fill(t.back).inner_margin(Margin::symmetric(10, 3));
        egui::TopBottomPanel::bottom("find").frame(frame).show_separator_line(false).exact_height(32.0).show(ctx, |ui| {
            ui.horizontal_centered(|ui| {
                let field = egui::TextEdit::singleline(&mut f.query)
                    .id(field_id())
                    .hint_text(tr("Rechercher…"))
                    .desired_width(260.0)
                    .margin(egui::vec2(8.0, 4.0));
                let resp = ui.add(field);
                if std::mem::take(&mut f.focus) {
                    resp.request_focus();
                    let mut s = TextEditState::load(ui.ctx(), field_id()).unwrap_or_default();
                    let end = CCursor::new(f.query.chars().count());
                    s.cursor.set_char_range(Some(CCursorRange::two(CCursor::new(0), end)));
                    s.store(ui.ctx(), field_id());
                }
                let case = if f.case { pill(ui, "Aa", (t.accent, t.accent_bg), true) } else { pill(ui, "Aa", (t.muted, t.back), false) };
                if case.on_hover_text(tr("Respecter la casse")).clicked() {
                    f.case = !f.case;
                }

                self.find_update(&mut f);
                let n = f.total();
                if bar_icon(ui, t, icon::UP, tr("Résultat précédent (Maj+Entrée)"), false).clicked() {
                    f.step(false);
                }
                if bar_icon(ui, t, icon::DOWN, tr("Résultat suivant (Entrée)"), false).clicked() {
                    f.step(true);
                }
                if bar_icon(ui, t, icon::CLOSE, tr("Fermer la recherche (Échap)"), false).clicked() {
                    open = false;
                }
                let status = match f.located() {
                    _ if f.query.is_empty() => String::new(),
                    None => tr("Aucun résultat").to_owned(),
                    Some((side, _)) => {
                        let names = match self.mode {
                            Mode::Anonymize => [tr("Original"), tr("Anonymisé")],
                            Mode::Compare => [tr("Gauche"), tr("Droite")],
                        };
                        let more = if f.hits.iter().any(|h| h.len() == MAX_HITS) { "+" } else { "" };
                        format!("{} / {n}{more} · {}", f.current + 1, names[side])
                    }
                };
                let color = if n == 0 { t.warn } else { t.text };
                ui.label(RichText::new(status).size(12.0).color(color));
            });
        });

        let located = f.located();
        let jump = std::mem::take(&mut f.jump);
        let editors = if self.mode == Mode::Compare { &mut self.compare.editors } else { &mut self.editors };
        for (i, e) in editors.iter_mut().enumerate() {
            let current = located.filter(|l| l.0 == i).map(|l| l.1);
            e.set_found(f.hits[i].clone(), current);
            if let (true, Some(c)) = (jump, current) {
                e.show_char(f.hits[i][c].start);
                ctx.request_repaint();
            }
        }
        self.find = open.then_some(f);
    }

    fn find_update(&self, f: &mut Find) {
        let texts = [self.text(Side::Left), self.text(Side::Right)];
        let searched = egui::util::hash((&f.query, f.case, self.mode == Mode::Compare));
        let key = egui::util::hash((searched, texts));
        if key == f.key {
            return;
        }
        let previous = f.hits[0].len() + f.hits[1].len();
        f.hits = texts.map(|text| Arc::new(search(text, &f.query, f.case)));
        f.key = key;
        // Nouvelle recherche : au premier résultat. Texte modifié : on reste en place.
        if previous == 0 {
            f.current = 0;
            f.jump = true;
        } else {
            f.current = f.current.min(f.total().saturating_sub(1));
        }
    }
}

#[cfg(test)]
mod tests {
    use super::search;

    #[test]
    fn finds_in_characters_with_or_without_case() {
        assert_eq!(search("é Été ÉTÉ été", "été", false), vec![2..5, 6..9, 10..13]);
        assert_eq!(search("é Été ÉTÉ été", "été", true), vec![10..13]);
        assert_eq!(search("a.b axb", "a.b", false), vec![0..3]);
        assert_eq!(search("aaaa", "aa", false), vec![0..2, 2..4]);
        assert!(search("abc", "", false).is_empty());
    }
}
