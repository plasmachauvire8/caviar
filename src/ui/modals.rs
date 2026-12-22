//! Fenêtres modales : coffre, réglages, espaces, motifs.
use super::theme::{bold, Theme};
use super::widgets::{field, icon, primary, section, segmented, small_icon, switch};
use super::{shown_name, App};
use crate::engine::detectors::{self, Detector};
use crate::engine::validate::Check;
use crate::lang::{self, tr};
use crate::trf;
use crate::model::{now, AiEngine, Protection, Tone, Unlocked, Workspace};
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
    /// `current` : PIN actuel, demandé pour un changement.
    NewPin { current: Option<String>, pin: String, again: String, error: String },
    Settings,
    Name { kind: Naming, text: String },
    DeleteWorkspace,
    ForgetMapping,
    ExportLists,
    /// Configuration des outils d'IA pour la passerelle ; `message` : résultat du dernier clic.
    Tools { message: String, error: bool },
    Detector { index: Option<usize>, name: String, pattern: String, token: String, sample: String, builtin: bool },
}

impl Modal {
    pub fn unlock() -> Self {
        Self::Unlock { pin: String::new(), error: String::new() }
    }
    pub fn new_pin(change: bool) -> Self {
        Self::NewPin { current: change.then(String::new), pin: String::new(), again: String::new(), error: String::new() }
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
            name: d.label().to_owned(),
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

/// Entrée dans ce champ ? Lu avant de rendre le focus, qui effacerait l'information.
fn submitted(ui: &Ui, r: &egui::Response, focus: bool) -> bool {
    let enter = r.lost_focus() && ui.input(|i| i.key_pressed(Key::Enter));
    if focus && ui.memory(|m| m.focused().is_none()) {
        r.request_focus();
    }
    enter
}

const PIN: &str = "PIN";
const PIN_CURRENT: &str = "PIN actuel";
const PIN_NEW: &str = "Nouveau PIN ou phrase, 6 caractères au moins";
const PIN_AGAIN: &str = "Répéter";

/// Les constantes servent d'identifiants stables ; voici le texte affiché.
fn pin_hint(key: &str) -> &str {
    match key {
        PIN_CURRENT => tr("PIN actuel"),
        PIN_NEW => tr("Nouveau PIN ou phrase, 6 caractères au moins"),
        PIN_AGAIN => tr("Répéter"),
        other => other,
    }
}

fn pin_id(hint: &str) -> Id {
    Id::new(("pin", hint))
}

fn secret(ui: &mut Ui, text: &mut String, hint: &str, first: bool) -> bool {
    let r = ui.add(TextEdit::singleline(text).id(pin_id(hint)).password(true).hint_text(pin_hint(hint)).desired_width(f32::INFINITY).margin(egui::vec2(8.0, 6.0)));
    submitted(ui, &r, first)
}

/// Boutons alignés à droite : (confirmé, annulé).
fn buttons(ui: &mut Ui, t: &Theme, ok: &str, enabled: bool, cancel: &str) -> (bool, bool) {
    ui.add_space(8.0);
    let size = egui::vec2(ui.available_width(), 28.0);
    ui.allocate_ui_with_layout(size, egui::Layout::right_to_left(egui::Align::Center), |ui| {
        let a = ui.add_enabled_ui(enabled, |ui| primary(ui, t, ok).clicked()).inner;
        (a, ui.button(cancel).clicked())
    })
    .inner
}

/// Liste de dossiers modifiable : un par ligne, ou choisis avec « Ajouter un dossier… ».
fn folder_list(ui: &mut Ui, label: &str, hint: &str, dirs: &mut Vec<String>) {
    ui.horizontal(|ui| {
        ui.label(label);
        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
            if ui.button(tr("Ajouter un dossier…")).clicked() {
                if let Some(d) = rfd::FileDialog::new().pick_folder() {
                    let d = d.display().to_string();
                    if !dirs.iter().any(|p| p.trim().eq_ignore_ascii_case(&d)) {
                        dirs.retain(|p| !p.trim().is_empty());
                        dirs.push(d);
                    }
                }
            }
        });
    });
    let mut text = dirs.join("\n");
    let edit = TextEdit::multiline(&mut text).hint_text(hint).desired_rows(2).desired_width(f32::INFINITY);
    if ui.add(edit.font(egui::TextStyle::Monospace)).changed() {
        *dirs = text.split('\n').map(str::to_owned).collect();
    }
}

impl App {
    pub(super) fn show_modal(&mut self, ctx: &Context, t: &Theme) {
        let Some(mut modal) = self.modal.take() else { return };
        let width = match modal {
            Modal::Settings | Modal::Tools { .. } => 540.0,
            Modal::Detector { .. } => 520.0,
            _ => 340.0,
        };
        let frame = egui::Frame::popup(&ctx.style()).fill(t.panel).inner_margin(18).corner_radius(12);
        let resp = egui::Modal::new(Id::new(("modal", std::mem::discriminant(&modal)))).frame(frame).show(ctx, |ui| {
            ui.set_width(width);
            self.modal_body(ui, t, &mut modal)
        });
        // Le coffre ne se contourne pas d'un clic à côté.
        let dismissed = resp.should_close() && !matches!(modal, Modal::Unlock { .. });
        let next = if dismissed && matches!(resp.inner, Next::Stay) { Next::Close } else { resp.inner };
        if !matches!(next, Next::Stay) {
            // Les PIN saisis ne restent pas en mémoire.
            if let Modal::Unlock { pin, .. } = &mut modal {
                pin.zeroize();
            }
            if let Modal::NewPin { current, pin, again, .. } = &mut modal {
                current.zeroize();
                pin.zeroize();
                again.zeroize();
            }
            // egui garde sinon une copie de la saisie pour « Annuler ».
            for hint in [PIN, PIN_CURRENT, PIN_NEW, PIN_AGAIN] {
                ctx.data_mut(|d| d.remove::<egui::text_edit::TextEditState>(pin_id(hint)));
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
                title(ui, tr("Ouvrir le coffre"));
                let enter = secret(ui, pin, PIN, true);
                if !error.is_empty() {
                    ui.label(RichText::new(&*error).color(t.warn));
                }
                let (ok, cancel) = buttons(ui, t, tr("Ouvrir"), !pin.is_empty(), tr("Continuer sans"));
                if cancel {
                    self.notify(tr("Coffre fermé : cette session ne sera pas enregistrée"), false);
                    return Next::Close;
                }
                if (ok || enter) && !pin.is_empty() {
                    match self.store.unlock(pin, &mut self.settings) {
                        Ok(Unlocked { workspaces: mut list, active, extra }) => {
                            // Le travail fait coffre fermé suit dans l'espace ouvert, sans rien y écraser.
                            let old = &self.workspaces[self.active];
                            let w = &mut list[active];
                            if w.left.is_empty() && w.right.is_empty() {
                                (w.left, w.right, w.from_left) = (old.left.clone(), old.right.clone(), old.from_left);
                            } else {
                                w.push_history(if old.from_left { &old.left } else { &old.right }, old.from_left);
                            }
                            w.keywords.extend(old.keywords.iter().filter(|k| !w.keywords.contains(k)).cloned().collect::<Vec<_>>());
                            self.workspaces = list;
                            if let Some(extra) = extra {
                                self.restore_comparison(extra);
                            }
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
            Modal::NewPin { current, pin, again, error } => {
                title(ui, if current.is_some() { tr("Changer le PIN du coffre") } else { tr("Définir le PIN du coffre") });
                ui.label(RichText::new(tr("Le PIN chiffre mots-clés, espaces et exclusions. Il n'est pas récupérable.")).color(t.muted));
                ui.add_space(4.0);
                if let Some(c) = current {
                    secret(ui, c, PIN_CURRENT, true);
                }
                secret(ui, pin, PIN_NEW, current.is_none());
                let enter = secret(ui, again, PIN_AGAIN, false);
                ui.label(RichText::new(tr("Une phrase de plusieurs mots résiste bien mieux que des chiffres.")).color(t.muted).size(12.0));
                if !error.is_empty() {
                    ui.label(RichText::new(&*error).color(t.warn));
                }
                let (ok, cancel) = buttons(ui, t, tr("Chiffrer et enregistrer"), !pin.is_empty(), tr("Annuler"));
                if cancel {
                    return Next::Close;
                }
                if ok || enter {
                    if pin.chars().count() < 6 {
                        *error = tr("6 caractères au moins.").into();
                    } else if pin != again {
                        *error = tr("Les deux saisies diffèrent.").into();
                    } else {
                        match self.store.set_pin(current.as_deref().unwrap_or(""), pin) {
                            Ok(()) => {
                                self.notify(tr("Données chiffrées et enregistrées"), false);
                                self.save();
                                return Next::Close;
                            }
                            Err(e) => *error = e,
                        }
                    }
                }
            }
            Modal::Name { kind, text } => {
                title(ui, [tr("Nouvel espace"), tr("Dupliquer l'espace"), tr("Renommer l'espace")][*kind as usize]);
                let r = field(ui, text, tr("Nom, ex. Client A"), ui.available_width() - 16.0);
                let enter = submitted(ui, &r, true);
                let ready = !text.trim().is_empty();
                let (ok, cancel) = buttons(ui, t, tr("Valider"), ready, tr("Annuler"));
                if ready && (ok || enter) {
                    let name = text.trim();
                    match kind {
                        Naming::Rename => {
                            if name != shown_name(self.ws()) {
                                self.ws().name = name.into();
                            }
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
                let name = shown_name(&self.workspaces[self.active]).to_owned();
                title(ui, &trf!("Supprimer « {name} » ?", name = name));
                ui.label(tr("Ses mots-clés, motifs, correspondances et son historique seront perdus."));
                let (ok, cancel) = buttons(ui, t, tr("Supprimer"), self.workspaces.len() > 1, tr("Annuler"));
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
                title(ui, tr("Oublier les correspondances ?"));
                ui.label(tr("Les textes déjà anonymisés avec ces valeurs ne pourront plus être restaurés."));
                let (ok, cancel) = buttons(ui, t, tr("Oublier"), true, tr("Annuler"));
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
            Modal::ExportLists => {
                let name = shown_name(&self.workspaces[self.active]).to_owned();
                title(ui, &trf!("Exporter les listes de « {name} »", name = name));
                let warning = tr("Le fichier n'est pas chiffré : toute personne qui l'ouvre lira les mots-clés et les motifs.");
                ui.label(RichText::new(warning).color(t.warn));
                ui.label(tr("Le supprimer après usage."));
                let (ok, cancel) = buttons(ui, t, tr("Exporter en clair…"), true, tr("Annuler"));
                if ok {
                    if let Some(p) = rfd::FileDialog::new().add_filter("JSON", &["json"]).set_file_name(tr("listes.json")).save_file() {
                        self.export_lists(&p);
                    }
                }
                if ok || cancel {
                    return Next::Close;
                }
            }
            Modal::Detector { index, name, pattern, token, sample, builtin } => {
                title(ui, if index.is_some() { tr("Modifier le motif") } else { tr("Nouveau motif") });
                let w = ui.available_width() - 16.0;
                ui.add_enabled_ui(!*builtin, |ui| {
                    field(ui, name, tr("Nom, ex. Numéro de contrat"), w);
                    ui.add(
                        TextEdit::multiline(pattern)
                            .font(egui::TextStyle::Monospace)
                            .hint_text(tr(r"Expression régulière, ex. CTR-(?P<v>\d+)"))
                            .desired_rows(3)
                            .desired_width(w)
                            .margin(egui::vec2(8.0, 6.0)),
                    );
                });
                field(ui, token, tr("Remplaçant, ex. CONTRAT_{n}"), w);
                let hint = tr("{n} est remplacé par un numéro. Le groupe (?P<v>…) limite la partie remplacée.");
                ui.label(RichText::new(hint).color(t.muted).size(12.0));
                field(ui, sample, tr("Texte d'essai"), w);
                let rx = if pattern.trim().is_empty() { Err(String::new()) } else { detectors::compile(pattern) };
                match &rx {
                    Err(e) if !e.is_empty() => {
                        ui.label(RichText::new(trf!("Motif invalide : {e}", e = e)).color(t.warn));
                    }
                    Ok(rx) if !sample.is_empty() => {
                        let found: Vec<&str> =
                            rx.captures_iter(sample).flatten().map(|c| &sample[detectors::value_range(rx, &c)]).collect();
                        let msg = if found.is_empty() { tr("Rien trouvé").into() } else { trf!("Trouvé : {list}", list = found.join(", ")) };
                        ui.label(RichText::new(msg).color(t.muted));
                    }
                    _ => {}
                }
                // Un motif qui accepte le vide ne remplacerait rien d'utile.
                let ready = rx.as_ref().is_ok_and(|r| !r.is_match("").unwrap_or(true)) && !name.trim().is_empty();
                let mut remove = false;
                if let (Some(_), false) = (&index, *builtin) {
                    remove = ui.button(RichText::new(tr("Supprimer ce motif")).color(t.warn)).clicked();
                }
                let (ok, cancel) = buttons(ui, t, tr("Valider"), ready, tr("Annuler"));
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
            Modal::Tools { message, error } => return self.tools_modal(ui, t, message, error),
        }
        Next::Stay
    }

    fn settings_modal(&mut self, ui: &mut Ui, t: &Theme) -> Next {
        let mut next = Next::Stay;
        ui.horizontal(|ui| {
            ui.label(RichText::new(tr("Réglages")).family(bold()).size(15.0));
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                if small_icon(ui, t, icon::CLOSE, tr("Fermer")).clicked() {
                    next = Next::Close;
                }
            });
        });
        let height = (ui.ctx().content_rect().height() - 160.0).min(560.0);
        ScrollArea::vertical().max_height(height).min_scrolled_height(height).show(ui, |ui| {
            ui.set_width(ui.available_width() - 10.0);
            section(ui, t, tr("Démarrage"));
            let mut on = self.starts_with_windows;
            if switch(ui, t, &mut on, tr("Démarrer avec Windows (en arrière-plan)")) {
                match crate::tray::set_starts_with_windows(on) {
                    Ok(()) => self.starts_with_windows = on,
                    Err(e) => self.notify(e, true),
                }
            }
            let s = &mut self.settings;
            switch(ui, t, &mut s.background, tr("Fermer la fenêtre garde Caviar ouvert (zone de notification)"));

            section(ui, t, tr("Apparence"));
            ui.horizontal(|ui| {
                ui.label(tr("Thème"));
                segmented(ui, t, &mut s.tone, &[(Tone::Systeme, tr("Système")), (Tone::Clair, tr("Clair")), (Tone::Sombre, tr("Sombre"))]);
            });
            ui.horizontal(|ui| {
                ui.label(tr("Langue"));
                let shown = lang::all().iter().find(|l| l.code == s.language).map_or(tr("Système"), |l| &l.name);
                egui::ComboBox::from_id_salt("language").selected_text(shown).width(160.0).show_ui(ui, |ui| {
                    ui.selectable_value(&mut s.language, String::new(), tr("Système"));
                    for l in lang::all() {
                        ui.selectable_value(&mut s.language, l.code.clone(), &l.name);
                    }
                });
            });
            ui.horizontal(|ui| {
                ui.label(tr("Taille du texte"));
                ui.add(egui::Slider::new(&mut s.font_size, 9.0..=22.0).step_by(1.0).fixed_decimals(0));
            });
            switch(ui, t, &mut s.highlight, tr("Surligner les remplacements"));
            switch(ui, t, &mut s.line_numbers, tr("Numéros de ligne"));
            switch(ui, t, &mut s.wrap, tr("Retour à la ligne automatique"));

            section(ui, t, tr("Comportement"));
            if switch(ui, t, &mut s.live, tr("Mise à jour pendant la saisie")) {
                self.job.touch();
            }
            switch(ui, t, &mut s.auto_copy, tr("Copier le résultat automatiquement"));
            switch(ui, t, &mut s.sync_scroll, tr("Défilement synchronisé"));
            switch(ui, t, &mut s.clear_clipboard, tr("Vider le presse-papiers après un délai"));
            if s.clear_clipboard {
                ui.add(egui::Slider::new(&mut s.clear_delay, 5..=300).suffix(" s").logarithmic(true));
            }

            section(ui, t, tr("Ne jamais remplacer"));
            let mut text = s.exclusions.join("\n");
            let edit = TextEdit::multiline(&mut text).hint_text(tr("Une valeur par ligne")).desired_rows(3).desired_width(f32::INFINITY);
            if ui.add(edit.font(egui::TextStyle::Monospace)).changed() {
                s.exclusions = text.split('\n').map(str::to_owned).collect();
                self.job.touch();
            }

            self.ai_sections(ui, t, &mut next);

            section(ui, t, tr("Coffre"));
            let name = shown_name(&self.workspaces[self.active]).to_owned();
            let mut r = self.workspaces[self.active].remember;
            ui.label(RichText::new(trf!("Conservé d'une session à l'autre, pour « {name} »", name = name)).color(t.muted).size(12.0));
            let mut changed = switch(ui, t, &mut r.keywords, tr("Mots-clés"));
            changed |= switch(ui, t, &mut r.mapping, tr("Correspondances (restaurer plus tard)"));
            changed |= switch(ui, t, &mut r.history, tr("Historique (contient les textes)"));
            if changed {
                self.ws().remember = r;
                self.touch_save();
            }
            let p = self.store.protection(&self.settings, &self.workspaces);
            let label = match p {
                Protection::Locked => tr("Ouvrir le coffre…"),
                Protection::Sealed => tr("Changer le PIN…"),
                _ => tr("Définir un PIN…"),
            };
            ui.horizontal(|ui| {
                ui.label(tr("Verrouiller après inactivité (0 = jamais)"));
                ui.add(egui::DragValue::new(&mut self.settings.lock_after).range(0..=1440).speed(0.2).suffix(" min"));
            });
            if p != Protection::Sealed {
                ui.label(RichText::new(tr("Le verrouillage demande un PIN et un coffre ouvert.")).color(t.muted).size(12.0));
            }
            if ui.button(label).clicked() {
                next = Next::Open(if p == Protection::Locked { Modal::unlock() } else { Modal::new_pin(p == Protection::Sealed) });
            }

            section(ui, t, tr("Raccourcis"));
            egui::Grid::new("keys").num_columns(2).spacing([24.0, 4.0]).show(ui, |ui| {
                for (k, v) in [
                    (tr("Ctrl+Entrée"), tr("Anonymiser et copier")),
                    (tr("Ctrl+Maj+Entrée"), tr("Restaurer et copier")),
                    (tr("Alt+clic"), tr("Ajouter ou retirer un curseur")),
                    (tr("Molette+glisser"), tr("Sélectionner une colonne (ou Alt+glisser)")),
                    ("Ctrl+L", tr("Verrouiller le coffre")),
                    ("Ctrl+1, Ctrl+2", tr("Anonymisation, Comparaison")),
                    (tr("Alt+1 à Alt+4"), tr("Panneaux de gauche")),
                    ("Ctrl+K", tr("Afficher ou masquer le panneau")),
                    (tr("F7, Maj+F7"), tr("Différence suivante, précédente")),
                    ("Ctrl+,", tr("Réglages")),
                    ("Ctrl+Alt+A", tr("Partout : anonymiser le champ où l'on écrit")),
                    ("Ctrl+Alt+R", tr("Partout : restaurer la sélection dans le presse-papiers")),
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

    /// Réglages « Analyse IA » et « Passerelle IA ».
    fn ai_sections(&mut self, ui: &mut Ui, t: &Theme, next: &mut Next) {
        let note = |ui: &mut Ui, text: &str, color| {
            ui.label(RichText::new(text).color(color).size(12.0));
        };
        section(ui, t, tr("Analyse IA"));
        let ai = &mut self.settings.ai;
        if switch(ui, t, &mut ai.analysis, tr("Analyser le texte après chaque changement, et les requêtes de la passerelle")) {
            self.ai.analyzed = 0;
        }
        let ai = &mut self.settings.ai;
        ui.horizontal(|ui| {
            ui.label(tr("Modèle"));
            segmented(ui, t, &mut ai.engine, &[(AiEngine::Gliner, "GLiNER"), (AiEngine::Ollama, "Ollama"), (AiEngine::OpenAi, tr("Format OpenAI"))]);
        });
        match ai.engine {
            AiEngine::Gliner => {
                note(ui, tr("Sur le processeur de ce poste, sans serveur ni carte graphique."), t.muted);
                ui.horizontal(|ui| {
                    ui.label(tr("Dossier"));
                    field(ui, &mut ai.gliner_dir, tr("par défaut : %LOCALAPPDATA%\\Caviar\\gliner"), ui.available_width() - 40.0);
                    if small_icon(ui, t, icon::OPEN, tr("Choisir le dossier du modèle")).clicked() {
                        if let Some(d) = rfd::FileDialog::new().pick_folder() {
                            ai.gliner_dir = d.display().to_string();
                        }
                    }
                });
                ui.horizontal(|ui| {
                    ui.label(tr("Confiance minimale"));
                    ui.add(egui::Slider::new(&mut ai.threshold, 0.05..=0.9).step_by(0.05).fixed_decimals(2));
                });
            }
            AiEngine::Ollama | AiEngine::OpenAi => {
                let hint = if ai.engine == AiEngine::Ollama { "http://127.0.0.1:11434" } else { "http://127.0.0.1:1234/v1" };
                egui::Grid::new("ai-server").num_columns(2).spacing([12.0, 6.0]).show(ui, |ui| {
                    ui.label(tr("Adresse"));
                    field(ui, &mut ai.url, hint, 330.0);
                    ui.end_row();
                    ui.label(tr("Modèle"));
                    field(ui, &mut ai.model, "qwen2.5:7b-instruct", 330.0);
                    ui.end_row();
                });
                if ai.is_remote() {
                    note(ui, tr("Autre machine : le texte d'origine y part en clair, avant toute anonymisation. À réserver à un serveur de confiance."), t.warn);
                }
            }
        }

        section(ui, t, tr("Passerelle IA"));
        let color = if self.gateway.error { t.warn } else { t.muted };
        note(ui, &self.gateway.status, color);
        let g = &mut self.settings.gateway;
        switch(ui, t, &mut g.enabled, tr("Anonymiser les requêtes et restaurer les réponses (sinon tout passe tel quel)"));
        switch(ui, t, &mut g.strict, tr("Remplacer aussi les éléments « à vérifier »"));
        switch(ui, t, &mut g.messages_only, tr("Seulement les messages et les résultats d'outils ; commandes laissées intactes"));
        if g.messages_only {
            note(ui, tr("Les consignes partent en clair, CLAUDE.md compris : dossier de travail, nom d'utilisateur, état git."), t.warn);
        }
        switch(ui, t, &mut g.discussions, tr("Anonymiser aussi les discussions de l'application Claude, à l'envoi"));
        if g.discussions {
            note(ui, tr("Textes tapés ou collés seulement : fichiers joints, images et dictée vocale partent tels quels. Réponses affichées avec les remplaçants : Ctrl+Alt+R sur une sélection."), t.muted);
        }
        switch(ui, t, &mut g.allow_binary, tr("Laisser passer images et fichiers, sans les examiner"));
        ui.add_space(4.0);
        folder_list(ui, tr("Projets à anonymiser"), tr("Un dossier par ligne ; vide : tous les projets"), &mut g.projects);
        folder_list(ui, tr("Projets à exclure"), tr("Un dossier par ligne ; sous-dossiers compris"), &mut g.excluded_projects);
        if g.projects.iter().chain(&g.excluded_projects).any(|p| !p.trim().is_empty()) {
            note(ui, tr("Les requêtes d'un dossier exclu ou hors de la liste passent telles quelles ; celles qui n'annoncent aucun dossier restent anonymisées."), t.muted);
        }
        let stopped = self.gateway.stopped;
        let restart = ui.horizontal(|ui| {
            ui.label(tr("Port sur 127.0.0.1"));
            ui.add(egui::DragValue::new(&mut g.port).range(1024..=65535).speed(1.0));
            stopped && ui.button(tr("Relancer")).clicked()
        });
        if restart.inner {
            self.restart_gateway();
        }
        if ui.button(tr("Configurer les outils (Claude Code, Codex…)…")).clicked() {
            *next = Next::Open(Modal::Tools { message: String::new(), error: false });
        }
    }

    fn tools_modal(&mut self, ui: &mut Ui, t: &Theme, message: &mut String, error: &mut bool) -> Next {
        let mut next = Next::Stay;
        let port = self.settings.gateway.port;
        ui.horizontal(|ui| {
            ui.label(RichText::new(tr("Configurer les outils")).family(bold()).size(15.0));
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                if small_icon(ui, t, icon::CLOSE, tr("Fermer")).clicked() {
                    next = Next::Open(Modal::Settings);
                }
            });
        });
        let muted = |ui: &mut Ui, text: &str| {
            ui.label(RichText::new(text).color(t.muted).size(12.0));
        };
        muted(ui, &trf!("Les outils envoient leurs requêtes à {url} au lieu du fournisseur. Caviar fermé, ils ne le joignent plus.", url = crate::tools::base_url(port)));
        let mut copy = None;

        section(ui, t, "Claude Code");
        let path = crate::tools::claude_settings();
        muted(ui, &path.display().to_string());
        let state = crate::tools::claude_state(&path, port);
        let (text, color) = match &state {
            Ok(crate::tools::ClaudeState::Gateway) => (tr("Passe par la passerelle.").to_owned(), t.text),
            Ok(crate::tools::ClaudeState::Direct) => (tr("Va directement chez Anthropic.").to_owned(), t.muted),
            Ok(crate::tools::ClaudeState::Other(u)) => (trf!("Passe par une autre adresse : {url}", url = u), t.warn),
            Err(e) => (e.clone(), t.warn),
        };
        ui.label(RichText::new(text).color(color));
        ui.horizontal(|ui| {
            let ours = matches!(state, Ok(crate::tools::ClaudeState::Gateway));
            let result = if !ours && ui.button(tr("Configurer pour tout le compte")).clicked() {
                Some(crate::tools::claude_apply(&path, port).map(|_| tr("Fait. Nouvelles sessions de Claude Code seulement : redémarrer celles déjà ouvertes.")))
            } else if ours && ui.button(tr("Retirer")).clicked() {
                Some(crate::tools::claude_remove(&path, port).map(|_| tr("Retiré. Nouvelles sessions de Claude Code seulement.")))
            } else {
                None
            };
            if let Some(r) = result {
                (*message, *error) = match r {
                    Ok(m) => (m.to_owned(), false),
                    Err(e) => (e, true),
                };
            }
            if ui.button(tr("Copier le réglage d'un projet")).on_hover_text(tr("À mettre dans .claude\\settings.local.json du projet : seul ce projet passe par la passerelle")).clicked() {
                copy = Some(crate::tools::claude_snippet(port));
            }
        });
        muted(ui, tr("Pour tout le compte, chaque session passe par Caviar, y compris celle qui sert à le configurer : garder Caviar ouvert, ou retirer le réglage avant de le fermer."));
        ui.label(RichText::new(tr("Ce réglage vaut pour Claude Code en ligne de commande (claude) et dans VS Code. L'application de bureau Claude l'ignore : elle ne passe par une passerelle que via Aide, Dépannage, Mode développeur, puis Developer, Configure Third-Party Inference, avec une clé d'API (pas la connexion claude.ai), et coupe alors Remote Control.")).color(t.warn).size(12.0));

        section(ui, t, tr("Application de bureau Claude : protection par projet"));
        muted(ui, tr("Sans clé d'API ni changement de compte : des hooks du projet font anonymiser par Caviar ce que Claude lit (fichiers, commandes) et restaurer ce qu'il écrit. Ctrl+Alt+A anonymise le message avant l'envoi ; un message non anonymisé est bloqué. Les réponses affichées gardent les remplaçants : Ctrl+Alt+R sur une sélection la restaure dans le presse-papiers."));
        let projects: Vec<String> = self.settings.gateway.projects.iter().map(|p| p.trim().to_owned()).filter(|p| !p.is_empty()).collect();
        if projects.is_empty() {
            muted(ui, tr("Ajouter d'abord un dossier dans Réglages, Passerelle IA, Projets à anonymiser."));
        }
        if crate::tools::hook_command(port).is_none() {
            ui.label(RichText::new(tr("caviar-cli.exe absent à côté de Caviar.exe")).color(t.warn).size(12.0));
        }
        for dir in &projects {
            let path = std::path::Path::new(dir);
            let on = crate::tools::hooks_installed(path);
            ui.horizontal(|ui| {
                ui.label(RichText::new(dir).monospace());
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    let result = if on {
                        ui.button(tr("Retirer")).clicked().then(|| crate::tools::hooks_remove(path).map(|_| tr("Hooks retirés.")))
                    } else {
                        ui.button(tr("Protéger")).clicked().then(|| crate::tools::hooks_install(path, port).map(|_| tr("Hooks posés. Nouvelles sessions de ce projet seulement.")))
                    };
                    let state = if on { (tr("protégé"), t.text) } else { (tr("non protégé"), t.muted) };
                    ui.label(RichText::new(state.0).color(state.1).size(12.0));
                    if let Some(r) = result {
                        (*message, *error) = match r {
                            Ok(m) => (m.to_owned(), false),
                            Err(e) => (e, true),
                        };
                    }
                });
            });
        }

        section(ui, t, "Codex");
        muted(ui, tr("À ajouter à %USERPROFILE%\\.codex\\config.toml :"));
        let mut snippet = crate::tools::codex_snippet(port);
        ui.add(TextEdit::multiline(&mut snippet).font(egui::TextStyle::Monospace).desired_rows(6).desired_width(f32::INFINITY).interactive(false));
        if ui.button(tr("Copier")).clicked() {
            copy = Some(crate::tools::codex_snippet(port));
        }

        section(ui, t, tr("Autres outils"));
        muted(ui, tr("La plupart des outils lisent ces variables d'environnement :"));
        let mut snippet = crate::tools::env_snippet(port);
        ui.add(TextEdit::multiline(&mut snippet).font(egui::TextStyle::Monospace).desired_rows(2).desired_width(f32::INFINITY).interactive(false));
        if ui.button(tr("Copier")).clicked() {
            copy = Some(crate::tools::env_snippet(port));
        }

        if let Some(text) = copy {
            self.copy(&text, Some(tr("Copié")));
        }
        if !message.is_empty() {
            ui.add_space(8.0);
            ui.label(RichText::new(message.as_str()).color(if *error { t.warn } else { t.text }));
        }
        next
    }
}
