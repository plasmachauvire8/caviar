//! Fenêtres modales : coffre, réglages, espaces, motifs.
use super::theme::{bold, Theme};
use super::widgets::{field, icon, primary, section, segmented, small_icon, switch};
use super::App;
use crate::engine::detectors::{self, Detector};
use crate::engine::validate::Check;
use crate::model::{now, Protection, Style, Tone, Workspace};
use eframe::egui::{self, Context, Id, Key, RichText, ScrollArea, TextEdit, Ui};
use zeroize::Zeroize;

#[derive(Clone, Copy, PartialEq)]
pub enum Naming {
    New,
    Duplicate,
    Rename,
}

pub enum Modal {
    Unlock { pin: String, error: String },
    NewPin { pin: String, again: String, error: String },
    Settings,
    Name { kind: Naming, text: String },
    DeleteWorkspace,
    ForgetMapping,
    Detector { index: Option<usize>, name: String, pattern: String, token: String, sample: String, builtin: bool },
}

impl Modal {
    pub fn unlock() -> Self {
        Self::Unlock { pin: String::new(), error: String::new() }
    }
    pub fn new_pin() -> Self {
        Self::NewPin { pin: String::new(), again: String::new(), error: String::new() }
    }
    pub fn name(kind: Naming, text: &str) -> Self {
        Self::Name { kind, text: text.into() }
    }
    pub fn new_detector() -> Self {
        Self::Detector { index: None, name: String::new(), pattern: String::new(), token: String::new(), sample: String::new(), builtin: false }
    }
    pub fn detector(index: Option<usize>, d: &Detector) -> Self {
        Self::Detector {
            index,
            name: d.name.clone(),
            pattern: d.pattern.clone(),
            token: d.token.clone(),
            sample: String::new(),
            builtin: d.builtin,
        }
    }
}

enum Next {
    Stay,
    Close,
    Open(Modal),
}

fn title(ui: &mut Ui, text: &str) {
    ui.label(RichText::new(text).family(bold()).size(15.0));
    ui.add_space(6.0);
}

fn secret(ui: &mut Ui, text: &mut String, hint: &str, first: bool) -> bool {
    let r = ui.add(TextEdit::singleline(text).password(true).hint_text(hint).desired_width(f32::INFINITY).margin(egui::vec2(8.0, 6.0)));
    if first && ui.memory(|m| m.focused().is_none()) {
        r.request_focus();
    }
    r.lost_focus() && ui.input(|i| i.key_pressed(Key::Enter))
}

/// Boutons alignés à droite : (confirmé, annulé).
fn buttons(ui: &mut Ui, t: &Theme, ok: &str, enabled: bool, cancel: &str) -> (bool, bool) {
    ui.add_space(8.0);
    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
        let a = ui.add_enabled_ui(enabled, |ui| primary(ui, t, ok).clicked()).inner;
        (a, ui.button(cancel).clicked())
    })
    .inner
}

impl App {
    pub(super) fn show_modal(&mut self, ctx: &Context, t: &Theme) {
        let Some(mut modal) = self.modal.take() else { return };
        let width = match modal {
            Modal::Settings => 540.0,
            Modal::Detector { .. } => 520.0,
            _ => 340.0,
        };
        let frame = egui::Frame::popup(&ctx.style()).fill(t.panel).inner_margin(18).corner_radius(12);
        let resp = egui::Modal::new(Id::new("modal")).frame(frame).show(ctx, |ui| {
            ui.set_width(width);
            self.modal_body(ui, t, &mut modal)
        });
        let next = if resp.should_close() && matches!(resp.inner, Next::Stay) { Next::Close } else { resp.inner };
        if !matches!(next, Next::Stay) {
            // Les PIN saisis ne restent pas en mémoire.
            if let Modal::Unlock { pin, .. } = &mut modal {
                pin.zeroize();
            }
            if let Modal::NewPin { pin, again, .. } = &mut modal {
                pin.zeroize();
                again.zeroize();
            }
        }
        match next {
            Next::Stay => self.modal = Some(modal),
            Next::Open(m) => self.modal = Some(m),
            Next::Close => {}
        }
    }

    fn modal_body(&mut self, ui: &mut Ui, t: &Theme, modal: &mut Modal) -> Next {
        match modal {
            Modal::Unlock { pin, error } => {
                title(ui, "Ouvrir le coffre");
                let enter = secret(ui, pin, "PIN", true);
                if !error.is_empty() {
                    ui.label(RichText::new(&*error).color(t.warn));
                }
                let (ok, cancel) = buttons(ui, t, "Ouvrir", !pin.is_empty(), "Continuer sans");
                if cancel {
                    self.notify("Coffre fermé : cette session ne sera pas enregistrée", false);
                    return Next::Close;
                }
                if (ok || enter) && !pin.is_empty() {
                    match self.store.unlock(pin, &mut self.settings) {
                        Ok((mut list, active)) => {
                            // Le texte déjà saisi suit dans l'espace ouvert.
                            let old = &self.workspaces[self.active];
                            let w = &mut list[active];
                            (w.left, w.right, w.from_left) = (old.left.clone(), old.right.clone(), old.from_left);
                            w.keywords.extend(old.keywords.iter().filter(|k| !w.keywords.contains(k)).cloned().collect::<Vec<_>>());
                            self.workspaces = list;
                            self.activate(active);
                            return Next::Close;
                        }
                        Err(e) => {
                            *error = e;
                            pin.zeroize();
                        }
                    }
                }
            }
            Modal::NewPin { pin, again, error } => {
                title(ui, "Définir le PIN du coffre");
                ui.label(RichText::new("Le PIN chiffre mots-clés, espaces et exclusions. Il n'est pas récupérable.").color(t.muted));
                ui.add_space(4.0);
                secret(ui, pin, "PIN, 4 caractères au moins", true);
                let enter = secret(ui, again, "Répéter le PIN", false);
                if !error.is_empty() {
                    ui.label(RichText::new(&*error).color(t.warn));
                }
                let (ok, cancel) = buttons(ui, t, "Chiffrer et enregistrer", !pin.is_empty(), "Annuler");
                if cancel {
                    return Next::Close;
                }
                if ok || enter {
                    if pin.chars().count() < 4 {
                        *error = "4 caractères au moins.".into();
                    } else if pin != again {
                        *error = "Les deux saisies diffèrent.".into();
                    } else {
                        match self.store.set_pin(pin) {
                            Ok(()) => {
                                self.notify("Données chiffrées et enregistrées", false);
                                self.save();
                                return Next::Close;
                            }
                            Err(e) => *error = e,
                        }
                    }
                }
            }
            Modal::Name { kind, text } => {
                title(ui, ["Nouvel espace", "Dupliquer l'espace", "Renommer l'espace"][*kind as usize]);
                let r = field(ui, text, "Nom, ex. Client A", ui.available_width() - 16.0);
                if ui.memory(|m| m.focused().is_none()) {
                    r.request_focus();
                }
                let enter = r.lost_focus() && ui.input(|i| i.key_pressed(Key::Enter));
                let ready = !text.trim().is_empty();
                let (ok, cancel) = buttons(ui, t, "Valider", ready, "Annuler");
                if ready && (ok || enter) {
                    let name = text.trim();
                    match kind {
                        Naming::Rename => {
                            self.ws().name = name.into();
                            self.touch_save();
                        }
                        Naming::New => self.workspaces.push(Workspace::new(name)),
                        Naming::Duplicate => self.workspaces.push(self.workspaces[self.active].duplicate(name)),
                    }
                    if *kind != Naming::Rename {
                        self.activate(self.workspaces.len() - 1);
                    }
                    return Next::Close;
                }
                if cancel {
                    return Next::Close;
                }
            }
            Modal::DeleteWorkspace => {
                let name = self.workspaces[self.active].name.clone();
                title(ui, &format!("Supprimer « {name} » ?"));
                ui.label("Ses mots-clés, motifs, correspondances et son historique seront perdus.");
                let (ok, cancel) = buttons(ui, t, "Supprimer", self.workspaces.len() > 1, "Annuler");
                if ok {
                    self.history_due = None;
                    self.workspaces.remove(self.active);
                    self.activate(self.active.min(self.workspaces.len() - 1));
                }
                if ok || cancel {
                    return Next::Close;
                }
            }
            Modal::ForgetMapping => {
                title(ui, "Oublier les correspondances ?");
                ui.label("Les textes déjà anonymisés avec ces valeurs ne pourront plus être restaurés.");
                let (ok, cancel) = buttons(ui, t, "Oublier", true, "Annuler");
                if ok {
                    let w = self.ws();
                    w.mapping.clear();
                    w.from_left = true; // restaurer sans correspondances effacerait l'original
                    self.changed();
                }
                if ok || cancel {
                    return Next::Close;
                }
            }
            Modal::Detector { index, name, pattern, token, sample, builtin } => {
                title(ui, if index.is_some() { "Modifier le motif" } else { "Nouveau motif" });
                let w = ui.available_width() - 16.0;
                ui.add_enabled_ui(!*builtin, |ui| {
                    field(ui, name, "Nom, ex. Numéro de contrat", w);
                    ui.add(
                        TextEdit::multiline(pattern)
                            .font(egui::TextStyle::Monospace)
                            .hint_text(r"Expression régulière, ex. CTR-(?P<v>\d+)")
                            .desired_rows(3)
                            .desired_width(w)
                            .margin(egui::vec2(8.0, 6.0)),
                    );
                });
                field(ui, token, "Remplaçant, ex. CONTRAT_{n}", w);
                let hint = "{n} est remplacé par un numéro. Le groupe (?P<v>…) limite la partie remplacée.";
                ui.label(RichText::new(hint).color(t.muted).size(12.0));
                field(ui, sample, "Texte d'essai", w);
                let rx = if pattern.trim().is_empty() { Err(String::new()) } else { detectors::compile(pattern) };
                match &rx {
                    Err(e) if !e.is_empty() => {
                        ui.label(RichText::new(format!("Motif invalide : {e}")).color(t.warn));
                    }
                    Ok(rx) if !sample.is_empty() => {
                        let found: Vec<&str> =
                            rx.captures_iter(sample).flatten().map(|c| &sample[detectors::value_range(rx, &c)]).collect();
                        let msg = if found.is_empty() { "Rien trouvé".into() } else { format!("Trouvé : {}", found.join(", ")) };
                        ui.label(RichText::new(msg).color(t.muted));
                    }
                    _ => {}
                }
                // Un motif qui accepte le vide ne remplacerait rien d'utile.
                let ready = rx.as_ref().is_ok_and(|r| !r.is_match("").unwrap_or(true)) && !name.trim().is_empty();
                let mut remove = false;
                if let (Some(_), false) = (&index, *builtin) {
                    remove = ui.button(RichText::new("Supprimer ce motif").color(t.warn)).clicked();
                }
                let (ok, cancel) = buttons(ui, t, "Valider", ready, "Annuler");
                if ok {
                    let d = Detector {
                        id: format!("perso-{}-{}", now(), self.workspaces[self.active].detectors.len()),
                        name: name.trim().into(),
                        pattern: pattern.trim().into(),
                        token: token.trim().into(),
                        check: Check::None,
                        on: true,
                        builtin: false,
                    };
                    let list = &mut self.ws().detectors;
                    match index {
                        Some(i) => {
                            list[*i].token = d.token;
                            if !*builtin {
                                (list[*i].name, list[*i].pattern) = (d.name, d.pattern);
                            }
                        }
                        None => list.push(d),
                    }
                } else if remove {
                    let i = index.unwrap();
                    self.ws().detectors.remove(i);
                }
                if ok || remove {
                    self.changed();
                }
                if ok || remove || cancel {
                    return Next::Close;
                }
            }
            Modal::Settings => return self.settings_modal(ui, t),
        }
        Next::Stay
    }

    fn settings_modal(&mut self, ui: &mut Ui, t: &Theme) -> Next {
        let mut next = Next::Stay;
        ui.horizontal(|ui| {
            ui.label(RichText::new("Réglages").family(bold()).size(15.0));
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                if small_icon(ui, t, icon::CLOSE, "Fermer").clicked() {
                    next = Next::Close;
                }
            });
        });
        let height = (ui.ctx().content_rect().height() - 160.0).min(560.0);
        ScrollArea::vertical().max_height(height).min_scrolled_height(height).show(ui, |ui| {
            ui.set_width(ui.available_width() - 10.0);
            let s = &mut self.settings;
            section(ui, t, "Apparence");
            ui.horizontal(|ui| {
                segmented(ui, t, &mut s.style, &[(Style::Ilots, "Îlots"), (Style::Plat, "Plat"), (Style::Zen, "Zen")]);
                segmented(ui, t, &mut s.tone, &[(Tone::Systeme, "Système"), (Tone::Clair, "Clair"), (Tone::Sombre, "Sombre")]);
            });
            if s.style == Style::Zen {
                ui.label(RichText::new("Zen masque la navigation : Ctrl+K affiche les panneaux.").color(t.muted).size(12.0));
            }
            ui.horizontal(|ui| {
                ui.label("Taille du texte");
                ui.add(egui::Slider::new(&mut s.font_size, 9.0..=22.0).step_by(1.0).fixed_decimals(0));
            });
            switch(ui, t, &mut s.highlight, "Surligner les remplacements");
            switch(ui, t, &mut s.line_numbers, "Numéros de ligne");
            switch(ui, t, &mut s.wrap, "Retour à la ligne automatique");

            section(ui, t, "Comportement");
            if switch(ui, t, &mut s.live, "Mise à jour pendant la saisie") {
                self.job.touch();
            }
            switch(ui, t, &mut s.auto_copy, "Copier le résultat automatiquement");
            switch(ui, t, &mut s.sync_scroll, "Défilement synchronisé");
            switch(ui, t, &mut s.clear_clipboard, "Vider le presse-papiers après un délai");
            if s.clear_clipboard {
                ui.add(egui::Slider::new(&mut s.clear_delay, 5..=300).suffix(" s").logarithmic(true));
            }

            section(ui, t, "Ne jamais remplacer");
            let mut text = s.exclusions.join("\n");
            let edit = TextEdit::multiline(&mut text).hint_text("Une valeur par ligne").desired_rows(3).desired_width(f32::INFINITY);
            if ui.add(edit.font(egui::TextStyle::Monospace)).changed() {
                s.exclusions = text.split('\n').map(str::to_owned).collect();
                self.job.touch();
            }

            section(ui, t, "Coffre");
            let name = self.workspaces[self.active].name.clone();
            let mut r = self.workspaces[self.active].remember;
            ui.label(RichText::new(format!("Conservé d'une session à l'autre, pour « {name} »")).color(t.muted).size(12.0));
            let mut changed = switch(ui, t, &mut r.keywords, "Mots-clés");
            changed |= switch(ui, t, &mut r.mapping, "Correspondances (restaurer plus tard)");
            changed |= switch(ui, t, &mut r.history, "Historique (contient les textes)");
            if changed {
                self.ws().remember = r;
                self.touch_save();
            }
            let p = self.store.protection(&self.settings, &self.workspaces);
            let label = match p {
                Protection::Locked => "Ouvrir le coffre…",
                Protection::Sealed => "Changer le PIN…",
                _ => "Définir un PIN…",
            };
            if ui.button(label).clicked() {
                next = Next::Open(if p == Protection::Locked { Modal::unlock() } else { Modal::new_pin() });
            }

            section(ui, t, "Raccourcis");
            egui::Grid::new("keys").num_columns(2).spacing([24.0, 4.0]).show(ui, |ui| {
                for (k, v) in [
                    ("Ctrl+Entrée", "Anonymiser et copier"),
                    ("Ctrl+Maj+Entrée", "Restaurer et copier"),
                    ("Ctrl+1, Ctrl+2", "Anonymisation, Comparaison"),
                    ("Alt+1 à Alt+4", "Panneaux de gauche"),
                    ("Ctrl+K", "Afficher ou masquer le panneau"),
                    ("F7, Maj+F7", "Différence suivante, précédente"),
                    ("Ctrl+,", "Réglages"),
                ] {
                    ui.label(RichText::new(k).monospace().color(t.muted));
                    ui.label(v);
                    ui.end_row();
                }
            });
        });
        if !matches!(next, Next::Stay) {
            let before = self.settings.exclusions.len();
            self.settings.exclusions.retain(|e| !e.trim().is_empty());
            if before != self.settings.exclusions.len() {
                self.touch_save();
            }
        }
        next
    }
}
