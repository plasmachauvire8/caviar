//! État enregistrable : réglages, espaces de travail, et leur fichier unique.
use crate::diff::Ignore;
use crate::engine::detectors::{self, Detector, StoredDetector};
use crate::engine::{Keyword, Mapping, Options};
use crate::vault::{Key, OpenError, Sealed};
use serde::{Deserialize, Serialize};
use std::path::PathBuf;
use std::time::{SystemTime, UNIX_EPOCH};
use zeroize::Zeroize;

#[derive(Clone, Copy, Debug, Default, PartialEq, Serialize, Deserialize)]
pub enum Style {
    #[default]
    Ilots,
    Plat,
    Zen,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Serialize, Deserialize)]
pub enum Tone {
    #[default]
    Systeme,
    Clair,
    Sombre,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Settings {
    pub style: Style,
    pub tone: Tone,
    pub live: bool,
    pub auto_copy: bool,
    pub sync_scroll: bool,
    pub highlight: bool,
    pub wrap: bool,
    pub line_numbers: bool,
    pub font_size: f32,
    pub clear_clipboard: bool,
    pub clear_delay: u32,
    pub exclusions: Vec<String>,
    pub ignore: Ignore,
}

impl Default for Settings {
    fn default() -> Self {
        Self {
            style: Style::default(),
            tone: Tone::default(),
            live: true,
            auto_copy: false,
            sync_scroll: true,
            highlight: true,
            wrap: false,
            line_numbers: true,
            font_size: 13.0,
            clear_clipboard: false,
            clear_delay: 30,
            exclusions: vec!["localhost".into()],
            ignore: Ignore::default(),
        }
    }
}

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq)]
pub struct HistoryItem {
    pub at: u64,
    pub text: String,
    /// Vrai : anonymisation (texte d'origine). Faux : restauration (texte anonymisé).
    pub forward: bool,
}

pub const HISTORY_MAX: usize = 100;

#[derive(Clone, Copy, Debug, Serialize, Deserialize, PartialEq)]
#[serde(default)]
pub struct Remember {
    pub keywords: bool,
    pub history: bool,
    pub mapping: bool,
}
impl Default for Remember {
    fn default() -> Self {
        Self { keywords: true, history: false, mapping: false }
    }
}

#[derive(Clone, Debug)]
pub struct Workspace {
    pub name: String,
    pub options: Options,
    pub remember: Remember,
    pub keywords: Vec<Keyword>,
    pub detectors: Vec<Detector>,
    pub mapping: Mapping,
    pub history: Vec<HistoryItem>,
    /// Textes en cours : en mémoire seulement, jamais écrits.
    pub left: String,
    pub right: String,
    /// Dernier côté saisi : c'est lui qui pilote la mise à jour en direct.
    pub from_left: bool,
}

pub const DEFAULT_NAME: &str = "Défaut";

impl Workspace {
    pub fn new(name: &str) -> Self {
        Self {
            name: name.into(),
            options: Options::default(),
            remember: Remember::default(),
            keywords: vec![],
            detectors: detectors::builtin(),
            mapping: Mapping::default(),
            history: vec![],
            left: String::new(),
            right: String::new(),
            from_left: true,
        }
    }

    /// Copie des listes et réglages, sans textes, historique ni correspondances.
    pub fn duplicate(&self, name: &str) -> Self {
        Self {
            options: self.options.clone(),
            remember: self.remember,
            keywords: self.keywords.clone(),
            detectors: self.detectors.clone(),
            ..Self::new(name)
        }
    }

    pub fn push_history(&mut self, text: &str, forward: bool) {
        if text.trim().is_empty() || self.history.last().is_some_and(|h| h.text == text && h.forward == forward) {
            return;
        }
        self.history.push(HistoryItem { at: now(), text: text.into(), forward });
        let extra = self.history.len().saturating_sub(HISTORY_MAX);
        self.history.drain(..extra);
    }
}

#[derive(Serialize, Deserialize)]
struct StoredWorkspace {
    name: String,
    #[serde(default)]
    options: Options,
    #[serde(default)]
    remember: Remember,
    #[serde(default)]
    detectors: Vec<StoredDetector>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    keywords: Vec<Keyword>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    history: Vec<HistoryItem>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    mapping: Option<Mapping>,
}

impl From<&Workspace> for StoredWorkspace {
    fn from(w: &Workspace) -> Self {
        let r = w.remember;
        Self {
            name: w.name.clone(),
            options: w.options.clone(),
            remember: r,
            detectors: w.detectors.iter().map(Into::into).collect(),
            keywords: if r.keywords { w.keywords.clone() } else { vec![] },
            history: if r.history { w.history.clone() } else { vec![] },
            mapping: (r.mapping && !w.mapping.is_empty()).then(|| w.mapping.clone()),
        }
    }
}

impl StoredWorkspace {
    fn load(self) -> Workspace {
        Workspace {
            options: self.options,
            remember: self.remember,
            keywords: self.keywords,
            detectors: detectors::merge(&self.detectors),
            mapping: self.mapping.unwrap_or_default(),
            history: self.history,
            ..Workspace::new(&self.name)
        }
    }

    /// Partie anodine, seule écrite en clair : ni nom, ni liste, ni motif, ni jeton saisi.
    fn harmless(mut self) -> Self {
        self.name = DEFAULT_NAME.into();
        self.keywords.clear();
        self.history.clear();
        self.mapping = None;
        self.detectors.retain(|d| d.custom.is_none());
        for (s, b) in self.detectors.iter_mut().zip(detectors::builtin()) {
            s.token = b.token;
        }
        self
    }
}

/// Quelque chose serait-il perdu en n'écrivant que la partie anodine ?
fn is_sensitive(w: &Workspace) -> bool {
    let json = |s: StoredWorkspace| serde_json::to_string(&s).unwrap_or_default();
    json(w.into()) != json(StoredWorkspace::from(w).harmless())
}

#[derive(Serialize, Deserialize)]
struct Workspaces {
    active: usize,
    list: Vec<StoredWorkspace>,
    #[serde(default)]
    exclusions: Vec<String>,
}

/// Essais de PIN ratés, écrits aussitôt pour survivre à un redémarrage.
#[derive(Clone, Copy, Debug, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct Guard {
    fails: u32,
    last: u64,
}
const FREE_TRIES: u32 = 10;

impl Guard {
    /// Secondes d'attente avant le prochain essai : 30 s, 1 min, 2 min… une heure au plus.
    pub fn wait(&self) -> u64 {
        if self.fails < FREE_TRIES {
            return 0;
        }
        let delay = (30u64 << (self.fails - FREE_TRIES).min(7)).min(3600);
        (self.last + delay).saturating_sub(now()).min(delay)
    }
}

#[derive(Default, Serialize, Deserialize)]
#[serde(default)]
struct File {
    settings: Settings,
    guard: Guard,
    #[serde(skip_serializing_if = "Option::is_none")]
    plain: Option<StoredWorkspace>,
    #[serde(skip_serializing_if = "Option::is_none")]
    vault: Option<Sealed>,
}

#[derive(Clone, Copy, PartialEq, Debug)]
pub enum Protection {
    /// Rien de sensible à enregistrer.
    NotNeeded,
    /// Données sensibles en mémoire seulement : aucun PIN défini.
    NeedsPin,
    Sealed,
    /// Coffre présent mais fermé : conservé tel quel.
    Locked,
}

pub struct Store {
    path: PathBuf,
    key: Option<Key>,
    /// Coffre du disque tant qu'il n'est pas ouvert.
    locked: Option<Sealed>,
    pub guard: Guard,
}

pub struct Loaded {
    pub store: Store,
    pub settings: Settings,
    pub workspaces: Vec<Workspace>,
    pub warning: Option<String>,
}

pub fn now() -> u64 {
    SystemTime::now().duration_since(UNIX_EPOCH).map_or(0, |d| d.as_secs())
}

/// À côté de l'exécutable si le fichier y est déjà (usage portable), sinon %APPDATA%\Caviar.
fn default_path() -> PathBuf {
    if let Some(d) = std::env::var_os("CAVIAR_HOME") {
        return PathBuf::from(d).join("caviar.json");
    }
    if let Some(p) = std::env::current_exe().ok().and_then(|e| e.parent().map(|d| d.join("caviar.json"))) {
        if p.exists() {
            return p;
        }
    }
    PathBuf::from(std::env::var_os("APPDATA").unwrap_or_default()).join("Caviar").join("caviar.json")
}

impl Store {
    pub fn load() -> Loaded {
        Self::load_from(default_path())
    }

    pub fn load_from(path: PathBuf) -> Loaded {
        let mut warning = None;
        let file = match std::fs::read_to_string(&path) {
            Ok(s) => serde_json::from_str::<File>(&s).unwrap_or_else(|e| {
                // Ne jamais écraser un fichier illisible : il est mis de côté.
                let aside = path.with_extension(format!("illisible-{}.json", now()));
                let _ = std::fs::rename(&path, &aside);
                warning = Some(format!("Réglages illisibles ({e}). Fichier conservé : {}", aside.display()));
                File::default()
            }),
            Err(_) => File::default(),
        };
        let workspaces = vec![file.plain.map_or_else(|| Workspace::new(DEFAULT_NAME), StoredWorkspace::load)];
        let store = Store { path, key: None, locked: file.vault, guard: file.guard };
        Loaded { store, settings: file.settings, workspaces, warning }
    }

    pub fn is_locked(&self) -> bool {
        self.locked.is_some()
    }

    pub fn protection(&self, settings: &Settings, ws: &[Workspace]) -> Protection {
        if self.locked.is_some() {
            Protection::Locked
        } else if self.key.is_some() {
            Protection::Sealed
        } else if ws.len() > 1 || ws.iter().any(is_sensitive) || settings.exclusions.iter().any(|e| e != "localhost") {
            Protection::NeedsPin
        } else {
            Protection::NotNeeded
        }
    }

    pub fn save(&self, settings: &Settings, ws: &[Workspace], active: usize) -> Result<(), String> {
        let mut file = File { settings: settings.clone(), guard: self.guard, ..Default::default() };
        if let Some(sealed) = &self.locked {
            file.vault = Some(sealed.clone());
        } else if let Some(key) = &self.key {
            let all = Workspaces { active, list: ws.iter().map(Into::into).collect(), exclusions: settings.exclusions.clone() };
            let mut json = serde_json::to_vec(&all).map_err(|e| e.to_string())?;
            let sealed = key.seal(&json);
            json.zeroize();
            file.vault = Some(sealed?);
        } else {
            file.plain = Some(StoredWorkspace::from(&ws[active]).harmless());
        }
        self.write(&mut file)
    }

    fn write(&self, file: &mut File) -> Result<(), String> {
        // Une exclusion est une valeur réelle : en clair, seulement celle d'origine.
        file.settings.exclusions.retain(|e| e == "localhost");
        let text = serde_json::to_string_pretty(file).map_err(|e| e.to_string())?;
        if let Some(d) = self.path.parent() {
            std::fs::create_dir_all(d).map_err(|e| e.to_string())?;
        }
        // Écriture puis renommage : une coupure ne laisse jamais un coffre tronqué.
        let tmp = self.path.with_extension("tmp");
        std::fs::write(&tmp, text).and_then(|_| std::fs::rename(&tmp, &self.path)).map_err(|e| e.to_string())
    }

    pub fn set_pin(&mut self, pin: &str) -> Result<(), String> {
        self.key = Some(Key::new(pin)?);
        Ok(())
    }

    /// Ouvre le coffre et rend (espaces, espace actif) ; les exclusions rejoignent les réglages.
    pub fn unlock(&mut self, pin: &str, settings: &mut Settings) -> Result<(Vec<Workspace>, usize), String> {
        let sealed = self.locked.clone().ok_or("coffre déjà ouvert")?;
        let wait = self.guard.wait();
        if wait > 0 {
            return Err(format!("Trop d'essais. Nouvel essai dans {} min {:02} s.", wait / 60, wait % 60));
        }
        match sealed.open(pin) {
            Ok((key, mut json)) => {
                let all: Workspaces = serde_json::from_slice(&json).map_err(|e| format!("Coffre illisible : {e}"))?;
                json.zeroize();
                for e in all.exclusions {
                    if !settings.exclusions.contains(&e) {
                        settings.exclusions.push(e);
                    }
                }
                self.key = Some(key);
                self.locked = None;
                self.guard = Guard::default();
                let mut list: Vec<_> = all.list.into_iter().map(StoredWorkspace::load).collect();
                if list.is_empty() {
                    list.push(Workspace::new(DEFAULT_NAME));
                }
                let active = all.active.min(list.len() - 1);
                Ok((list, active))
            }
            Err(OpenError::WrongPin) => {
                self.guard = Guard { fails: self.guard.fails + 1, last: now() };
                self.write(&mut File { settings: settings.clone(), guard: self.guard, vault: Some(sealed), plain: None })?;
                Err(match FREE_TRIES.saturating_sub(self.guard.fails) {
                    0 => "PIN incorrect.".into(),
                    n => format!("PIN incorrect. Essais avant temporisation : {n}."),
                })
            }
            Err(OpenError::Unreadable(e)) => Err(format!("Coffre illisible : {e}.")),
        }
    }
}
