//! Interface : état de l'application, disposition générale et mode Anonymisation.
mod carets;
mod compare;
mod editor;
mod find;
mod modals;
mod panels;
mod theme;
mod widgets;

use crate::clipboard;
use crate::gateway;
use crate::diff::Diff;
use crate::engine::{self, suspects::Suspect, Keyword, Kind, Mapping, Output, Request, Row};
use crate::lang::{self, count, tr};
use crate::trf;
use crate::proxy::journal::{Exchange, Journal};
use crate::model::{Loaded, Protection, Settings, Store, Workspace};
use compare::Compare;
use editor::{Editor, EditorOut, Look, Mark, MenuAction, Paint};
use eframe::egui::{self, vec2, Context, CornerRadius, Frame, Id, Key, Margin, Modifiers, Rect, RichText, Stroke, Ui, UiBuilder, Vec2};
use modals::Modal;
use std::collections::HashSet;
use std::path::Path;
use std::sync::mpsc::{channel, Receiver, Sender};
use std::time::{Duration, Instant};
use theme::Theme;
use widgets::{bar_icon, bar_switch, icon, icon_button, link, pill, segmented};

/// Au-delà, le calcul part dans un fil séparé pour ne pas figer la saisie.
const INLINE_LIMIT: usize = 60_000;
const FILE_LIMIT: u64 = 50 * 1024 * 1024;
/// « Analyse IA » : attente après la dernière frappe avant d'analyser.
const AI_DELAY: Duration = Duration::from_millis(1200);

/// Empreinte d'un texte, pour savoir s'il a déjà été analysé.
fn fingerprint(text: &str) -> u64 {
    use std::hash::{Hash, Hasher};
    let mut h = std::collections::hash_map::DefaultHasher::new();
    text.hash(&mut h);
    h.finish()
}

#[derive(Clone, Copy, PartialEq, Debug, Default)]
pub enum Mode {
    #[default]
    Anonymize,
    Compare,
}

#[derive(Clone, Copy, PartialEq, Debug)]
pub enum Panel {
    Keywords,
    Rules,
    Mapping,
    History,
}

const PANELS: [(Panel, &str, Key); 4] = [
    (Panel::Keywords, icon::TAG, Key::Num1),
    (Panel::Rules, icon::SHIELD, Key::Num2),
    (Panel::Mapping, icon::LINK, Key::Num3),
    (Panel::History, icon::HISTORY, Key::Num4),
];

#[derive(Clone, Copy, PartialEq, Debug)]
pub enum Tool {
    Replacements,
    Review,
}

#[derive(Clone, Copy, PartialEq, Debug)]
pub enum Side {
    Left,
    Right,
}
fn panel_name(p: Panel) -> &'static str {
    match p {
        Panel::Keywords => tr("Mots-clés"),
        Panel::Rules => tr("Règles"),
        Panel::Mapping => tr("Correspondances"),
        Panel::History => tr("Historique"),
    }
}

/// Le nom d'origine du premier espace suit la langue ; les autres sont ceux de l'utilisateur.
fn shown_name(w: &Workspace) -> &str {
    if w.name == crate::model::DEFAULT_NAME { tr("Défaut") } else { &w.name }
}

impl Side {
    fn i(self) -> usize {
        self as usize
    }
}

#[allow(clippy::large_enum_variant)] // une seule valeur en vol à la fois
enum Done {
    Text { generation: u64, src: String, forward: bool, out: Output, mapping: Mapping, rows: Vec<Row>, suspects: Vec<Suspect> },
    Diff { generation: u64, diff: Diff },
    /// Mots-clés proposés par caviar-ia, pour ce texte.
    Ai(Result<Vec<Keyword>, String>, u64),
    /// Journal de la passerelle n° `.0` : (erreur ?, ligne).
    Gateway(u64, bool, String),
    /// Résultat d'un raccourci global : (erreur ?, message).
    Hotkey(bool, String),
}

/// Suivi d'un calcul : au plus un à la fois, toujours suivi d'un nouveau si l'entrée a changé.
#[derive(Default)]
struct Job {
    generation: u64,
    running: bool,
    stale: bool,
}
impl Job {
    fn touch(&mut self) {
        self.stale = true;
        self.generation += 1;
    }
}

/// Analyse complémentaire par IA, avec le modèle choisi dans les réglages.
#[derive(Default)]
struct Ai {
    running: bool,
    /// Valeurs proposées encore en clair dans le texte anonymisé, à relire.
    proposals: Vec<Keyword>,
    /// Analyse automatique (« Analyse IA ») : prévue à cet instant, après la saisie.
    due: Option<Instant>,
    /// Empreinte du dernier texte analysé : pas deux fois le même.
    analyzed: u64,
    /// Empreinte du texte pour lequel `due` a été fixé.
    due_for: u64,
}

/// Passerelle IA : serveur local, lancé avec Caviar.
#[derive(Default)]
struct Gateway {
    server: Option<gateway::Gateway>,
    /// Numéro du lancement en cours : le journal d'un ancien est ignoré.
    run: u64,
    /// Listes déjà données au moins une fois : coffre refermé, elles restent en service.
    synced: bool,
    /// Dernière ligne du journal, et si c'est une erreur.
    status: String,
    error: bool,
    requests: u32,
    /// Arrêtée d'elle-même (port pris…) : relancée seulement à la demande.
    stopped: bool,
    next_sync: Option<Instant>,
}

struct Toast {
    text: String,
    error: bool,
    until: Instant,
}

pub struct App {
    store: Store,
    gateway: Gateway,
    /// Icône de la zone de notification ; absente, fermer quitte vraiment.
    tray: Option<crate::tray::Tray>,
    /// Lancé en arrière-plan : fenêtre masquée dès qu'eframe l'a montrée.
    hide_at_start: bool,
    /// État du lancement avec Windows, lu à l'ouverture des réglages.
    pub(crate) starts_with_windows: bool,
    /// Modèle d'IA chargé une fois, pour l'interface comme pour la passerelle.
    models: std::sync::Arc<crate::ia::Shared>,
    /// Échanges de la passerelle, des hooks et des raccourcis, pour l'historique.
    journal: std::sync::Arc<Journal>,
    /// Échange montré dans la comparaison : le panneau reste alors affiché à côté.
    viewing: Option<u64>,
    settings: Settings,
    saved_settings: Settings,
    workspaces: Vec<Workspace>,
    active: usize,
    pub mode: Mode,
    pub panel: Option<Panel>,
    last_panel: Panel,
    pub tool: Option<Tool>,
    filter: Option<Kind>,
    modal: Option<Modal>,
    editors: [Editor; 2],
    linked: Option<usize>,
    rows: Vec<Row>,
    suspects: Vec<Suspect>,
    ai: Ai,
    counts: [usize; 3],
    job: Job,
    /// Lancer le calcul même hors mise à jour en direct, puis copier le résultat.
    run_now: Option<bool>,
    copy_when_done: bool,
    compare: Compare,
    tx: Sender<Done>,
    rx: Receiver<Done>,
    toast: Option<Toast>,
    clip: Option<(u32, Instant)>,
    unsaved: Option<Instant>,
    history_due: Option<Instant>,
    panels: panels::State,
    theme_key: Option<bool>,
    find: Option<find::Find>,
    last_activity: Instant,
}

impl App {
    pub fn new(ctx: &Context, loaded: Loaded) -> Self {
        theme::install_fonts(ctx);
        let (tx, rx) = channel();
        let locked = loaded.store.is_locked();
        let mut app = Self {
            store: loaded.store,
            saved_settings: loaded.settings.clone(),
            settings: loaded.settings,
            workspaces: loaded.workspaces,
            active: 0,
            mode: Mode::default(),
            panel: None,
            last_panel: Panel::Keywords,
            tool: None,
            filter: None,
            modal: locked.then(Modal::unlock),
            editors: Default::default(),
            linked: None,
            rows: vec![],
            suspects: vec![],
            ai: Ai::default(),
            gateway: Gateway::default(),
            models: Default::default(),
            journal: {
                let c = ctx.clone();
                std::sync::Arc::new(Journal::new(move || c.request_repaint()))
            },
            viewing: None,
            tray: None,
            hide_at_start: false,
            starts_with_windows: crate::tray::starts_with_windows(),
            counts: [0; 3],
            job: Job::default(),
            run_now: None,
            copy_when_done: false,
            compare: Compare::default(),
            tx,
            rx,
            toast: None,
            clip: None,
            unsaved: None,
            history_due: None,
            panels: Default::default(),
            theme_key: None,
            find: None,
            last_activity: Instant::now(),
        };
        if let Some(e) = lang::errors().first() {
            app.notify(trf!("Fichier de langue ignoré : {e}", e = e), true);
        }
        if let Some(w) = loaded.warning {
            app.notify(w, true);
        }
        // La passerelle sert dès le lancement, même fenêtre masquée.
        app.sync_gateway(ctx);
        app
    }

    /// Programme principal seulement : icône de notification et, au démarrage de Windows,
    /// fenêtre masquée.
    pub fn run_in_background(&mut self, ctx: &Context, hidden: bool) {
        match crate::tray::create(ctx) {
            Ok(t) => self.tray = Some(t),
            Err(e) => self.notify(e, true),
        }
        self.hide_at_start = hidden && self.tray.is_some();
        let (tx, c) = (std::sync::Mutex::new(self.tx.clone()), ctx.clone());
        crate::hotkeys::start(move |error, text| {
            let _ = tx.lock().unwrap_or_else(std::sync::PoisonError::into_inner).send(Done::Hotkey(error, text));
            c.request_repaint();
        });
    }

    /// Fermeture demandée : en arrière-plan si c'est voulu, sinon vraiment.
    fn close_or_hide(&mut self, ctx: &Context) {
        if !ctx.input(|i| i.viewport().close_requested()) {
            return;
        }
        let quit = crate::tray::QUIT.load(std::sync::atomic::Ordering::SeqCst);
        if quit || !self.settings.background || self.tray.is_none() {
            return; // eframe ferme, puis `on_exit` enregistre
        }
        ctx.send_viewport_cmd(egui::ViewportCommand::CancelClose);
        self.record_history();
        self.save();
        self.modal = self.modal.take().filter(|m| matches!(m, Modal::Unlock { .. }));
        crate::tray::hide_own();
    }

    fn ws(&mut self) -> &mut Workspace {
        &mut self.workspaces[self.active]
    }

    /// Accès direct pour les tests et les captures.
    pub fn workspace(&mut self) -> &mut Workspace {
        self.job.touch();
        self.ws()
    }
    pub fn settings_mut(&mut self) -> &mut Settings {
        &mut self.settings
    }
    pub fn open_settings(&mut self) {
        self.modal = Some(Modal::Settings);
    }
    pub fn open_tools(&mut self) {
        self.modal = Some(Modal::tools());
    }
    pub fn open_export(&mut self) {
        self.modal = Some(Modal::ExportLists);
    }

    /// Écrit les listes de l'espace courant, en clair.
    pub fn export_lists(&mut self, path: &Path) {
        match std::fs::write(path, crate::lists::export(&self.workspaces[self.active])) {
            Ok(()) => self.notify(trf!("Listes exportées en clair : {path}", path = path.display()), false),
            Err(e) => self.notify(trf!("Enregistrement impossible : {e}", e = e), true),
        }
    }

    /// Fusionne un fichier de listes dans l'espace courant ; rien ne change s'il est refusé.
    pub fn import_lists(&mut self, path: &Path) {
        let read = std::fs::metadata(path).and_then(|m| {
            if m.len() > crate::lists::SIZE_LIMIT {
                return Err(std::io::Error::other(tr("fichier trop gros")));
            }
            std::fs::read(path)
        });
        let done = read.map_err(|e| e.to_string()).and_then(|b| crate::lists::import(&decode(&b), self.ws()));
        match done {
            Ok((words, patterns)) => {
                let words = count(words, "mot-clé", "mots-clés");
                let patterns = count(patterns, "motif", "motifs");
                self.changed();
                self.notify(trf!("Listes importées : {words} et {patterns} en plus", words = words, patterns = patterns), false);
            }
            Err(e) => self.notify(trf!("Importation impossible : {e}", e = e), true),
        }
    }

    pub fn set_comparison(&mut self, left: &str, right: &str) {
        self.compare.texts = [left.into(), right.into()];
        self.compare.job.touch();
    }
    pub fn comparison(&self) -> (&[String; 2], usize) {
        (&self.compare.texts, self.compare.diff.blocks.len())
    }

    fn notify(&mut self, text: impl Into<String>, error: bool) {
        let secs = if error { 9 } else { 3 };
        self.toast = Some(Toast { text: text.into(), error, until: Instant::now() + Duration::from_secs(secs) });
    }

    /// Une liste ou une option a changé : recalculer et enregistrer.
    fn changed(&mut self) {
        self.job.touch();
        self.touch_save();
    }

    fn touch_save(&mut self) {
        self.unsaved = Some(Instant::now() + Duration::from_millis(700));
    }

    fn save(&mut self) {
        self.unsaved = None;
        self.saved_settings = self.settings.clone();
        if let Err(e) = self.store.save(&self.settings, &self.workspaces, self.active) {
            self.notify(trf!("Enregistrement impossible : {e}", e = e), true);
        }
    }

    fn look<'a>(&self, theme: &'a Theme) -> Look<'a> {
        let s = &self.settings;
        Look { theme, font_size: s.font_size, wrap: s.wrap, numbers: s.line_numbers, highlight: s.highlight }
    }

    // ------------------------------------------------------------------ image

    pub fn frame(&mut self, ctx: &Context) {
        if lang::set(&self.settings.language) {
            self.job.touch(); // les libellés et la note suivent la langue
        }
        let system_dark = ctx.input(|i| i.raw.system_theme) != Some(egui::Theme::Light);
        let theme = Theme::new(&self.settings, system_dark);
        if self.theme_key != Some(theme.dark) {
            self.theme_key = Some(theme.dark);
            // Même préférence dans les deux thèmes d'egui : le nôtre décide.
            ctx.set_theme(if theme.dark { egui::Theme::Dark } else { egui::Theme::Light });
            theme.apply(ctx);
            let title = if theme.dark { egui::SystemTheme::Dark } else { egui::SystemTheme::Light };
            ctx.send_viewport_cmd(egui::ViewportCommand::SetTheme(title));
        }
        if ctx.input(|i| !i.raw.events.is_empty()) && !self.idle_too_long() {
            self.last_activity = Instant::now();
        }
        self.receive();
        self.shortcuts(ctx);
        self.dropped_files(ctx);

        ctx.layer_painter(egui::LayerId::background()).rect_filled(ctx.content_rect(), 0.0, theme.back);
        self.top_bar(ctx, &theme);
        self.status_bar(ctx, &theme);
        self.find_bar(ctx, &theme);
        if self.mode == Mode::Anonymize {
            self.viewing = None;
        }
        if self.shows_panels() {
            self.side_panel(ctx, &theme);
        }
        if self.mode == Mode::Anonymize {
            self.tool_window(ctx, &theme);
        }
        let central = Frame::new().fill(theme.back).inner_margin(self.center_margin());
        egui::CentralPanel::default().frame(central).show(ctx, |ui| match self.mode {
            Mode::Anonymize => self.anonymize_view(ui, &theme),
            Mode::Compare => self.compare_view(ui, &theme),
        });
        self.show_modal(ctx, &theme);

        self.close_or_hide(ctx);
        // eframe montre la fenêtre après la première image : la masquer à la suivante.
        if self.hide_at_start {
            if ctx.cumulative_frame_nr() >= 1 {
                self.hide_at_start = false;
                crate::tray::hide_own();
            } else {
                ctx.request_repaint();
            }
        }
        if self.settings != self.saved_settings && self.unsaved.is_none() {
            self.touch_save();
        }
        self.start_jobs(ctx);
        self.auto_ai(ctx);
        self.sync_gateway(ctx);
        self.timers(ctx);
        self.protect_copies(ctx);
    }

    fn shows_panels(&self) -> bool {
        self.mode == Mode::Anonymize || self.viewing.is_some()
    }

    /// Montre un échange avant et après, différences surlignées.
    pub fn view_exchange(&mut self, e: &Exchange) {
        let names = match e.to_model {
            true => [tr("Reçu de l'outil"), tr("Anonymisé, pour le modèle")],
            false => [tr("Reçu du modèle"), tr("Restauré, pour l'outil")],
        };
        self.compare.names = names.map(|n| format!("{n} · {}", e.source));
        self.set_comparison(&e.before, &e.after);
        (self.mode, self.viewing) = (Mode::Compare, Some(e.id));
    }

    /// Accès direct pour les tests et les captures.
    pub fn journal(&self) -> &Journal {
        &self.journal
    }

    fn center_margin(&self) -> Margin {
        let g = theme::GAP as i8;
        let rail = self.shows_panels();
        Margin { left: if rail { 0 } else { g }, right: g, top: 0, bottom: 0 }
    }

    /// Ctrl+C dans un champ passe aussi par la copie privée.
    fn protect_copies(&mut self, ctx: &Context) {
        let mut texts = vec![];
        ctx.output_mut(|o| {
            o.commands.retain(|c| match c {
                egui::OutputCommand::CopyText(t) => {
                    texts.push(t.clone());
                    false
                }
                _ => true,
            })
        });
        if let Some(t) = texts.pop() {
            self.copy(&t, None);
        }
    }

    fn copy(&mut self, text: &str, message: Option<&str>) {
        match clipboard::copy(text) {
            Some(seq) => {
                let delay = Duration::from_secs(self.settings.clear_delay.max(5).into());
                self.clip = Some((seq, Instant::now() + delay));
                if let Some(m) = message {
                    self.notify(m, false);
                }
            }
            None => self.notify(tr("Copie impossible : presse-papiers occupé par une autre application"), true),
        }
    }

    fn timers(&mut self, ctx: &Context) {
        let now = Instant::now();
        if self.idle_too_long() {
            self.lock(ctx);
        }
        if self.unsaved.is_some_and(|t| t <= now) {
            self.save();
        }
        if self.history_due.is_some_and(|t| t <= now) {
            self.record_history();
        }
        if self.toast.as_ref().is_some_and(|t| t.until <= now) {
            self.toast = None;
        }
        if self.settings.clear_clipboard {
            if let Some((seq, _)) = self.clip.filter(|c| c.1 <= now) {
                self.clip = None;
                if clipboard::clear_if_ours(seq) {
                    self.notify(tr("Presse-papiers vidé"), false);
                }
            }
        }
        let clip = self.clip.filter(|_| self.settings.clear_clipboard).map(|c| c.1);
        let lock = self.lock_at();
        let next = [lock, self.unsaved, self.history_due, self.toast.as_ref().map(|t| t.until), clip];
        if let Some(t) = next.into_iter().flatten().min() {
            ctx.request_repaint_after(t.saturating_duration_since(now) + Duration::from_millis(5));
        }
    }

    fn protection(&self) -> Protection {
        self.store.protection(&self.settings, &self.workspaces)
    }

    fn lock_at(&self) -> Option<Instant> {
        let minutes = u64::from(self.settings.lock_after);
        (minutes > 0 && self.protection() == Protection::Sealed).then(|| self.last_activity + Duration::from_secs(minutes * 60))
    }

    fn idle_too_long(&self) -> bool {
        self.lock_at().is_some_and(|t| t <= Instant::now())
    }

    /// Fait comme si la dernière action datait d'autant (tests).
    pub fn age(&mut self, by: Duration) {
        self.last_activity = self.last_activity.checked_sub(by).expect("machine démarrée depuis assez longtemps");
    }

    pub fn set_pin(&mut self, current: &str, pin: &str) -> Result<(), String> {
        self.store.set_pin(current, pin)
    }

    pub fn is_locked(&self) -> bool {
        self.store.is_locked()
    }

    /// Ferme le coffre : la session reste en mémoire, chiffrée, et revient avec le PIN.
    pub fn lock(&mut self, ctx: &Context) {
        if self.protection() != Protection::Sealed {
            return;
        }
        self.record_history();
        let c = &self.compare;
        let extra = c.texts.iter().chain(&c.names).cloned().collect();
        let saved = self.store.lock(&mut self.settings, &self.workspaces, self.active, extra);
        (self.toast, self.find) = (None, None);
        if let Err(e) = saved {
            self.notify(trf!("Enregistrement impossible : {e}", e = e), true);
        }
        if !self.store.is_locked() {
            return; // chiffrement refusé par Windows : mieux vaut garder la session que la perdre
        }
        self.workspaces.iter_mut().for_each(Workspace::wipe);
        self.workspaces = vec![Workspace::new(crate::model::DEFAULT_NAME)];
        self.compare.wipe();
        self.viewing = None;
        self.activate(0);
        self.compare.job.generation += 1;
        (self.unsaved, self.history_due, self.saved_settings) = (None, None, self.settings.clone());
        // Copies d'egui pour « Annuler ».
        ctx.data_mut(|d| d.remove_by_type::<egui::text_edit::TextEditState>());
        self.modal = Some(Modal::unlock());
    }

    fn restore_comparison(&mut self, extra: Vec<String>) {
        if self.compare.texts.iter().any(|t| !t.is_empty()) {
            return;
        }
        if let Ok([a, b, c, d]) = <[String; 4]>::try_from(extra) {
            (self.compare.texts, self.compare.names) = ([a, b], [c, d]);
            self.compare.job.touch();
        }
    }

    pub fn close(&mut self) {
        self.record_history();
        self.save();
        if let Some((seq, _)) = self.clip.filter(|_| self.settings.clear_clipboard) {
            clipboard::clear_if_ours(seq);
        }
    }

    fn record_history(&mut self) {
        if self.history_due.take().is_none() {
            return;
        }
        let w = self.ws();
        let (text, forward) = (if w.from_left { w.left.clone() } else { w.right.clone() }, w.from_left);
        w.push_history(&text, forward);
        if w.remember.history {
            self.touch_save();
        }
    }

    // ------------------------------------------------------------------ calculs

    pub fn is_idle(&self) -> bool {
        let quiet = |j: &Job| !j.stale && !j.running;
        quiet(&self.job) && (self.mode != Mode::Compare || quiet(&self.compare.job)) && !self.ai.running
    }

    pub fn ai_proposals(&self) -> Vec<(&str, &str)> {
        self.ai.proposals.iter().map(|k| (k.find.as_str(), k.replace.as_str())).collect()
    }

    /// Analyse le texte d'origine, dans un fil séparé (quelques secondes).
    pub fn start_ai(&mut self, ctx: &Context) {
        let w = &self.workspaces[self.active];
        if self.ai.running || !w.from_left || w.left.trim().is_empty() {
            return;
        }
        self.ai.running = true;
        self.ai.due = None;
        let hash = fingerprint(&w.left);
        self.ai.analyzed = hash;
        if !self.settings.ai.analysis {
            self.tool = Some(Tool::Review); // lancée à la main : montrer le résultat
        }
        let (text, tx, ctx) = (w.left.clone(), self.tx.clone(), ctx.clone());
        let (models, settings) = (self.models.clone(), self.settings.ai.clone());
        std::thread::spawn(move || {
            let _ = tx.send(Done::Ai(crate::ai::run(&models, &text, &settings), hash));
            ctx.request_repaint();
        });
    }

    /// « Analyse IA » : relancer l'analyse peu après chaque changement du texte d'origine.
    fn auto_ai(&mut self, ctx: &Context) {
        if !self.settings.ai.analysis {
            self.ai.due = None;
            return;
        }
        let w = &self.workspaces[self.active];
        let hash = fingerprint(&w.left);
        if !w.from_left || w.left.trim().is_empty() || hash == self.ai.analyzed {
            self.ai.due = None;
            return;
        }
        let now = Instant::now();
        // Compté depuis la dernière frappe : un texte qui change repousse l'analyse.
        if self.ai.due_for != hash {
            (self.ai.due, self.ai.due_for) = (Some(now + AI_DELAY), hash);
        }
        let due = *self.ai.due.get_or_insert(now + AI_DELAY);
        if due <= now && self.ai_ready() && !self.job.running {
            self.start_ai(ctx);
        } else {
            // Sans cette demande, aucune image ne viendrait tant que rien ne bouge.
            ctx.request_repaint_after(due.saturating_duration_since(now).max(Duration::from_millis(100)));
        }
    }

    /// Réglages à jour pour la passerelle, lancée au besoin ; au plus deux fois par seconde.
    pub(crate) fn sync_gateway(&mut self, ctx: &Context) {
        let port = self.settings.gateway.port;
        if self.gateway.server.as_ref().is_some_and(|g| g.port != port) {
            self.restart_gateway();
        }
        if self.gateway.server.is_none() && !self.gateway.stopped {
            self.gateway.run += 1;
            let (tx, c, run) = (std::sync::Mutex::new(self.tx.clone()), ctx.clone(), self.gateway.run);
            let log = move |error, line| {
                let _ = tx.lock().unwrap_or_else(std::sync::PoisonError::into_inner).send(Done::Gateway(run, error, line));
                c.request_repaint();
            };
            match gateway::Gateway::start(port, self.models.clone(), self.journal.clone(), log) {
                Ok(g) => {
                    (self.gateway.server, self.gateway.next_sync, self.gateway.synced) = (Some(g), None, false);
                    (self.gateway.status, self.gateway.error) = (trf!("À l'écoute sur {url}", url = crate::tools::base_url(port)), false);
                }
                Err(e) => (self.gateway.stopped, self.gateway.status, self.gateway.error) = (true, e, true),
            }
        }
        let now = Instant::now();
        if let Some(t) = self.gateway.next_sync.filter(|t| *t > now) {
            ctx.request_repaint_after(t - now);
            return;
        }
        self.gateway.next_sync = Some(now + Duration::from_millis(500));
        // Coffre fermé : les listes ne sont plus en mémoire. Celles déjà données restent en
        // service (Caviar en arrière-plan) ; jamais données, rien ne passe.
        if self.store.is_locked() && self.gateway.synced {
            return;
        }
        let control = self.control();
        if let Some(g) = &mut self.gateway.server {
            g.apply(&control);
            self.gateway.synced |= control.ready;
        }
    }

    /// Relance la passerelle (port changé, ou après un échec).
    fn restart_gateway(&mut self) {
        self.gateway.server = None;
        (self.gateway.stopped, self.gateway.requests) = (false, 0);
    }

    fn control(&self) -> gateway::Control {
        let folders = |l: &[String]| -> Vec<String> { l.iter().map(|p| p.trim().to_owned()).filter(|p| !p.is_empty()).collect() };
        let (s, w) = (&self.settings, &self.workspaces[self.active]);
        gateway::Control {
            ready: !self.store.is_locked(),
            anonymize: s.gateway.enabled,
            allow_binary: s.gateway.allow_binary,
            messages_only: s.gateway.messages_only,
            discussions: s.gateway.discussions,
            restore_display: s.gateway.restore_display,
            keywords: w.keywords.clone(),
            detectors: w.detectors.iter().map(Into::into).collect(),
            options: crate::engine::Options { strict: s.gateway.strict || w.options.strict, ..w.options.clone() },
            exclusions: s.exclusions.clone(),
            ai: s.ai.analysis.then(|| s.ai.clone()),
            projects: folders(&s.gateway.projects),
            excluded_projects: folders(&s.gateway.excluded_projects),
        }
    }

    /// Ne garder que les propositions encore en clair dans le texte anonymisé et ni mots-clés,
    /// ni exclusions.
    fn filter_proposals(&mut self) {
        let w = &self.workspaces[self.active];
        if !w.from_left {
            self.ai.proposals.clear();
            return;
        }
        let out = w.right.to_lowercase();
        let excluded = |v: &str| self.settings.exclusions.iter().any(|e| e.eq_ignore_ascii_case(v));
        let known = |v: &str| w.keywords.iter().any(|k| k.find.eq_ignore_ascii_case(v));
        self.ai.proposals.retain(|p| out.contains(&p.find.to_lowercase()) && !known(&p.find) && !excluded(&p.find));
    }

    /// Ajoute une proposition aux mots-clés, avec un remplaçant libre.
    pub fn accept_proposal(&mut self, i: usize) {
        let p = self.ai.proposals.remove(i);
        let w = &self.workspaces[self.active];
        let replace = crate::ai::free_replacement(&p.replace, &w.keywords, |t| w.left.contains(t) || w.right.contains(t));
        self.add_keyword(p.find, replace);
    }

    fn start_jobs(&mut self, ctx: &Context) {
        if self.job.stale && !self.job.running && (self.settings.live || self.run_now.is_some()) {
            if let Some(forward) = self.run_now.take() {
                self.ws().from_left = forward;
            }
            self.job.stale = false;
            let w = &self.workspaces[self.active];
            let forward = w.from_left;
            let src = if forward { w.left.clone() } else { w.right.clone() };
            let (keywords, detectors, options) = (w.keywords.clone(), w.detectors.clone(), w.options.clone());
            let mut mapping = w.mapping.clone();
            let exclusions: HashSet<String> = self.settings.exclusions.iter().map(|e| e.to_lowercase()).collect();
            let generation = self.job.generation;
            let size = src.len();
            // Mêmes remplaçants que les hooks et la passerelle : un texte anonymisé ici, modifié
            // puis collé dans un outil d'IA, y est reconnu et restauré.
            let proxy = self.gateway.server.as_ref().map(|g| g.proxy.clone());
            let work = move || {
                let req = Request { keywords: &keywords, detectors: &detectors, exclusions: &exclusions, options: &options };
                let (out, suspects) = if forward {
                    let mut shared = proxy.as_ref().map(|p| p.mapping.lock().unwrap_or_else(std::sync::PoisonError::into_inner));
                    if let Some(s) = &shared {
                        // Seulement les valeurs de ce texte : un espace ne reçoit pas celles d'un autre.
                        mapping.adopt(s, |v| src.contains(v));
                    }
                    let out = engine::anonymize(&src, &req, &mut mapping);
                    if let Some(s) = &mut shared {
                        s.adopt(&mapping, |_| true);
                    }
                    drop(shared);
                    let s = engine::leftovers(&out, &req, &mapping);
                    (out, s)
                } else {
                    (engine::restore(&src, &req, &mapping), vec![])
                };
                let rows = engine::summary(&src, &out);
                Done::Text { generation, src, forward, out, mapping, rows, suspects }
            };
            self.job.running = true;
            self.launch(ctx, size, work);
        }
        if self.mode == Mode::Compare && self.compare.job.stale && !self.compare.job.running {
            let c = &mut self.compare;
            (c.job.stale, c.job.running) = (false, true);
            let (generation, [a, b], ignore) = (c.job.generation, c.texts.clone(), self.settings.ignore);
            let size = a.len() + b.len();
            self.launch(ctx, size, move || Done::Diff { generation, diff: crate::diff::compare(&a, &b, ignore) });
        }
    }

    fn launch(&mut self, ctx: &Context, size: usize, work: impl FnOnce() -> Done + Send + 'static) {
        if size < INLINE_LIMIT {
            let done = work();
            self.finish(done);
            ctx.request_repaint();
            return;
        }
        let (tx, ctx) = (self.tx.clone(), ctx.clone());
        std::thread::spawn(move || {
            let _ = tx.send(work());
            ctx.request_repaint();
        });
    }

    fn receive(&mut self) {
        while let Ok(d) = self.rx.try_recv() {
            self.finish(d);
        }
    }

    fn finish(&mut self, done: Done) {
        match done {
            Done::Diff { generation, diff } => {
                self.compare.job.running = false;
                if generation == self.compare.job.generation {
                    self.compare.set(diff);
                }
            }
            Done::Ai(result, hash) => {
                self.ai.running = false;
                let auto = self.settings.ai.analysis;
                match result {
                    // Texte changé pendant l'analyse : une autre suit.
                    Ok(_) if auto && hash != fingerprint(&self.workspaces[self.active].left) => {}
                    Ok(found) => {
                        self.ai.proposals = found;
                        self.filter_proposals();
                        let n = self.ai.proposals.len();
                        if !auto || n > 0 {
                            let text = if n == 0 { tr("Analyse par IA : aucun nom de plus").to_owned() } else { trf!("Analyse par IA : {n} à vérifier", n = n) };
                            self.notify(text, false);
                        }
                    }
                    Err(e) => self.notify(e, true),
                }
            }
            Done::Gateway(run, error, line) if run == self.gateway.run => {
                self.gateway.requests += u32::from(!error && line.starts_with('/'));
                (self.gateway.status, self.gateway.error) = (line, error);
            }
            Done::Gateway(..) => {}
            Done::Hotkey(error, text) => self.notify(text, error),
            Done::Text { generation, src, forward, out, mapping, rows, suspects } => {
                self.job.running = false;
                if generation != self.job.generation {
                    return; // l'entrée a changé entre-temps : un nouveau calcul suit
                }
                self.counts = [Kind::Ip, Kind::Keyword, Kind::Detection].map(|k| out.count(k));
                (self.rows, self.suspects) = (rows, suspects);
                let marks = |dst: bool| {
                    let one = |(link, s): (usize, &engine::Span)| Mark {
                        range: if dst { s.dst.clone() } else { s.src.clone() },
                        paint: Paint::Token(s.kind),
                        link,
                    };
                    out.spans.iter().enumerate().map(one).filter(|m| !m.range.is_empty()).collect::<Vec<_>>()
                };
                let (from, to) = if forward { (0, 1) } else { (1, 0) };
                self.editors[from].set_marks(&src, marks(false));
                self.editors[to].set_marks(&out.text, marks(true));
                let w = self.ws();
                w.mapping = mapping;
                let target = if forward { &mut w.right } else { &mut w.left };
                *target = out.text;
                let remember = w.remember.mapping;
                self.filter_proposals();
                if remember {
                    self.touch_save();
                }
                self.history_due = Some(Instant::now() + Duration::from_millis(2500));
                if self.copy_when_done || self.settings.auto_copy && !src.is_empty() {
                    self.copy_when_done = false;
                    let w = self.ws();
                    let text = if forward { w.right.clone() } else { w.left.clone() };
                    self.copy(&text, Some(if forward { tr("Texte anonymisé copié") } else { tr("Texte restauré copié") }));
                }
            }
        }
    }

    /// Bouton ou raccourci : calcule dans le sens demandé, puis copie.
    pub fn run(&mut self, forward: bool) {
        self.run_now = Some(forward);
        self.copy_when_done = true;
        self.job.touch();
    }

    fn activate(&mut self, i: usize) {
        self.record_history();
        self.active = i;
        self.editors = Default::default();
        (self.rows, self.suspects, self.counts, self.linked) = (vec![], vec![], [0; 3], None);
        self.ai.proposals.clear();
        self.panels = Default::default();
        self.changed();
    }

    // ------------------------------------------------------------------ clavier et fichiers

    fn shortcuts(&mut self, ctx: &Context) {
        if self.modal.is_some() {
            return;
        }
        self.find_keys(ctx);
        let hit = |m: Modifiers, k: Key| ctx.input_mut(|i| i.consume_key(m, k));
        let ctrl = Modifiers::COMMAND;
        if self.mode == Mode::Anonymize {
            if hit(ctrl | Modifiers::SHIFT, Key::Enter) {
                self.run(false);
            } else if hit(ctrl, Key::Enter) {
                self.run(true);
            }
            for (p, _, key) in PANELS {
                if hit(Modifiers::ALT, key) {
                    self.toggle_panel(p);
                }
            }
            if hit(ctrl, Key::K) {
                self.toggle_panel(self.last_panel);
            }
        } else if hit(Modifiers::SHIFT, Key::F7) {
            self.compare.step(-1);
        } else if hit(Modifiers::NONE, Key::F7) {
            self.compare.step(1);
        }
        if hit(ctrl, Key::Num1) {
            self.mode = Mode::Anonymize;
        }
        if hit(ctrl, Key::Num2) {
            self.mode = Mode::Compare;
        }
        if hit(ctrl, Key::L) {
            self.lock(ctx);
        }
        if hit(ctrl, Key::Comma) {
            self.open_settings();
        }
    }

    fn toggle_panel(&mut self, p: Panel) {
        self.last_panel = p;
        self.panel = if self.panel == Some(p) { None } else { Some(p) };
        if p != Panel::History {
            self.mode = Mode::Anonymize; // les autres panneaux n'ont de sens que là
        }
    }

    fn dropped_files(&mut self, ctx: &Context) {
        let paths: Vec<_> = ctx.input(|i| i.raw.dropped_files.iter().filter_map(|f| f.path.clone()).collect());
        match paths.as_slice() {
            [] => {}
            [one] => {
                let x = ctx.input(|i| i.pointer.latest_pos()).map_or(0.0, |p| p.x);
                let side = if x > ctx.content_rect().center().x { Side::Right } else { Side::Left };
                self.load(one, side);
            }
            [a, b, ..] => {
                self.mode = Mode::Compare;
                self.load(a, Side::Left);
                self.load(b, Side::Right);
            }
        }
    }

    pub fn load(&mut self, path: &Path, side: Side) {
        let name = path.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
        let read = std::fs::metadata(path).and_then(|m| {
            if m.len() > FILE_LIMIT {
                return Err(std::io::Error::other(tr("plus de 50 Mo")));
            }
            std::fs::read(path)
        });
        match read {
            Ok(b) => self.set_text(side, decode(&b), Some(name)),
            Err(e) => self.notify(trf!("{name} : ouverture impossible ({e})", name = name, e = e), true),
        }
    }

    pub fn set_text(&mut self, side: Side, text: String, name: Option<String>) {
        match self.mode {
            Mode::Compare => {
                self.compare.texts[side.i()] = text;
                self.compare.names[side.i()] = name.unwrap_or_default();
                self.compare.job.touch();
            }
            Mode::Anonymize => {
                self.record_history();
                let w = self.ws();
                w.from_left = side == Side::Left;
                *if w.from_left { &mut w.left } else { &mut w.right } = text;
                self.job.touch();
            }
        }
    }

    fn text(&self, side: Side) -> &str {
        let w = &self.workspaces[self.active];
        match (self.mode, side) {
            (Mode::Compare, _) => &self.compare.texts[side.i()],
            (_, Side::Left) => &w.left,
            (_, Side::Right) => &w.right,
        }
    }

    // ------------------------------------------------------------------ barres

    fn top_bar(&mut self, ctx: &Context, t: &Theme) {
        let frame = Frame::new().fill(t.back).inner_margin(Margin::symmetric(8, 6));
        egui::TopBottomPanel::top("top").frame(frame).show_separator_line(false).exact_height(40.0).show(ctx, |ui| {
            let full = ui.max_rect();
            ui.horizontal_centered(|ui| {
                if self.mode == Mode::Anonymize {
                    self.workspace_menu(ui, t);
                }
            });
            let mid = Rect::from_center_size(full.center(), vec2(270.0, 28.0));
            ui.scope_builder(UiBuilder::new().max_rect(mid), |ui| {
                ui.with_layout(egui::Layout::top_down(egui::Align::Center), |ui| {
                    segmented(ui, t, &mut self.mode, &[(Mode::Anonymize, tr("Anonymisation")), (Mode::Compare, tr("Comparaison"))]);
                });
            });
            let right = Rect::from_min_max(egui::pos2(mid.right() + 8.0, full.top()), full.max);
            ui.scope_builder(UiBuilder::new().max_rect(right), |ui| {
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    if icon_button(ui, t, icon::GEAR, tr("Réglages (Ctrl+,)"), false).clicked() {
                        self.open_settings();
                    }
                    ui.add_space(6.0);
                    self.ai_switches(ui, t);
                    ui.add_space(10.0);
                    // Fenêtre étroite : l'icône seule.
                    let label = tr("Configurer les outils");
                    let font = egui::FontId::proportional(13.0);
                    let need = ui.painter().layout_no_wrap(label.to_owned(), font, t.text).size().x + 24.0;
                    let clicked = match ui.available_width() >= need {
                        true => widgets::primary(ui, t, label).clicked(),
                        false => icon_button(ui, t, icon::LINK, label, true).clicked(),
                    };
                    if clicked {
                        self.open_tools();
                    }
                });
            });
        });
    }

    /// « Passerelle IA » et « Analyse IA », de droite à gauche.
    fn ai_switches(&mut self, ui: &mut Ui, t: &Theme) {
        let g = &self.gateway;
        let dot = match () {
            _ if g.error || g.server.is_none() => t.warn,
            _ if self.settings.gateway.enabled => t.good(),
            _ => t.muted,
        };
        let mode = match self.settings.gateway.enabled {
            true => tr("requêtes anonymisées, réponses restaurées"),
            false => tr("coupée : les requêtes passent telles quelles"),
        };
        let tip = format!(
            "{}\n{mode}\n{}",
            crate::tools::base_url(self.settings.gateway.port),
            trf!("{n} requêtes · {status}", n = g.requests, status = g.status)
        );
        let r = bar_switch(ui, t, &mut self.settings.gateway.enabled, tr("Passerelle IA"), Some(dot));
        if r.on_hover_text(tip).changed() && self.gateway.stopped {
            self.restart_gateway(); // échec au lancement (port pris…) : un nouvel essai
        }
        ui.add_space(10.0);
        let tip = tr("Analyser le texte d'origine avec le modèle choisi dans les réglages, après chaque changement ; et chaque requête de la passerelle");
        let on = self.settings.ai.analysis;
        let r = bar_switch(ui, t, &mut self.settings.ai.analysis, tr("Analyse IA"), None);
        if r.on_hover_text(tip).changed() && !on {
            self.ai.analyzed = 0; // analyser le texte déjà présent
        }
    }

    fn workspace_menu(&mut self, ui: &mut Ui, t: &Theme) {
        let name = format!("{}  ", shown_name(&self.workspaces[self.active]));
        let label = (RichText::new(name).family(theme::bold()), RichText::new(icon::DOWN).font(egui::FontId::new(8.0, theme::icons())));
        let button = egui::Button::new(label).fill(egui::Color32::TRANSPARENT).stroke(Stroke::NONE);
        let mut go = None;
        egui::containers::menu::MenuButton::from_button(button).ui(ui, |ui| {
            ui.set_min_width(210.0);
            for (i, w) in self.workspaces.iter().enumerate() {
                if ui.selectable_label(i == self.active, shown_name(w)).clicked() {
                    go = Some(i);
                    ui.close();
                }
            }
            ui.separator();
            let current = shown_name(&self.workspaces[self.active]).to_owned();
            if ui.button(tr("Nouvel espace…")).clicked() {
                self.modal = Some(Modal::name(modals::Naming::New, ""));
            }
            if ui.button(tr("Dupliquer…")).clicked() {
                self.modal = Some(Modal::name(modals::Naming::Duplicate, &trf!("{name} (copie)", name = current)));
            }
            if ui.button(tr("Renommer…")).clicked() {
                self.modal = Some(Modal::name(modals::Naming::Rename, &current));
            }
            ui.separator();
            if ui.button(tr("Exporter les listes…")).clicked() {
                self.open_export();
            }
            if ui.button(tr("Importer des listes…")).clicked() {
                if let Some(p) = rfd::FileDialog::new().add_filter("JSON", &["json"]).pick_file() {
                    self.import_lists(&p);
                }
            }
            ui.separator();
            if self.workspaces.len() > 1 && ui.button(RichText::new(tr("Supprimer…")).color(t.warn)).clicked() {
                self.modal = Some(Modal::DeleteWorkspace);
            }
        });
        if let Some(i) = go.filter(|i| *i != self.active) {
            self.activate(i);
        }
    }

    fn status_bar(&mut self, ctx: &Context, t: &Theme) {
        let frame = Frame::new().fill(t.back).inner_margin(Margin::symmetric(10, 3));
        egui::TopBottomPanel::bottom("status").frame(frame).show_separator_line(false).exact_height(28.0).show(ctx, |ui| {
            ui.horizontal_centered(|ui| {
                match self.mode {
                    Mode::Anonymize => self.anonymize_status(ui, t),
                    Mode::Compare => self.compare_status(ui, t),
                }
                // Au milieu de la fenêtre, ou juste après le contenu de gauche s'il va plus loin.
                let width = 2.0 * 22.0 + ui.spacing().item_spacing.x;
                ui.add_space((ui.ctx().content_rect().center().x - width / 2.0 - ui.cursor().left()).max(0.0));
                let s = &mut self.settings;
                for (on, glyph, tip) in [
                    (&mut s.wrap, icon::WRAP, tr("Retour à la ligne automatique")),
                    (&mut s.line_numbers, icon::NUMBERS, tr("Numéros de ligne")),
                ] {
                    if bar_icon(ui, t, glyph, tip, *on).clicked() {
                        *on = !*on;
                    }
                }
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    let (text, color, tip) = match self.protection() {
                        _ if !self.store.is_writable() => (tr("Rien n'est enregistré"), t.warn, tr("Caviar est déjà ouvert ailleurs, ou son fichier est inaccessible")),
                        Protection::NotNeeded => ("", t.muted, ""),
                        Protection::NeedsPin => (tr("Listes non enregistrées · définir un PIN"), t.warn, tr("Sans PIN, mots-clés, espaces et exclusions sont perdus à la fermeture")),
                        Protection::Sealed => (tr("Coffre ouvert · verrouiller"), t.muted, tr("Données chiffrées par le PIN et le compte Windows (Ctrl+L)")),
                        Protection::Locked => (tr("Coffre fermé · ouvrir"), t.warn, tr("Cette session n'est pas enregistrée")),
                    };
                    if !text.is_empty() && link(ui, t, text, color).on_hover_text(tip).clicked() {
                        match self.protection() {
                            Protection::Locked => self.modal = Some(Modal::unlock()),
                            Protection::NeedsPin => self.modal = Some(Modal::new_pin(false)),
                            Protection::Sealed => self.lock(ctx),
                            _ => self.open_settings(),
                        }
                    }
                    if self.job.running || self.compare.job.running || self.ai.running {
                        ui.add(egui::Spinner::new().size(13.0).color(t.muted));
                    }
                    if let Some(m) = &self.toast {
                        let text = RichText::new(&m.text).size(12.0).color(if m.error { t.warn } else { t.text });
                        ui.add(egui::Label::new(text).truncate());
                    }
                });
            });
        });
    }

    fn anonymize_status(&mut self, ui: &mut Ui, t: &Theme) {
        let total: usize = self.counts.iter().sum();
        let on = self.tool == Some(Tool::Replacements);
        let verb = if self.workspaces[self.active].from_left { ("remplacement", "remplacements") } else { ("restauration", "restaurations") };
        if link(ui, t, &count(total, verb.0, verb.1), t.text).on_hover_text(tr("Afficher la liste")).clicked() {
            self.filter = None;
            self.tool = if on { None } else { Some(Tool::Replacements) };
        }
        let kinds = [
            (Kind::Ip, count(self.counts[0], "IP", "IP"), t.ip),
            (Kind::Keyword, count(self.counts[1], "mot-clé", "mots-clés"), t.keyword),
            (Kind::Detection, count(self.counts[2], "détection", "détections"), t.detection),
        ];
        for (kind, text, colors) in kinds {
            let selected = on && self.filter == Some(kind);
            if pill(ui, &text, colors, selected).clicked() {
                (self.tool, self.filter) = if selected { (None, None) } else { (Some(Tool::Replacements), Some(kind)) };
            }
        }
        let review = self.suspects.len() + self.ai.proposals.len();
        if review > 0 {
            let text = trf!("{n} à vérifier", n = review);
            let r = link(ui, t, &text, t.warn).on_hover_text(tr("Restés en clair, mais ressemblent à des noms"));
            if r.clicked() {
                self.tool = if self.tool == Some(Tool::Review) { None } else { Some(Tool::Review) };
            }
        }
        if self.ai_ready() {
            let r = link(ui, t, tr("Analyse par IA"), t.text).on_hover_text(tr("Chercher d'autres noms avec le modèle choisi dans les réglages"));
            if r.clicked() {
                self.start_ai(ui.ctx());
            }
        }
    }

    // ------------------------------------------------------------------ mode Anonymisation

    fn anonymize_view(&mut self, ui: &mut Ui, t: &Theme) {
        let [left, mid, right] = split(ui.available_rect_before_wrap(), 46.0);
        let mut hovered = None;
        for (side, rect) in [(Side::Left, left), (Side::Right, right)] {
            let i = side.i();
            let title = [tr("Original"), tr("Anonymisé")][i];
            let body = self.pane(ui, t, rect, side, title, "");
            let look = self.look(t);
            let w = &mut self.workspaces[self.active];
            let text = if i == 0 { &mut w.left } else { &mut w.right };
            let hint = [tr("Coller ou déposer ici le texte à anonymiser"), tr("Coller ici une réponse à restaurer")][i];
            let mut child = ui.new_child(UiBuilder::new().max_rect(body).id_salt(i));
            let id = Id::new(("anonymize", i));
            let out = self.editors[i].show(&mut child, id, text, &look, &[], self.linked, hint);
            hovered = hovered.or(out.hovered);
            if out.changed {
                // Changer de côté pilote efface l'autre texte : on l'archive avant.
                if w.from_left != (i == 0) {
                    let (other, forward) = if i == 0 { (w.right.clone(), false) } else { (w.left.clone(), true) };
                    w.push_history(&other, forward);
                    w.from_left = i == 0;
                }
                self.job.touch();
            }
            self.after_editor(out, i);
        }
        if hovered != self.linked {
            self.linked = hovered;
            ui.ctx().request_repaint();
        }

        let mut col = ui.new_child(UiBuilder::new().max_rect(Rect::from_center_size(mid.center(), vec2(32.0, 116.0))));
        col.spacing_mut().item_spacing.y = 8.0;
        let forward = self.workspaces[self.active].from_left;
        for (dir, glyph, tip) in [(true, icon::RIGHT, tr("Anonymiser et copier (Ctrl+Entrée)")), (false, icon::LEFT, tr("Restaurer et copier (Ctrl+Maj+Entrée)"))] {
            let (r, resp) = col.allocate_exact_size(vec2(32.0, 32.0), egui::Sense::click());
            resp.widget_info(|| egui::WidgetInfo::labeled(egui::WidgetType::Button, true, tip));
            let on = dir == forward;
            let fill = if on { if t.dark { egui::Color32::from_rgb(0x35, 0x74, 0xf0) } else { t.accent } } else { t.panel };
            let fill = if resp.hovered() { fill.lerp_to_gamma(t.text, 0.12) } else { fill };
            col.painter().rect(r, 8.0, fill, Stroke::new(1.0_f32, if on { fill } else { t.line }), egui::StrokeKind::Inside);
            let ink = if on { egui::Color32::WHITE } else { t.muted };
            col.painter().text(r.center(), egui::Align2::CENTER_CENTER, glyph, egui::FontId::new(13.0, theme::icons()), ink);
            if resp.on_hover_text(tip).clicked() {
                self.run(dir);
            }
        }
        col.add_space(2.0);
        col.vertical_centered(|ui| {
            if icon_button(ui, t, icon::COMPARE, tr("Comparer ces deux textes"), false).clicked() {
                let w = &self.workspaces[self.active];
                self.compare.texts = [w.left.clone(), w.right.clone()];
                self.compare.names = [tr("Original").into(), tr("Anonymisé").into()];
                self.compare.job.touch();
                self.mode = Mode::Compare;
            }
        });
    }

    fn after_editor(&mut self, out: EditorOut, i: usize) {
        if out.scrolled && self.settings.sync_scroll {
            let (line, k) = self.editors[i].anchor();
            let x = self.editors[i].offset().x;
            self.editors[1 - i].align(line, k, x);
        }
        match out.action {
            Some(MenuAction::AddKeyword(v)) => self.start_keyword(&v),
            Some(MenuAction::Exclude(v)) => self.exclude(&v),
            None => {}
        }
    }

    /// Valeur d'origine d'un élément choisi à droite, s'il a déjà été remplacé.
    fn original_of(&self, v: &str) -> String {
        let forward = self.workspaces[self.active].from_left;
        let hit = self.rows.iter().find(|r| if forward { r.after == v } else { r.before == v });
        hit.map_or_else(|| v.to_owned(), |r| if forward { r.before.clone() } else { r.after.clone() })
    }

    fn start_keyword(&mut self, v: &str) {
        let v = self.original_of(v);
        self.mode = Mode::Anonymize;
        self.panel = Some(Panel::Keywords);
        self.last_panel = Panel::Keywords;
        self.panels.begin_keyword(v);
    }

    fn exclude(&mut self, v: &str) {
        let v = self.original_of(v);
        if !self.settings.exclusions.iter().any(|e| e.eq_ignore_ascii_case(&v)) {
            self.settings.exclusions.push(v.clone());
            self.settings.exclusions.sort();
        }
        self.notify(trf!("« {v} » ne sera plus remplacé", v = v), false);
        self.changed();
    }

    /// caviar-ia présent, texte d'origine à analyser, pas d'analyse en cours.
    fn ai_ready(&self) -> bool {
        let w = &self.workspaces[self.active];
        !self.ai.running && w.from_left && !w.left.trim().is_empty()
    }

    fn add_keyword(&mut self, find: String, replace: String) {
        self.ws().keywords.push(Keyword { find, replace, on: true });
        self.changed();
    }

    /// Cadre et en-tête d'un volet ; rend la zone de l'éditeur.
    fn pane(&mut self, ui: &mut Ui, t: &Theme, rect: Rect, side: Side, title: &str, detail: &str) -> Rect {
        ui.painter().rect_filled(rect, CornerRadius::same(theme::RADIUS), t.edit);
        let head = Rect::from_min_size(rect.min, vec2(rect.width(), 34.0));
        ui.painter().hline(rect.x_range(), head.bottom(), Stroke::new(1.0_f32, t.line));
        let mut h = ui.new_child(UiBuilder::new().max_rect(head.shrink2(vec2(10.0, 3.0))).id_salt(("head", side.i())));
        h.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
            ui.spacing_mut().item_spacing.x = 2.0;
            if icon_button(ui, t, icon::CLOSE, &trf!("Vider : {title}", title = title), false).clicked() {
                self.set_text(side, String::new(), None);
            }
            if icon_button(ui, t, icon::SAVE, tr("Enregistrer sous…"), false).clicked() {
                self.export(side);
            }
            if icon_button(ui, t, icon::COPY, &trf!("Copier : {title}", title = title), false).clicked() {
                let text = self.text(side).to_owned();
                self.copy(&text, Some(tr("Copié, hors historique Windows")));
            }
            if icon_button(ui, t, icon::PASTE, tr("Remplacer par le presse-papiers"), false).clicked() {
                match clipboard::paste() {
                    Some(text) => self.set_text(side, text, None),
                    None => self.notify(tr("Le presse-papiers ne contient pas de texte"), true),
                }
            }
            if icon_button(ui, t, icon::OPEN, tr("Ouvrir un fichier…"), false).clicked() {
                if let Some(p) = rfd::FileDialog::new().pick_file() {
                    self.load(&p, side);
                }
            }
            ui.with_layout(egui::Layout::left_to_right(egui::Align::Center), |ui| {
                // Un seul texte : les deux tailles partagent la même ligne de base.
                let size = egui::TextStyle::Body.resolve(ui.style()).size;
                let format = |size, family, color| egui::TextFormat { valign: egui::Align::BOTTOM, ..egui::TextFormat::simple(egui::FontId::new(size, family), color) };
                let mut job = egui::text::LayoutJob::default();
                job.append(title, 0.0, format(size, theme::bold(), ui.visuals().text_color()));
                job.append(detail, 8.0, format(12.0, egui::FontFamily::Proportional, t.muted));
                ui.add(egui::Label::new(job).truncate());
            });
        });
        Rect::from_min_max(egui::pos2(rect.left(), head.bottom() + 1.0), rect.max - Vec2::splat(theme::RADIUS as f32 / 3.0))
    }

    fn export(&mut self, side: Side) {
        if let Some(p) = rfd::FileDialog::new().set_file_name(tr("texte.txt")).save_file() {
            match std::fs::write(&p, self.text(side)) {
                Ok(()) => self.notify(trf!("Enregistré : {path}", path = p.display()), false),
                Err(e) => self.notify(trf!("Enregistrement impossible : {e}", e = e), true),
            }
        }
    }
}

impl eframe::App for App {
    fn update(&mut self, ctx: &Context, _: &mut eframe::Frame) {
        self.frame(ctx);
    }
    fn on_exit(&mut self, _: Option<&eframe::glow::Context>) {
        self.close();
    }
}

/// Gauche, gouttière, droite.
fn split(r: Rect, gutter: f32) -> [Rect; 3] {
    let w = ((r.width() - gutter) / 2.0).floor();
    let (a, b) = (r.left() + w, r.right() - w);
    [
        Rect::from_min_max(r.min, egui::pos2(a, r.bottom())),
        Rect::from_min_max(egui::pos2(a, r.top()), egui::pos2(b, r.bottom())),
        Rect::from_min_max(egui::pos2(b, r.top()), r.max),
    ]
}

/// UTF-8, UTF-16 avec BOM, sinon Windows-1252 ; fins de ligne ramenées à « \n ».
pub fn decode(b: &[u8]) -> String {
    let utf16 = |b: &[u8], f: fn([u8; 2]) -> u16| {
        String::from_utf16_lossy(&b.as_chunks::<2>().0.iter().map(|p| f(*p)).collect::<Vec<_>>())
    };
    const HIGH: &str = "€\u{81}‚ƒ„…†‡ˆ‰Š‹Œ\u{8d}Ž\u{8f}\u{90}‘’“”•–—˜™š›œ\u{9d}žŸ";
    let s = match b {
        [0xEF, 0xBB, 0xBF, r @ ..] => String::from_utf8_lossy(r).into_owned(),
        [0xFF, 0xFE, r @ ..] => utf16(r, u16::from_le_bytes),
        [0xFE, 0xFF, r @ ..] => utf16(r, u16::from_be_bytes),
        _ => std::str::from_utf8(b).map(str::to_owned).unwrap_or_else(|_| {
            let high: Vec<char> = HIGH.chars().collect();
            b.iter().map(|c| if (0x80..0xA0).contains(c) { high[(c - 0x80) as usize] } else { *c as char }).collect()
        }),
    };
    s.replace("\r\n", "\n")
}

#[cfg(test)]
mod tests {
    #[test]
    fn decodes_windows_files() {
        assert_eq!(super::decode(b"\xe9t\xe9 \x80\r\nx"), "été €\nx");
        assert_eq!(super::decode(b"\xff\xfea\0\xe9\0"), "aé");
        assert_eq!(super::decode("\u{feff}é".as_bytes()), "é");
    }
}

#[cfg(test)]
mod shared_mapping_tests {
    use super::*;

    /// Un texte anonymisé dans la fenêtre, modifié puis collé dans un outil d'IA : la
    /// passerelle connaît ses jetons, et n'en redonne aucun à une autre valeur.
    #[test]
    fn the_window_and_the_gateway_share_replacements() {
        let ctx = Context::default();
        let dir = std::env::temp_dir().join(format!("caviar-shared-{}", std::process::id()));
        let mut app = App::new(&ctx, Store::load_from(dir.join("caviar.json")));
        app.settings.gateway.port = std::net::TcpListener::bind("127.0.0.1:0").unwrap().local_addr().unwrap().port();
        app.sync_gateway(&ctx);
        let proxy = app.gateway.server.as_ref().expect("passerelle").proxy.clone();
        let token = proxy.protect_text("user=paul", "test").unwrap();
        app.set_text(Side::Left, "user=marie from 10.1.2.3".into(), None);
        for _ in 0..4 {
            let _ = ctx.run(egui::RawInput::default(), |c| app.frame(c));
        }
        let right = app.workspace().right.lines().next().unwrap().to_owned();
        assert!(!right.contains("marie") && !right.contains(&token), "{right}");
        let edited = format!("Voir {right}");
        assert_eq!(proxy.protect_typed(&edited, "test").unwrap().0, edited);
        assert_eq!(proxy.restore_text(&edited), "Voir user=marie from 10.1.2.3");
        assert!(!app.workspace().mapping.tokens.entries().any(|(v, _)| v == "paul"), "valeur d'un autre texte");
        drop(app);
        let _ = std::fs::remove_dir_all(dir);
    }
}
