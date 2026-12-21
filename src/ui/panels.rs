//! Rail, panneaux de gauche (mots-clés, règles, correspondances, historique) et volet du bas.
use super::theme::{bold, icons, Theme};
use super::widgets::{elide, field, icon, icon_button, primary, row, section, segmented, small_icon, switch};
use super::{modals::Modal, App, Panel, Tool, PANELS};
use crate::engine::{Keyword, Kind};
use crate::model::{now, HistoryItem, Style};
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
    resp.on_hover_text(if on { "Désactiver" } else { "Activer" }).clicked()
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
        if t.style == Style::Zen {
            // Aucune navigation visible : le panneau flotte au-dessus du texte.
            let Some(panel) = self.panel else { return };
            let h = ctx.content_rect().height() - 100.0;
            egui::Area::new(Id::new("zen")).fixed_pos(pos2(12.0, 44.0)).order(egui::Order::Middle).show(ctx, |ui| {
                Frame::popup(ui.style()).fill(t.panel).inner_margin(10).show(ui, |ui| {
                    ui.set_width(290.0);
                    ui.set_height(h);
                    let mut p = panel;
                    let items = PANELS.map(|(p, _, name, _)| (p, if name.len() > 12 { "Valeurs" } else { name }));
                    ui.horizontal(|ui| {
                        if segmented(ui, t, &mut p, &items) {
                            (self.panel, self.last_panel) = (Some(p), p);
                        }
                    });
                    self.panel_body(ui, t, p);
                });
            });
            return;
        }
        let rail = Frame::new().fill(t.back).inner_margin(Margin::symmetric(6, 4));
        egui::SidePanel::left("rail").frame(rail).exact_width(40.0).resizable(false).show_separator_line(t.style == Style::Plat).show(ctx, |ui| {
            ui.spacing_mut().item_spacing.y = 6.0;
            for (i, (p, glyph, name, _)) in PANELS.into_iter().enumerate() {
                if icon_button(ui, t, glyph, &format!("{name} (Alt+{})", i + 1), self.panel == Some(p)).clicked() {
                    self.toggle_panel(p);
                }
            }
        });
        let Some(panel) = self.panel else { return };
        let outer = Margin { right: t.gap as i8, ..Margin::ZERO };
        let frame = Frame::new().fill(t.panel).corner_radius(CornerRadius::same(t.radius)).inner_margin(10).outer_margin(outer);
        let side = egui::SidePanel::left("side").frame(frame).default_width(260.0).width_range(210.0..=460.0);
        side.show_separator_line(t.style == Style::Plat).show(ctx, |ui| {
            ui.horizontal(|ui| {
                let name = PANELS.iter().find(|p| p.0 == panel).unwrap().2;
                ui.label(RichText::new(name).family(bold()).size(14.0));
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    if small_icon(ui, t, icon::CLOSE, "Fermer le panneau").clicked() {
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
        let a = field(ui, &mut self.panels.find, "Mot à remplacer", w - 16.0);
        let b = field(ui, &mut self.panels.replace, "Remplaçant, ex. CLIENT_01", w - 16.0);
        if std::mem::take(&mut self.panels.focus_replace) {
            b.request_focus();
        }
        let enter = ui.input(|i| i.key_pressed(Key::Enter)) && (a.lost_focus() || b.lost_focus());
        ui.horizontal(|ui| {
            let editing = self.panels.editing;
            let ok = !self.panels.find.trim().is_empty();
            let click = ui.add_enabled_ui(ok, |ui| primary(ui, t, if editing.is_some() { "Modifier" } else { "Ajouter" }).clicked()).inner;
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
            if editing.is_some() && ui.button("Annuler").clicked() {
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
                empty(ui, t, "Les mots listés ici sont remplacés partout. Clic droit dans le texte pour en ajouter un.");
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
                let shown = if k.replace.is_empty() { "(supprimé)" } else { &k.replace };
                elide(ui, Rect::from_min_max(pos2(mid, r.top()), pos2(right, r.bottom())), shown, mono(12.0), dim(t.keyword.0));
                if hot {
                    actions(ui, r, |ui| {
                        for (glyph, tip, what) in [(icon::TRASH, "Supprimer", "del"), (icon::DOWN, "Descendre", "down"), (icon::UP, "Monter", "up")] {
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
        changed |= switch(ui, t, &mut o.keywords, "Remplacer les mots-clés");
        ui.add_enabled_ui(o.keywords, |ui| {
            changed |= switch(ui, t, &mut o.ignore_case, "Ignorer la casse");
            changed |= switch(ui, t, &mut o.whole_word, "Mots entiers seulement");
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
            section(ui, t, "Détections");
            changed |= switch(ui, t, &mut w.options.detections, "Remplacer les éléments détectés");
            ui.add_enabled_ui(w.options.detections, |ui| {
                changed |= switch(ui, t, &mut w.options.strict, "Strict : aussi les « à vérifier »");
                for (i, d) in w.detectors.iter_mut().enumerate() {
                    let (r, resp) = row(ui, t, false, 26.0);
                    if dot(ui, t, r, d.on, resp.id.with("on"), &d.name) {
                        d.on = !d.on;
                        changed = true;
                    }
                    let mid = r.left() + r.width() * 0.6;
                    let ink = if d.on { t.text } else { t.muted };
                    elide(ui, Rect::from_min_max(pos2(r.left() + 24.0, r.top()), pos2(mid - 4.0, r.bottom())), &d.name, FontId::proportional(13.0), ink);
                    elide(ui, Rect::from_min_max(pos2(mid, r.top()), pos2(r.right() - 4.0, r.bottom())), &d.token, mono(11.0), t.detection.0);
                    if resp.on_hover_text("Modifier").clicked() {
                        open = Some(Modal::detector(Some(i), d));
                    }
                }
                if ui.button("Nouveau motif…").clicked() {
                    open = Some(Modal::new_detector());
                }
            });
            let o = &mut w.options;
            section(ui, t, "Adresses IP");
            changed |= switch(ui, t, &mut o.ip, "Remplacer les IP");
            ui.add_enabled_ui(o.ip, |ui| {
                changed |= switch(ui, t, &mut o.ip_private, "Privées et locales");
                changed |= switch(ui, t, &mut o.ip_public, "Publiques");
                changed |= switch(ui, t, &mut o.ip_special, "Loopback et multicast");
                changed |= switch(ui, t, &mut o.ip_keep_host, "Garder le dernier octet (/24)");
            });
            section(ui, t, "Sortie");
            changed |= switch(ui, t, &mut o.note, "Ajouter une note en fin de texte");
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
        field(ui, &mut self.panels.search, "Filtrer", width);
        let m = &self.workspaces[self.active].mapping;
        let q = self.panels.search.to_lowercase();
        let mut list: Vec<(String, String, Color32)> = m.ips.entries().into_iter().map(|(a, b)| (a, b, t.ip.0)).collect();
        list.extend(m.tokens.entries().map(|(a, b)| (a.clone(), b.clone(), t.detection.0)));
        list.retain(|(a, b, _)| q.is_empty() || a.to_lowercase().contains(&q) || b.to_lowercase().contains(&q));
        let height = (ui.available_height() - 40.0).max(60.0);
        let mut copy = None;
        ScrollArea::vertical().id_salt("map").auto_shrink(false).max_height(height).show_rows(ui, 24.0, list.len(), |ui, range| {
            if list.is_empty() {
                empty(ui, t, "Aucune valeur remplacée pour l'instant.");
            }
            for (a, b, color) in &list[range] {
                let (r, resp) = row(ui, t, false, 24.0);
                let mid = r.center().x;
                elide(ui, Rect::from_min_max(pos2(r.left() + 6.0, r.top()), pos2(mid - 6.0, r.bottom())), a, mono(11.5), t.text);
                elide(ui, Rect::from_min_max(pos2(mid, r.top()), pos2(r.right() - 4.0, r.bottom())), b, mono(11.5), *color);
                if resp.on_hover_text(format!("{a}\n{b}\nClic : copier l'original")).clicked() {
                    copy = Some(a.clone());
                }
            }
        });
        if let Some(v) = copy {
            self.copy(&v, Some("Valeur d'origine copiée"));
        }
        if ui.button("Tout oublier…").clicked() {
            self.modal = Some(Modal::ForgetMapping);
        }
    }

    fn history_panel(&mut self, ui: &mut Ui, t: &Theme) {
        let n = self.workspaces[self.active].history.len();
        let height = (ui.available_height() - 40.0).max(60.0);
        let (mut load, mut del): (Option<HistoryItem>, _) = (None, None);
        ScrollArea::vertical().id_salt("hist").auto_shrink(false).max_height(height).show_rows(ui, 40.0, n, |ui, range| {
            if n == 0 {
                empty(ui, t, "Les textes traités apparaissent ici. Ils restent en mémoire, sauf réglage contraire.");
            }
            for k in range {
                let i = n - 1 - k; // le plus récent d'abord
                let h = &self.workspaces[self.active].history[i];
                let (r, resp) = row(ui, t, false, 40.0);
                let kind = if h.forward { "Anonymisé" } else { "Restauré" };
                let head = format!("{kind} · {} · {} lignes", ago(h.at), h.text.lines().count());
                let x = r.left() + 8.0..=r.right() - 28.0;
                elide(ui, Rect::from_x_y_ranges(x.clone(), r.top() + 3.0..=r.top() + 19.0), &head, FontId::proportional(11.5), t.muted);
                let first = h.text.lines().find(|l| !l.trim().is_empty()).unwrap_or("");
                elide(ui, Rect::from_x_y_ranges(x, r.top() + 19.0..=r.bottom() - 3.0), first, mono(11.5), t.text);
                if resp.contains_pointer() {
                    actions(ui, r, |ui| {
                        if small_icon(ui, t, icon::TRASH, "Retirer").clicked() {
                            del = Some(i);
                        }
                    });
                }
                if resp.clicked() && del.is_none() {
                    load = Some(h.clone());
                }
            }
        });
        if n > 0 && ui.button("Vider l'historique").clicked() {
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
        let g = t.gap as i8;
        let outer = Margin { left: 0, right: g, top: g, bottom: 0 };
        let frame = Frame::new().fill(t.panel).corner_radius(CornerRadius::same(t.radius)).inner_margin(10).outer_margin(outer);
        let p = egui::TopBottomPanel::bottom("tool").frame(frame).resizable(true).default_height(210.0).height_range(110.0..=520.0);
        p.show_separator_line(t.style != Style::Ilots).show(ctx, |ui| {
            ui.horizontal(|ui| {
                let review = format!("À vérifier ({})", self.suspects.len());
                if segmented(ui, t, &mut tool, &[(Tool::Replacements, "Remplacements"), (Tool::Review, &review)]) {
                    self.tool = Some(tool);
                }
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    if small_icon(ui, t, icon::CLOSE, "Fermer le volet").clicked() {
                        self.tool = None;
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
            empty(ui, t, "Aucun remplacement dans ce texte.");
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
        if self.suspects.is_empty() {
            empty(ui, t, "Rien de suspect : aucun élément resté en clair ne ressemble à un nom.");
        }
        let (mut keyword, mut exclude, mut goto) = (None, None, None);
        ScrollArea::vertical().id_salt("review").auto_shrink(false).show_rows(ui, 28.0, self.suspects.len(), |ui, range| {
            for s in &self.suspects[range] {
                let (r, resp) = row(ui, t, false, 28.0);
                let c = pos2(r.left() + 12.0, r.center().y);
                ui.painter().text(c, Align2::CENTER_CENTER, icon::WARN, FontId::new(12.0, icons()), t.warn);
                let col = |a: f32, b: f32| Rect::from_x_y_ranges(r.left() + a..=r.left() + b, r.y_range());
                let label = if s.count > 1 { format!("{}  × {}", s.value, s.count) } else { s.value.clone() };
                elide(ui, col(26.0, 230.0), &label, mono(12.0), t.text);
                elide(ui, col(240.0, r.width() - 190.0), &s.context, mono(11.5), t.muted);
                actions(ui, r, |ui| {
                    if ui.small_button("Ignorer").on_hover_text("Ne jamais remplacer").clicked() {
                        exclude = Some(s.value.clone());
                    }
                    if ui.small_button("Mot-clé").on_hover_text("Ajouter à la liste").clicked() {
                        keyword = Some(s.value.clone());
                    }
                });
                if resp.on_hover_text("Aller à la ligne").clicked() {
                    goto = Some(s.first);
                }
            }
        });
        if let Some(v) = keyword {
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
        s if s < 60 => "à l'instant".into(),
        s if s < 3600 => format!("il y a {} min", s / 60),
        s if s < 86_400 => format!("il y a {} h", s / 3600),
        s => format!("il y a {} j", s / 86_400),
    }
}
