//! État enregistrable : réglages, espaces de travail, et leur fichier unique.
use crate::diff::Ignore;
use crate::engine::detectors::{self, Detector, StoredDetector};
use crate::engine::{Keyword, Mapping, Options};
use crate::lang::tr;
use crate::trf;
use crate::vault::{Key, OpenError, Sealed};
use serde::{Deserialize, Serialize};
use std::io::{ErrorKind, Write};
use std::os::windows::fs::OpenOptionsExt;
use std::path::{Path, PathBuf};
use std::time::{SystemTime, UNIX_EPOCH};
use zeroize::{Zeroize, Zeroizing};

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
    pub tone: Tone,
    /// Code de langue, ex. « en » ; vide : celle de Windows.
    pub language: String,
    pub live: bool,
    pub auto_copy: bool,
    pub sync_scroll: bool,
    pub highlight: bool,
    pub wrap: bool,
    pub line_numbers: bool,
    pub font_size: f32,
    pub clear_clipboard: bool,
    pub clear_delay: u32,
    /// Minutes sans activité avant de fermer le coffre ; 0 : jamais.
    pub lock_after: u32,
    pub exclusions: Vec<String>,
    pub ignore: Ignore,
    pub ai: AiSettings,
    pub gateway: GatewaySettings,
    /// Fermer la fenêtre garde Caviar en arrière-plan, dans la zone de notification.
    pub background: bool,
}

impl Default for Settings {
    fn default() -> Self {
        Self {
            tone: Tone::default(),
            language: String::new(),
            live: true,
            auto_copy: false,
            sync_scroll: true,
            highlight: true,
            wrap: false,
            line_numbers: true,
            font_size: 13.0,
            clear_clipboard: false,
            clear_delay: 30,
            lock_after: 15,
            exclusions: vec!["localhost".into()],
            ignore: Ignore::default(),
            ai: AiSettings::default(),
            gateway: GatewaySettings::default(),
            background: true,
        }
    }
}

/// Moteur de l'analyse par IA.
#[derive(Clone, Copy, Debug, Default, PartialEq, Serialize, Deserialize)]
pub enum AiEngine {
    /// GLiNER sur le processeur, sans serveur.
    #[default]
    Gliner,
    /// Serveur Ollama, sur cette machine ou sur le réseau.
    Ollama,
    /// Serveur au format OpenAI (LM Studio, vLLM, llama.cpp…).
    OpenAi,
}

/// « Analyse IA » : texte de Caviar et requêtes de la passerelle analysés par un modèle.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct AiSettings {
    pub analysis: bool,
    pub engine: AiEngine,
    /// Dossier du modèle GLiNER ; vide : emplacement par défaut.
    pub gliner_dir: String,
    pub threshold: f32,
    /// Adresse du serveur (Ollama ou format OpenAI).
    pub url: String,
    pub model: String,
}

impl Default for AiSettings {
    fn default() -> Self {
        Self {
            analysis: false,
            engine: AiEngine::Gliner,
            gliner_dir: String::new(),
            threshold: 0.25,
            url: "http://127.0.0.1:11434".into(),
            model: "qwen2.5:7b-instruct".into(),
        }
    }
}

impl AiSettings {
    /// Vrai si le texte part vers une autre machine, en clair.
    pub fn is_remote(&self) -> bool {
        self.engine != AiEngine::Gliner && !is_local_url(&self.url)
    }
}

/// http://127.0.0.1:<port> ou http://[::1]:<port> : le seul cas sans réseau.
pub fn is_local_url(url: &str) -> bool {
    let host = url.trim().trim_end_matches('/').strip_prefix("http://").unwrap_or("");
    let host = host.split('/').next().unwrap_or("");
    let name = host.rsplit_once(':').filter(|(_, p)| p.parse::<u16>().is_ok()).map_or("", |(h, _)| h);
    matches!(name, "127.0.0.1" | "[::1]")
}

/// « Passerelle IA » : proxy local entre les outils d'IA et leurs fournisseurs.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct GatewaySettings {
    /// Vrai : requêtes anonymisées, réponses restaurées. Faux : tout passe tel quel.
    pub enabled: bool,
    pub port: u16,
    /// Remplacer aussi les éléments « à vérifier ».
    pub strict: bool,
    /// Laisser passer images et fichiers, sans les examiner.
    pub allow_binary: bool,
    /// N'anonymiser que les messages et les résultats d'outils ; consignes, définitions d'outils
    /// et commandes restent telles quelles.
    pub messages_only: bool,
    /// Anonymiser les messages des discussions de l'application de bureau Claude, à l'envoi.
    pub discussions: bool,
    /// Vraies valeurs dans les réponses affichées par Claude Code (Desktop). Éteint par
    /// défaut : l'application pourrait les transmettre à ses autres écrans (Remote Control).
    pub restore_display: bool,
    /// Dossiers de projet dont les requêtes sont anonymisées ; vide : toutes.
    pub projects: Vec<String>,
    /// Dossiers de projet laissés tels quels, même sous un dossier de `projects`.
    pub excluded_projects: Vec<String>,
}

impl Default for GatewaySettings {
    fn default() -> Self {
        Self { enabled: false, port: 8484, strict: false, allow_binary: false, messages_only: true, discussions: true, restore_display: false, projects: vec![], excluded_projects: vec![] }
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

    /// Un texte déjà présent garde sa place : le reprendre ne crée pas de nouvelle entrée.
    pub fn push_history(&mut self, text: &str, forward: bool) {
        if text.trim().is_empty() || self.history.iter().any(|h| h.forward == forward && h.text == text) {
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
    /// Tout, sans tenir compte de `remember` : pour une session verrouillée, jamais pour le disque.
    fn complete(w: &Workspace) -> Self {
        Self {
            keywords: w.keywords.clone(),
            history: w.history.clone(),
            mapping: Some(w.mapping.clone()),
            ..w.into()
        }
    }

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

/// Ce que le verrouillage garde en mémoire, chiffré : rien de la session n'est perdu.
#[derive(Serialize, Deserialize)]
struct Session {
    active: usize,
    list: Vec<(StoredWorkspace, String, String, bool)>,
    exclusions: Vec<String>,
    extra: Vec<String>,
}

pub struct Unlocked {
    pub workspaces: Vec<Workspace>,
    pub active: usize,
    /// Textes confiés à `lock` ; absents si le coffre vient du disque.
    pub extra: Option<Vec<String>>,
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
    session: Option<Sealed>,
    guard: Guard,
    /// Tenu ouvert tant que l'application tourne : une seule instance écrit le fichier.
    _instance: Option<std::fs::File>,
    /// Faux : ne rien écrire, le fichier appartient à une autre instance ou n'a pu être lu.
    writable: bool,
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
        let instance = hold(&path);
        let mut writable = instance.is_some();
        if !writable {
            warning = Some(tr("Caviar est déjà ouvert : rien ne sera enregistré depuis cette fenêtre").into());
        }
        // Un fichier présent mais illisible ne doit jamais être écrasé : il contient peut-être un coffre.
        let file = match std::fs::read(&path) {
            Ok(b) => serde_json::from_slice::<File>(&b).unwrap_or_else(|e| {
                let aside = path.with_extension(format!("illisible-{}.json", now()));
                if writable && std::fs::rename(&path, &aside).is_ok() {
                    warning = Some(trf!("Réglages illisibles ({e}). Fichier conservé : {path}", e = e, path = aside.display()));
                } else {
                    writable = false;
                    warning = Some(trf!("Réglages illisibles ({e}). Rien ne sera enregistré.", e = e));
                }
                File::default()
            }),
            Err(e) if e.kind() == ErrorKind::NotFound => File::default(),
            Err(e) => {
                writable = false;
                warning = Some(trf!("Réglages inaccessibles ({e}). Rien ne sera enregistré.", e = e));
                File::default()
            }
        };
        let workspaces = vec![file.plain.map_or_else(|| Workspace::new(DEFAULT_NAME), StoredWorkspace::load)];
        let store = Store { path, key: None, locked: file.vault, session: None, guard: file.guard, _instance: instance, writable };
        Loaded { store, settings: file.settings, workspaces, warning }
    }

    pub fn is_writable(&self) -> bool {
        self.writable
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
            file.vault = Some(seal_workspaces(key, settings, ws, active)?);
        } else {
            file.plain = Some(StoredWorkspace::from(&ws[active]).harmless());
        }
        self.write(&mut file)
    }

    fn write(&self, file: &mut File) -> Result<(), String> {
        if !self.writable {
            return Ok(()); // signalé à l'ouverture
        }
        // Une exclusion est une valeur réelle : en clair, seulement celle d'origine.
        file.settings.exclusions.retain(|e| e == "localhost");
        let text = serde_json::to_string_pretty(file).map_err(|e| e.to_string())?;
        if let Some(d) = self.path.parent() {
            std::fs::create_dir_all(d).map_err(|e| e.to_string())?;
        }
        // Écriture puis renommage : une coupure ne laisse jamais un coffre tronqué.
        let tmp = self.path.with_extension("tmp");
        let write = || {
            let mut f = std::fs::File::create(&tmp)?;
            f.write_all(text.as_bytes())?;
            f.sync_all()?;
            drop(f);
            std::fs::rename(&tmp, &self.path)
        };
        write().map_err(|e: std::io::Error| e.to_string())
    }

    /// Premier PIN, ou nouveau PIN après contrôle de l'actuel.
    pub fn set_pin(&mut self, current: &str, pin: &str) -> Result<(), String> {
        if self.locked.is_some() {
            return Err(tr("Ouvrir d'abord le coffre.").into());
        }
        if self.key.is_some() {
            self.wait()?;
            if !self.key.as_ref().is_some_and(|k| k.matches(current)) {
                self.guard = Guard { fails: self.guard.fails + 1, last: now() };
                return Err(tr("PIN actuel incorrect.").into());
            }
            self.guard = Guard::default();
        }
        self.key = Some(Key::new(pin)?);
        Ok(())
    }

    fn wait(&self) -> Result<(), String> {
        match self.guard.wait() {
            0 => Ok(()),
            w => Err(trf!("Trop d'essais. Nouvel essai dans {min} min {sec} s.", min = w / 60, sec = w % 60)),
        }
    }

    /// Enregistre, garde la session chiffrée en mémoire et oublie la clé. Sans PIN, impossible.
    /// L'appelant efface ensuite tout ce qu'il affiche.
    pub fn lock(&mut self, settings: &mut Settings, ws: &[Workspace], active: usize, extra: Vec<String>) -> Result<(), String> {
        let key = self.key.as_ref().ok_or(tr("aucun PIN défini"))?;
        let vault = seal_workspaces(key, settings, ws, active)?;
        let one = |w: &Workspace| (StoredWorkspace::complete(w), w.left.clone(), w.right.clone(), w.from_left);
        let s = Session { active, list: ws.iter().map(one).collect(), exclusions: settings.exclusions.clone(), extra };
        let session = key.seal(&to_json(&s)?)?;
        let saved = self.save(settings, ws, active);
        // La clé est effacée même si le disque a refusé : le coffre à jour reste en mémoire.
        (self.locked, self.session, self.key) = (Some(vault), Some(session), None);
        settings.exclusions.retain(|e| e == "localhost");
        saved
    }

    /// Ouvre le coffre ; les exclusions rejoignent les réglages.
    pub fn unlock(&mut self, pin: &str, settings: &mut Settings) -> Result<Unlocked, String> {
        let sealed = self.locked.clone().ok_or(tr("coffre déjà ouvert"))?;
        self.wait()?;
        let (key, json) = match sealed.open(pin) {
            Ok(x) => x,
            Err(OpenError::WrongPin) => {
                self.guard = Guard { fails: self.guard.fails + 1, last: now() };
                self.write(&mut File { settings: settings.clone(), guard: self.guard, vault: Some(sealed), plain: None })?;
                return Err(match FREE_TRIES.saturating_sub(self.guard.fails) {
                    0 => tr("PIN incorrect.").into(),
                    n => trf!("PIN incorrect. Essais avant temporisation : {n}.", n = n),
                });
            }
            Err(OpenError::Unreadable(e)) => return Err(trf!("Coffre illisible : {e}.", e = e)),
        };
        let bad = |e: serde_json::Error| trf!("Coffre illisible : {e}", e = e);
        // La session gardée au verrouillage est plus complète que le coffre du disque.
        let session = self.session.as_ref().and_then(|s| key.open(s).ok());
        let (mut workspaces, active, exclusions, extra) = match session {
            Some(json) => {
                let s: Session = serde_json::from_slice(&json).map_err(bad)?;
                let one = |(w, left, right, from_left): (StoredWorkspace, _, _, _)| Workspace { left, right, from_left, ..w.load() };
                (s.list.into_iter().map(one).collect::<Vec<_>>(), s.active, s.exclusions, Some(s.extra))
            }
            None => {
                let all: Workspaces = serde_json::from_slice(&json).map_err(bad)?;
                (all.list.into_iter().map(StoredWorkspace::load).collect(), all.active, all.exclusions, None)
            }
        };
        for e in exclusions {
            if !settings.exclusions.contains(&e) {
                settings.exclusions.push(e);
            }
        }
        (self.key, self.locked, self.session, self.guard) = (Some(key), None, None, Guard::default());
        if workspaces.is_empty() {
            workspaces.push(Workspace::new(DEFAULT_NAME));
        }
        let active = active.min(workspaces.len() - 1);
        Ok(Unlocked { workspaces, active, extra })
    }
}

fn to_json(v: &impl Serialize) -> Result<Zeroizing<Vec<u8>>, String> {
    serde_json::to_vec(v).map(Zeroizing::new).map_err(|e| e.to_string())
}

fn seal_workspaces(key: &Key, settings: &Settings, ws: &[Workspace], active: usize) -> Result<Sealed, String> {
    let all = Workspaces { active, list: ws.iter().map(Into::into).collect(), exclusions: settings.exclusions.clone() };
    key.seal(&to_json(&all)?)
}

/// Ouvre un témoin sans partage, supprimé par Windows à la fermeture, même brutale.
fn hold(path: &Path) -> Option<std::fs::File> {
    use windows_sys::Win32::Storage::FileSystem::FILE_FLAG_DELETE_ON_CLOSE;
    let _ = std::fs::create_dir_all(path.parent()?);
    let mut o = std::fs::OpenOptions::new();
    o.write(true).create(true).truncate(true).share_mode(0).custom_flags(FILE_FLAG_DELETE_ON_CLOSE);
    o.open(path.with_extension("lock")).ok()
}

impl Workspace {
    /// Efface de la mémoire textes et mots-clés, au mieux : les copies déjà libérées échappent.
    pub fn wipe(&mut self) {
        self.left.zeroize();
        self.right.zeroize();
        self.history.iter_mut().for_each(|h| h.text.zeroize());
        for k in &mut self.keywords {
            k.find.zeroize();
            k.replace.zeroize();
        }
    }
}

#[cfg(test)]
mod tests {
    use super::GatewaySettings;

    /// Des réglages enregistrés avant l'option la reçoivent allumée ; un choix fait est gardé.
    #[test]
    fn messages_only_is_on_unless_switched_off() {
        let read = |s: &str| serde_json::from_str::<GatewaySettings>(s).unwrap().messages_only;
        assert!(read(r#"{ "enabled": true }"#));
        assert!(!read(r#"{ "messages_only": false }"#));
    }
}
