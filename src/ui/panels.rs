//! Rail, panneaux de gauche (mots-clés, règles, correspondances, historique) et volet du bas.
use super::theme::{bold, icons, Theme, GAP, RADIUS};
use super::widgets::{elide, field, icon, icon_button, primary, row, section, segmented, small_icon, switch};
use super::{modals::Modal, panel_name, App, Panel, Tool, PANELS};
use crate::engine::{Keyword, Kind};
use crate::lang::{count, tr};
use crate::trf;
use crate::model::{now, HistoryItem};
use eframe::egui::{self, pos2, vec2, Align2, Color32, Context, CornerRadius, FontId, Frame, Id, Key, Margin, Rect, RichText, ScrollArea, Stroke, Ui, UiBuilder};

#[derive(Default)]
pub struct State {
    find: String,
    replace: String,
    /// Mot-clé en cours de modification.
    editing: Option<usize>,
    /// Donner le focus au champ « Remplacer par ».
    focus_replace: bool,
    search: String,
    /// Historique : échanges avec les outils d'IA plutôt que textes de l'espace.
    exchanges: bool,
}

impl State {
    pub fn begin_keyword(&mut self, find: String) {
        *self = Self { find, focus_replace: true, ..Default::default() };
    }
}

/// Zone des boutons à droite d'une ligne survolée.
fn actions(ui: &mut Ui, r: Rect, add: impl FnOnce(&mut Ui)) {
    let builder = UiBuilder::new().max_rect(r.shrink2(vec2(4.0, 0.0)));
    ui.scope_builder(builder, |ui| {
        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
            ui.spacing_mut().item_spacing.x = 1.0;
            add(ui);
        });
    });
}

/// Petit cercle plein ou vide servant d'interrupteur en tête de ligne.
fn dot(ui: &mut Ui, t: &Theme, r: Rect, on: bool, id: Id, label: &str) -> bool {
    let c = pos2(r.left() + 12.0, r.center().y);
    let resp = ui.interact(Rect::from_center_size(c, vec2(22.0, r.height())), id, egui::Sense::click());
    resp.widget_info(|| egui::WidgetInfo::selected(egui::WidgetType::Checkbox, true, on, label));
    let edge = Stroke::new(1.5_f32, if on { t.accent } else { t.number });
    ui.painter().circle(c, 5.0, if on { t.accent } else { Color32::TRANSPARENT }, edge);
    resp.on_hover_text(if on { tr("Désactiver") } else { tr("Activer") }).clicked()
}

fn mono(size: f32) -> FontId {
    FontId::monospace(size)
}

fn empty(ui: &mut Ui, t: &Theme, text: &str) {
    ui.add_space(8.0);
    ui.label(RichText::new(text).color(t.muted));
}

impl App {
    pub(super) fn side_panel(&mut self, ctx: &Context, t: &Theme) {
        let rail = Frame::new().fill(t.back).inner_margin(Margin::symmetric(6, 4));
        egui::SidePanel::left("rail").frame(rail).exact_width(40.0).resizable(false).show_separator_line(false).show(ctx, |ui| {
            ui.spacing_mut().item_spacing.y = 6.0;
            for (i, (p, glyph, _)) in PANELS.into_iter().enumerate() {
                let name = panel_name(p);
                if icon_button(ui, t, glyph, &format!("{name} (Alt+{})", i + 1), self.panel == Some(p)).clicked() {
                    self.toggle_panel(p);
                }
            }
        });
        let Some(panel) = self.panel else { return };
        let outer = Margin { right: GAP as i8, ..Margin::ZERO };
        let frame = Frame::new().fill(t.panel).corner_radius(CornerRadius::same(RADIUS)).inner_margin(10).outer_margin(outer);
        let side = egui::SidePanel::left("side").frame(frame).default_width(260.0).width_range(210.0..=460.0);
        side.show_separator_line(false).show(ctx, |ui| {
            ui.horizontal(|ui| {
                let name = panel_name(panel);
                ui.label(RichText::new(name).family(bold()).size(14.0));
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    if small_icon(ui, t, icon::CLOSE, tr("Fermer le panneau")).clicked() {
                        self.panel = None;
                    }
                });
            });
            self.panel_body(ui, t, panel);
        });
    }

    fn panel_body(&mut self, ui: &mut Ui, t: &Theme, panel: Panel) {
        ui.add_space(4.0);
        match panel {
            Panel::Keywords => self.keywords_panel(ui, t),
            Panel::Rules => self.rules_panel(ui, t),
            Panel::Mapping => self.mapping_panel(ui, t),
            Panel::History => self.history_panel(ui, t),
        }
    }

    fn keywords_panel(&mut self, ui: &mut Ui, t: &Theme) {
        let w = ui.available_width();
        let a = field(ui, &mut self.panels.find, tr("Mot à remplacer"), w - 16.0);
        let b = field(ui, &mut self.panels.replace, tr("Remplaçant, ex. CLIENT_01"), w - 16.0);
        if std::mem::take(&mut self.panels.focus_replace) {
            b.request_focus();
        }
        let enter = ui.input(|i| i.key_pressed(Key::Enter)) && (a.lost_focus() || b.lost_focus());
        ui.horizontal(|ui| {
            let editing = self.panels.editing;
            let ok = !self.panels.find.trim().is_empty();
            let click = ui.add_enabled_ui(ok, |ui| primary(ui, t, if editing.is_some() { tr("Modifier") } else { tr("Ajouter") }).clicked()).inner;
            if ok && (click || enter) {
                let find = std::mem::take(&mut self.panels.find).trim().to_owned();
                let replace = std::mem::take(&mut self.panels.replace).trim().to_owned();
                let known = self.workspaces[self.active].keywords.iter().position(|k| k.find == find);
                match editing.or(known) {
                    Some(i) => {
                        let k = &mut self.ws().keywords[i];
                        (k.find, k.replace) = (find, replace);
                        self.changed();
                    }
                    None => self.add_keyword(find, replace),
                }
                self.panels.editing = None;
                a.request_focus();
            }
            if editing.is_some() && ui.button(tr("Annuler")).clicked() {
                self.panels = State::default();
            }
        });
        ui.add_space(4.0);

        let mut changed = false;
        let options_height = 128.0;
        let list_height = (ui.available_height() - options_height).max(60.0);
        let n = self.workspaces[self.active].keywords.len();
        ScrollArea::vertical().id_salt("kw").auto_shrink(false).max_height(list_height).show_rows(ui, 26.0, n, |ui, range| {
            if n == 0 {
                empty(ui, t, tr("Les mots listés ici sont remplacés partout. Clic droit dans le texte pour en ajouter un."));
            }
            let mut op = None;
            for i in range {
                let k = self.workspaces[self.active].keywords[i].clone();
                let (r, resp) = row(ui, t, self.panels.editing == Some(i), 26.0);
                if dot(ui, t, r, k.on, resp.id.with("on"), &k.find) {
                    op = Some((i, "on"));
                }
                let hot = resp.contains_pointer();
                let right = r.right() - if hot { 84.0 } else { 6.0 };
                let mid = r.left() + 24.0 + (right - r.left() - 24.0) * 0.52;
                let dim = |c: Color32| if k.on { c } else { c.gamma_multiply(0.5) };
                elide(ui, Rect::from_min_max(pos2(r.left() + 24.0, r.top()), pos2(mid - 6.0, r.bottom())), &k.find, mono(12.0), dim(t.text));
                let shown = if k.replace.is_empty() { tr("(supprimé)") } else { &k.replace };
                elide(ui, Rect::from_min_max(pos2(mid, r.top()), pos2(right, r.bottom())), shown, mono(12.0), dim(t.keyword.0));
                if hot {
                    actions(ui, r, |ui| {
                        for (glyph, tip, what) in [(icon::TRASH, tr("Supprimer"), "del"), (icon::DOWN, tr("Descendre"), "down"), (icon::UP, tr("Monter"), "up")] {
                            if small_icon(ui, t, glyph, tip).clicked() {
                                op = Some((i, what));
                            }
                        }
                    });
                }
                if resp.clicked() && op.is_none() {
                    self.panels.editing = Some(i);
                    (self.panels.find, self.panels.replace) = (k.find, k.replace);
                }
            }
            if let Some((i, what)) = op {
                let list: &mut Vec<Keyword> = &mut self.ws().keywords;
                match what {
                    "on" => list[i].on = !list[i].on,
                    "del" => drop(list.remove(i)),
                    "up" if i > 0 => list.swap(i, i - 1),
                    "down" if i + 1 < list.len() => list.swap(i, i + 1),
                    _ => {}
                }
                if what != "on" {
                    self.panels.editing = None;
                }
                changed = true;
            }
        });
        let o = &mut self.workspaces[self.active].options;
        ui.separator();
        changed |= switch(ui, t, &mut o.keywords, tr("Remplacer les mots-clés"));
        ui.add_enabled_ui(o.keywords, |ui| {
            changed |= switch(ui, t, &mut o.ignore_case, tr("Ignorer la casse"));
            changed |= switch(ui, t, &mut o.whole_word, tr("Mots entiers seulement"));
        });
        if changed {
            self.changed();
        }
    }

    fn rules_panel(&mut self, ui: &mut Ui, t: &Theme) {
        let mut changed = false;
        let mut open = None;
        ScrollArea::vertical().id_salt("rules").auto_shrink(false).show(ui, |ui| {
            let w = &mut self.workspaces[self.active];
            section(ui, t, tr("Détections"));
            changed |= switch(ui, t, &mut w.options.detections, tr("Remplacer les éléments détectés"));
            ui.add_enabled_ui(w.options.detections, |ui| {
                changed |= switch(ui, t, &mut w.options.strict, tr("Strict : aussi les « à vérifier »"));
                for (i, d) in w.detectors.iter_mut().enumerate() {
                    let (r, resp) = row(ui, t, false, 26.0);
                    if dot(ui, t, r, d.on, resp.id.with("on"), d.label()) {
                        d.on = !d.on;
                        changed = true;
                    }
                    let mid = r.left() + r.width() * 0.6;
                    let ink = if d.on { t.text } else { t.muted };
                    elide(ui, Rect::from_min_max(pos2(r.left() + 24.0, r.top()), pos2(mid - 4.0, r.bottom())), d.label(), FontId::proportional(13.0), ink);
                    elide(ui, Rect::from_min_max(pos2(mid, r.top()), pos2(r.right() - 4.0, r.bottom())), &d.token, mono(11.0), t.detection.0);
                    if resp.on_hover_text(tr("Modifier")).clicked() {
                        open = Some(Modal::detector(Some(i), d));
                    }
                }
                if ui.button(tr("Nouveau motif…")).clicked() {
                    open = Some(Modal::new_detector());
                }
            });
            let o = &mut w.options;
            section(ui, t, tr("Adresses IP"));
            changed |= switch(ui, t, &mut o.ip, tr("Remplacer les IP"));
            ui.add_enabled_ui(o.ip, |ui| {
                changed |= switch(ui, t, &mut o.ip_private, tr("Privées et locales"));
                changed |= switch(ui, t, &mut o.ip_public, tr("Publiques"));
                changed |= switch(ui, t, &mut o.ip_special, tr("Loopback et multicast"));
                changed |= switch(ui, t, &mut o.ip_keep_host, tr("Garder le dernier octet (/24)"));
            });
            section(ui, t, tr("Sortie"));
            changed |= switch(ui, t, &mut o.note, tr("Ajouter une note en fin de texte"));
        });
        if open.is_some() {
            self.modal = open;
        }
        if changed {
            self.changed();
        }
    }

    fn mapping_panel(&mut self, ui: &mut Ui, t: &Theme) {
        let width = ui.available_width() - 16.0;
        field(ui, &mut self.panels.search, tr("Filtrer"), width);
        let m = &self.workspaces[self.active].mapping;
        let q = self.panels.search.to_lowercase();
        let mut list: Vec<(String, String, Color32)> = m.ips.entries().into_iter().map(|(a, b)| (a, b, t.ip.0)).collect();
        list.extend(m.tokens.entries().map(|(a, b)| (a.clone(), b.clone(), t.detection.0)));
        list.retain(|(a, b, _)| q.is_empty() || a.to_lowercase().contains(&q) || b.to_lowercase().contains(&q));
        let height = (ui.available_height() - 40.0).max(60.0);
        let mut copy = None;
        ScrollArea::vertical().id_salt("map").auto_shrink(false).max_height(height).show_rows(ui, 24.0, list.len(), |ui, range| {
            if list.is_empty() {
                empty(ui, t, tr("Aucune valeur remplacée pour l'instant."));
            }
            for (a, b, color) in &list[range] {
                let (r, resp) = row(ui, t, false, 24.0);
                let mid = r.center().x;
                elide(ui, Rect::from_min_max(pos2(r.left() + 6.0, r.top()), pos2(mid - 6.0, r.bottom())), a, mono(11.5), t.text);
                elide(ui, Rect::from_min_max(pos2(mid, r.top()), pos2(r.right() - 4.0, r.bottom())), b, mono(11.5), *color);
                if resp.on_hover_text(format!("{a}\n{b}\n{}", tr("Clic : copier l'original"))).clicked() {
                    copy = Some(a.clone());
                }
            }
        });
        if let Some(v) = copy {
            self.copy(&v, Some(tr("Valeur d'origine copiée")));
        }
        if ui.button(tr("Tout oublier…")).clicked() {
            self.modal = Some(Modal::ForgetMapping);
        }
    }

    /// Montre les échanges avec les outils d'IA (tests et captures).
    pub fn show_exchanges(&mut self) {
        (self.panel, self.panels.exchanges) = (Some(Panel::History), true);
    }

    fn history_panel(&mut self, ui: &mut Ui, t: &Theme) {
        segmented(ui, t, &mut self.panels.exchanges, &[(false, tr("Textes")), (true, tr("Échanges IA"))]);
        ui.add_space(4.0);
        if self.panels.exchanges {
            self.exchanges(ui, t);
        } else {
            self.texts_history(ui, t);
        }
    }

    /// Ce qui a transité par la passerelle, les hooks et les raccourcis.
    fn exchanges(&mut self, ui: &mut Ui, t: &Theme) {
        // Coffre fermé : ces textes contiennent les vraies valeurs.
        if self.store.is_locked() {
            empty(ui, t, tr("Coffre fermé : l'ouvrir pour voir les échanges."));
            return;
        }
        let list = self.journal.list();
        let n = list.len();
        // Sous la liste, le détail de l'échange ouvert.
        let open = list.iter().find(|e| self.viewing == Some(e.id) && !e.rows.is_empty());
        let details = open.map_or(0.0, |e| (e.rows.len() as f32 * 41.0 + 36.0).min(ui.available_height() * 0.45));
        let height = (ui.available_height() - 40.0 - details).max(60.0);
        let (mut view, mut del) = (None, None);
        ScrollArea::vertical().id_salt("exchanges").auto_shrink(false).max_height(height).show_rows(ui, 56.0, n, |ui, range| {
            if n == 0 {
                empty(ui, t, tr("Ce que les outils d'IA envoient et reçoivent à travers Caviar apparaît ici, avant et après. En mémoire seulement."));
            }
            for k in range {
                let e = &list[n - 1 - k]; // le plus récent d'abord
                let (r, resp) = row(ui, t, self.viewing == Some(e.id), 56.0);
                let line = |a: f32, b: f32| Rect::from_x_y_ranges(r.left() + 26.0..=r.right() - 28.0, r.top() + a..=r.top() + b);
                let (glyph, way, color) = match e.to_model {
                    true => (icon::RIGHT, tr("Vers le modèle"), t.detection.0),
                    false => (icon::LEFT, tr("Du modèle"), t.ip.0),
                };
                ui.painter().text(pos2(r.left() + 13.0, r.top() + 11.0), Align2::CENTER_CENTER, glyph, FontId::new(11.0, icons()), color);
                elide(ui, line(3.0, 19.0), &format!("{way} · {}", e.source), FontId::proportional(12.0), t.text);
                let changes = match e.to_model {
                    true => count(e.count, "remplacement", "remplacements"),
                    false => count(e.count, "restauration", "restaurations"),
                };
                elide(ui, line(19.0, 35.0), &format!("{} · {changes}", ago(e.at)), FontId::proportional(11.5), t.muted);
                elide(ui, line(35.0, 53.0), e.preview(), mono(11.5), t.muted);
                if resp.contains_pointer() {
                    actions(ui, r, |ui| {
                        if small_icon(ui, t, icon::TRASH, tr("Retirer")).clicked() {
                            del = Some(e.id);
                        }
                    });
                }
                if resp.on_hover_text(tr("Comparer avant et après")).clicked() && del.is_none() {
                    view = Some(e.clone());
                }
            }
        });
        if let Some(e) = open {
            section(ui, t, tr("Repéré par"));
            let height = (details - 36.0).max(41.0);
            ScrollArea::vertical().id_salt("found_by").auto_shrink(false).max_height(height).show_rows(ui, 38.0, e.rows.len(), |ui, range| {
                for x in &e.rows[range] {
                    let (r, resp) = row(ui, t, false, 38.0);
                    let line = |a: f32, b: f32| Rect::from_x_y_ranges(r.left() + 8.0..=r.right() - 8.0, r.top() + a..=r.top() + b);
                    let color = match x.kind {
                        Kind::Ip => t.ip.0,
                        Kind::Keyword => t.keyword.0,
                        Kind::Detection => t.detection.0,
                    };
                    let change = format!("{} → {}", x.before, x.after);
                    let by = if x.count > 1 { format!("{} · × {}", x.label, x.count) } else { x.label.clone() };
                    elide(ui, line(2.0, 19.0), &change, mono(11.5), t.text);
                    elide(ui, line(19.0, 36.0), &by, FontId::proportional(11.5), color);
                    resp.on_hover_text(format!("{change}\n{by}"));
                }
            });
        }
        if n > 0 && ui.button(tr("Vider l'historique")).clicked() {
            self.journal.clear();
        }
        if let Some(id) = del {
            self.journal.remove(id);
        }
        if let Some(e) = view {
            self.view_exchange(&e);
        }
    }

    fn texts_history(&mut self, ui: &mut Ui, t: &Theme) {
        let n = self.workspaces[self.active].history.len();
        let height = (ui.available_height() - 40.0).max(60.0);
        let (mut load, mut del): (Option<HistoryItem>, _) = (None, None);
        ScrollArea::vertical().id_salt("hist").auto_shrink(false).max_height(height).show_rows(ui, 40.0, n, |ui, range| {
            if n == 0 {
                empty(ui, t, tr("Les textes traités apparaissent ici. Ils restent en mémoire, sauf réglage contraire."));
            }
            for k in range {
                let i = n - 1 - k; // le plus récent d'abord
                let h = &self.workspaces[self.active].history[i];
                let (r, resp) = row(ui, t, false, 40.0);
                let kind = if h.forward { tr("Anonymisé") } else { tr("Restauré") };
                let head = format!("{kind} · {} · {}", ago(h.at), count(h.text.lines().count(), "ligne", "lignes"));
                let x = r.left() + 8.0..=r.right() - 28.0;
                elide(ui, Rect::from_x_y_ranges(x.clone(), r.top() + 3.0..=r.top() + 19.0), &head, FontId::proportional(11.5), t.muted);
                let first = h.text.lines().find(|l| !l.trim().is_empty()).unwrap_or("");
                elide(ui, Rect::from_x_y_ranges(x, r.top() + 19.0..=r.bottom() - 3.0), first, mono(11.5), t.text);
                if resp.contains_pointer() {
                    actions(ui, r, |ui| {
                        if small_icon(ui, t, icon::TRASH, tr("Retirer")).clicked() {
                            del = Some(i);
                        }
                    });
                }
                if resp.clicked() && del.is_none() {
                    load = Some(h.clone());
                }
            }
        });
        if n > 0 && ui.button(tr("Vider l'historique")).clicked() {
            self.ws().history.clear();
            self.touch_save();
        }
        if let Some(i) = del {
            self.ws().history.remove(i);
            self.touch_save();
        }
        if let Some(h) = load {
            self.set_text(if h.forward { super::Side::Left } else { super::Side::Right }, h.text, None);
        }
    }

    // ------------------------------------------------------------------ volet du bas

    pub(super) fn tool_window(&mut self, ctx: &Context, t: &Theme) {
        let Some(mut tool) = self.tool else { return };
        let g = GAP as i8;
        let outer = Margin { left: 0, right: g, top: g, bottom: 0 };
        let frame = Frame::new().fill(t.panel).corner_radius(CornerRadius::same(RADIUS)).inner_margin(10).outer_margin(outer);
        let p = egui::TopBottomPanel::bottom("tool").frame(frame).resizable(true).default_height(210.0).height_range(110.0..=520.0);
        p.show_separator_line(false).show(ctx, |ui| {
            ui.horizontal(|ui| {
                let review = trf!("À vérifier ({n})", n = self.suspects.len() + self.ai.proposals.len());
                if segmented(ui, t, &mut tool, &[(Tool::Replacements, tr("Remplacements")), (Tool::Review, &review)]) {
                    self.tool = Some(tool);
                }
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    if small_icon(ui, t, icon::CLOSE, tr("Fermer le volet")).clicked() {
                        self.tool = None;
                    }
                    if tool == Tool::Review {
                        if self.ai.running {
                            ui.add(egui::Spinner::new().size(13.0).color(t.muted));
                            ui.label(RichText::new(tr("Analyse par IA en cours…")).size(12.0).color(t.muted));
                        } else if self.ai_ready() {
                            let tip = tr("Chercher d'autres noms avec le modèle local (caviar-ia)");
                            if ui.small_button(tr("Analyse par IA")).on_hover_text(tip).clicked() {
                                self.start_ai(ui.ctx());
                            }
                        }
                        let n = self.ai.proposals.len();
                        if n > 1 && ui.small_button(trf!("Tout ajouter ({n})", n = n)).on_hover_text(tr("Ajouter toutes les propositions de l'IA aux mots-clés")).clicked() {
                            while !self.ai.proposals.is_empty() {
                                self.accept_proposal(0);
                            }
                        }
                    }
                });
            });
            match tool {
                Tool::Replacements => self.replacements(ui, t),
                Tool::Review => self.review(ui, t),
            }
        });
    }

    fn replacements(&mut self, ui: &mut Ui, t: &Theme) {
        let rows: Vec<_> = self.rows.iter().filter(|r| self.filter.is_none_or(|k| r.kind == k)).collect();
        if rows.is_empty() {
            empty(ui, t, tr("Aucun remplacement dans ce texte."));
        }
        ScrollArea::vertical().id_salt("rep").auto_shrink(false).show_rows(ui, 24.0, rows.len(), |ui, range| {
            for x in &rows[range] {
                let (r, _) = row(ui, t, false, 24.0);
                let col = |a: f32, b: f32| Rect::from_x_y_ranges(r.left() + 8.0 + r.width() * a..=r.left() + r.width() * b, r.y_range());
                let color = match x.kind {
                    Kind::Ip => t.ip.0,
                    Kind::Keyword => t.keyword.0,
                    Kind::Detection => t.detection.0,
                };
                elide(ui, col(0.0, 0.18), &x.label, FontId::proportional(12.0), t.muted);
                elide(ui, col(0.18, 0.54), &x.before, mono(12.0), t.text);
                elide(ui, col(0.54, 0.92), &x.after, mono(12.0), color);
                ui.painter().text(pos2(r.right() - 8.0, r.center().y), Align2::RIGHT_CENTER, format!("× {}", x.count), FontId::proportional(12.0), t.muted);
            }
        });
    }

    fn review(&mut self, ui: &mut Ui, t: &Theme) {
        let np = self.ai.proposals.len();
        if self.suspects.is_empty() && np == 0 {
            let text = if self.ai.running { tr("Analyse par IA en cours…") } else { tr("Rien de suspect : aucun élément resté en clair ne ressemble à un nom.") };
            empty(ui, t, text);
        }
        let (mut keyword, mut exclude, mut goto) = (None, None, None);
        let (mut accept, mut dismiss) = (None, None);
        ScrollArea::vertical().id_salt("review").auto_shrink(false).show_rows(ui, 28.0, np + self.suspects.len(), |ui, range| {
            // Propositions de l'IA d'abord, puis éléments repérés par motif.
            for i in range.start.min(np)..range.end.min(np) {
                let p = &self.ai.proposals[i];
                let (r, _) = row(ui, t, false, 28.0);
                let c = pos2(r.left() + 12.0, r.center().y);
                ui.painter().text(c, Align2::CENTER_CENTER, icon::IDEA, FontId::new(12.0, icons()), t.keyword.0);
                let col = |a: f32, b: f32| Rect::from_x_y_ranges(r.left() + a..=r.left() + b, r.y_range());
                elide(ui, col(26.0, 230.0), &p.find, mono(12.0), t.text);
                let kind = p.replace.trim_end_matches(|c: char| c.is_ascii_digit()).trim_end_matches('_');
                elide(ui, col(240.0, r.width() - 190.0), &trf!("proposé par l'IA : {kind}", kind = kind), FontId::proportional(11.5), t.muted);
                actions(ui, r, |ui| {
                    if ui.small_button(tr("Écarter")).on_hover_text(tr("Retirer de la liste")).clicked() {
                        dismiss = Some(i);
                    }
                    if ui.small_button(tr("Ajouter")).on_hover_text(tr("Ajouter aux mots-clés")).clicked() {
                        accept = Some(i);
                    }
                });
            }
            for s in &self.suspects[range.start.max(np) - np..range.end.max(np) - np] {
                let (r, resp) = row(ui, t, false, 28.0);
                let c = pos2(r.left() + 12.0, r.center().y);
                ui.painter().text(c, Align2::CENTER_CENTER, icon::WARN, FontId::new(12.0, icons()), t.warn);
                let col = |a: f32, b: f32| Rect::from_x_y_ranges(r.left() + a..=r.left() + b, r.y_range());
                let label = if s.count > 1 { format!("{}  × {}", s.value, s.count) } else { s.value.clone() };
                elide(ui, col(26.0, 230.0), &label, mono(12.0), t.text);
                elide(ui, col(240.0, r.width() - 190.0), &s.context, mono(11.5), t.muted);
                actions(ui, r, |ui| {
                    if ui.small_button(tr("Ignorer")).on_hover_text(tr("Ne jamais remplacer")).clicked() {
                        exclude = Some(s.value.clone());
                    }
                    if ui.small_button(tr("Mot-clé")).on_hover_text(tr("Ajouter à la liste")).clicked() {
                        keyword = Some(s.value.clone());
                    }
                });
                if resp.on_hover_text(tr("Aller à la ligne")).clicked() {
                    goto = Some(s.first);
                }
            }
        });
        if let Some(i) = accept {
            self.accept_proposal(i);
        } else if let Some(i) = dismiss {
            self.ai.proposals.remove(i);
        } else if let Some(v) = keyword {
            self.start_keyword(&v);
        } else if let Some(v) = exclude {
            self.exclude(&v);
        } else if let Some(byte) = goto {
            let right = &self.workspaces[self.active].right;
            let line = right.get(..byte).map_or(0, |s| s.matches('\n').count());
            for e in &mut self.editors {
                e.show_line(line);
            }
        }
    }
}

fn ago(at: u64) -> String {
    match now().saturating_sub(at) {
        s if s < 60 => tr("à l'instant").into(),
        s if s < 3600 => trf!("il y a {n} min", n = s / 60),
        s if s < 86_400 => trf!("il y a {n} h", n = s / 3600),
        s => trf!("il y a {n} j", n = s / 86_400),
    }
}
