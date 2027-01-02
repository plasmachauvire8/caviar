//! Proxy local : reçoit les requêtes d'un outil d'IA, les anonymise, les transmet au
//! fournisseur et restaure la réponse. N'écoute que sur la boucle locale ; les clés
//! d'API passent dans les en-têtes, sans être lues ni enregistrées.
pub mod cli;
pub mod body;
pub mod hook;
pub mod journal;
mod stream;

use body::{Calls, Held, Rules};
use journal::{Journal, Part};
use crate::engine::{Keyword, Kind, Mapping};
use crate::gateway::Control;
use crate::lang::tr;
use crate::model::AiSettings;
use crate::{trf, vault};
use serde_json::{json, Value};
use std::borrow::Cow;
use std::collections::{HashMap, HashSet};
use std::hash::{Hash, Hasher};
use std::io::{BufRead, BufReader, Read, Write};
use std::path::PathBuf;
use std::sync::{Arc, Mutex, PoisonError, RwLock};
use tiny_http::{Header, Method, Request, Response, Server};
use ureq::tls::{RootCerts, TlsConfig};
use ureq::Agent;

const BODY_LIMIT: u64 = 50 * 1024 * 1024;
const ANTHROPIC: &str = "https://api.anthropic.com";
const OPENAI: &str = "https://api.openai.com";
/// Codex connecté par un compte ChatGPT.
const CHATGPT: &str = "https://chatgpt.com";

/// En-têtes propres à une connexion, recalculés de chaque côté.
const HOP: &[&str] =
    &["accept-encoding", "connection", "content-encoding", "content-length", "expect", "host", "keep-alive", "transfer-encoding"];

/// Noms que l'analyse par IA repère mais qui n'identifient personne : les remplacer ne
/// ferait que gêner le modèle.
const AI_IGNORED: &[&str] = &[
    "claude", "claude code", "anthropic", "openai", "codex", "chatgpt", "gpt", "github", "gitlab", "microsoft", "windows", "linux",
    "macos", "google", "powershell", "bash", "git", "python", "rust", "node", "npm",
];

/// Réglages en vigueur, remplacés d'un bloc quand Caviar en envoie de nouveaux.
pub struct Config {
    pub rules: Rules,
    /// Faux : tout passe tel quel, sans anonymisation ni restauration.
    pub anonymize: bool,
    pub allow_binary: bool,
    /// N'anonymiser que la conversation et les résultats d'outils : voir `Held`.
    pub messages_only: bool,
    /// Anonymiser les messages des discussions de l'application Claude : voir `hotkeys`.
    pub discussions: bool,
    /// Restaurer les réponses à l'affichage : voir `hook`.
    pub restore_display: bool,
    /// Analyse de chaque requête par un modèle, en plus des règles.
    pub ai: Option<AiSettings>,
    /// Dossiers de projet à anonymiser ; vide : tous. Voir `selected`.
    pub projects: Vec<String>,
    /// Dossiers de projet laissés tels quels ; l'emporte sur `projects`.
    pub excluded_projects: Vec<String>,
    /// Faux : Caviar n'a pas encore donné ses listes (coffre fermé) ; tout est refusé.
    pub ready: bool,
}

impl Config {
    pub fn new(rules: Rules, allow_binary: bool) -> Self {
        Self { rules, anonymize: true, allow_binary, messages_only: false, discussions: false, restore_display: false, ai: None, projects: vec![], excluded_projects: vec![], ready: true }
    }

    /// Réglages reçus de Caviar.
    pub fn from_control(c: Control) -> Self {
        let rules = Rules {
            keywords: c.keywords,
            detectors: crate::engine::detectors::merge(&c.detectors),
            exclusions: c.exclusions.iter().map(|e| e.to_lowercase()).collect(),
            options: crate::engine::Options { note: false, ..c.options },
        };
        Self {
            rules,
            anonymize: c.anonymize,
            allow_binary: c.allow_binary,
            messages_only: c.messages_only,
            discussions: c.discussions,
            restore_display: c.restore_display,
            ai: c.ai,
            projects: c.projects,
            excluded_projects: c.excluded_projects,
            ready: c.ready,
        }
    }
}

/// Modèle chargé, textes déjà analysés et noms trouvés, gardés d'une requête à l'autre :
/// un outil renvoie toute la conversation à chaque tour, seul le nouveau est analysé.
#[derive(Default)]
struct AiState {
    settings: Option<AiSettings>,
    seen: HashSet<u64>,
    keywords: Vec<Keyword>,
}

pub struct Proxy {
    config: RwLock<Arc<Config>>,
    pub mapping: Mutex<Mapping>,
    /// Correspondances gardées d'un lancement à l'autre, chiffrées pour le compte Windows.
    pub mapping_file: Option<PathBuf>,
    /// Remplace le fournisseur déduit de la requête (autre service, modèle local…).
    pub upstream: Option<String>,
    ai: Mutex<AiState>,
    /// Ce qui a repéré la valeur de chaque remplaçant, pour l'historique : le moteur ne voit
    /// que des mots-clés dans les noms de l'IA, et que des jetons au retour.
    origins: Mutex<HashMap<String, String>>,
    /// Appels d'outils restaurés, à rendre au modèle comme il les avait écrits.
    calls: Mutex<Calls>,
    /// Empreintes des textes rendus anonymisés à l'utilisateur, à recoller : voir `issue`.
    issued: Mutex<HashSet<u64>>,
    /// Modèle d'IA, chargé une fois et partagé avec l'interface.
    pub models: Arc<crate::ia::Shared>,
    /// Journal : (erreur ?, ligne). Ni contenu ni valeur n'y figure.
    pub log: Box<dyn Fn(bool, String) + Send + Sync>,
    /// Historique des échanges ; absent en ligne de commande, où rien ne l'afficherait.
    pub journal: Option<Arc<Journal>>,
    /// Message bloqué par le hook : mettre sa version anonymisée dans le presse-papiers.
    pub clipboard: std::sync::atomic::AtomicBool,
}

/// Empreinte insensible à ce qu'un copier-coller change : fins de ligne, blancs autour.
fn issued_key(text: &str) -> u64 {
    let mut h = std::collections::hash_map::DefaultHasher::new();
    text.trim().replace('\r', "").hash(&mut h);
    h.finish()
}

impl Proxy {
    pub fn new(config: Config, upstream: Option<String>) -> Self {
        Self {
            config: RwLock::new(Arc::new(config)),
            mapping: Mutex::default(),
            mapping_file: None,
            upstream,
            ai: Mutex::default(),
            origins: Mutex::default(),
            calls: Mutex::default(),
            issued: Mutex::default(),
            models: Arc::default(),
            log: Box::new(|error, line| eprintln!("{}{line}", if error { "caviar : " } else { "" })),
            journal: None,
            clipboard: std::sync::atomic::AtomicBool::new(true),
        }
    }

    pub fn set_config(&self, config: Config) {
        *self.config.write().unwrap_or_else(PoisonError::into_inner) = Arc::new(config);
        // De nouvelles règles peuvent trouver à redire à un texte déjà rendu.
        self.issued.lock().unwrap_or_else(PoisonError::into_inner).clear();
    }

    /// Retient un texte que Caviar vient d'anonymiser et de rendre à l'utilisateur : recollé
    /// tel quel, il passe sans nouvelle analyse, qui pourrait conclure autrement.
    pub fn issue(&self, text: &str) {
        self.issued.lock().unwrap_or_else(PoisonError::into_inner).insert(issued_key(text));
    }

    fn is_issued(&self, text: &str) -> bool {
        self.issued.lock().unwrap_or_else(PoisonError::into_inner).contains(&issued_key(text))
    }

    pub fn config(&self) -> Arc<Config> {
        self.config.read().unwrap_or_else(PoisonError::into_inner).clone()
    }
}

/// En clair seulement vers cette machine.
pub fn check_upstream(url: &str) -> Result<String, String> {
    let url = url.trim_end_matches('/');
    let local = url.strip_prefix("http://").is_some_and(|rest| {
        let host = rest.split(['/', '?', '#']).next().unwrap_or("");
        let port = |p: &str| !p.is_empty() && p.bytes().all(|b| b.is_ascii_digit());
        let host = host.rsplit_once(':').filter(|(_, p)| port(p)).map_or(host, |(h, _)| h);
        matches!(host, "127.0.0.1" | "localhost" | "[::1]")
    });
    if local || url.starts_with("https://") {
        return Ok(url.to_owned());
    }
    Err(tr("fournisseur en HTTPS exigé (HTTP admis seulement vers cette machine)").into())
}

/// Ramène un chemin à une forme comparable : minuscules, « \\ », sans séparateur final.
fn normalize(path: &str) -> String {
    path.trim().trim_matches(['"', '\'', '`']).replace('/', "\\").trim_end_matches('\\').to_lowercase()
}

/// `dir` (déjà normalisé) est l'un des projets, ou dans l'un d'eux.
fn under_any(dir: &str, projects: &[String]) -> bool {
    projects.iter().any(|p| dir == p || dir.starts_with(&format!("{p}\\")))
}

fn normalize_all(dirs: &[String]) -> Vec<String> {
    dirs.iter().map(|p| normalize(p)).filter(|p| !p.is_empty()).collect()
}

/// Faut-il anonymiser ce dossier de travail (celui d'un hook) ? Oui s'il n'est pas exclu et
/// fait partie des projets ; liste de projets vide : tous.
pub fn dir_selected(dir: &str, projects: &[String], excluded: &[String]) -> bool {
    let (dir, projects) = (normalize(dir), normalize_all(projects));
    !under_any(&dir, &normalize_all(excluded)) && (projects.is_empty() || under_any(&dir, &projects))
}

/// Dossiers de travail annoncés dans la requête : « Primary working directory: … » de
/// Claude Code, « <cwd>…</cwd> » de Codex.
fn working_dirs(body: &Value) -> Vec<String> {
    static MARKERS: std::sync::OnceLock<[regex::Regex; 2]> = std::sync::OnceLock::new();
    let [line, cwd] = MARKERS.get_or_init(|| {
        [
            regex::Regex::new(r"(?im)^[\s>*-]*(?:primary\s+)?working directory:\s*(.+?)\s*$").expect("motif valide"),
            regex::Regex::new(r"(?is)<cwd>\s*(.+?)\s*</cwd>").expect("motif valide"),
        ]
    });
    let mut out = vec![];
    for text in body::texts(body) {
        for rx in [line, cwd] {
            out.extend(rx.captures_iter(&text).map(|c| normalize(&c[1])));
        }
    }
    out
}

/// Faut-il anonymiser cette requête ? Non quand tous les dossiers de travail qu'elle annonce
/// sont exclus. Sinon, oui sans liste de projets. Avec une liste, par prudence, oui aussi quand la requête n'annonce aucun dossier de travail (titre de session, requêtes
/// annexes) ou quand le chemin d'un projet de la liste y figure ; non seulement quand elle
/// vient d'un dossier hors de la liste.
pub fn selected(raw: &[u8], projects: &[String], excluded: &[String]) -> bool {
    let (projects, excluded) = (normalize_all(projects), normalize_all(excluded));
    if projects.is_empty() && excluded.is_empty() {
        return true;
    }
    let Ok(body) = serde_json::from_slice::<Value>(raw) else { return true };
    let dirs = working_dirs(&body);
    if !dirs.is_empty() && dirs.iter().all(|d| under_any(d, &excluded)) {
        return false;
    }
    // Un dossier exclu ne compte pas comme projet, même sous un dossier de la liste.
    let ours = |d: &String| under_any(d, &projects) && !under_any(d, &excluded);
    if projects.is_empty() || dirs.is_empty() || dirs.iter().any(ours) {
        return true;
    }
    // Un projet de la liste cité ailleurs dans la requête : anonymiser aussi.
    let text = body::texts(&body).join("\n").replace('/', "\\").to_lowercase();
    projects.iter().any(|p| {
        text.match_indices(p.as_str()).any(|(i, _)| {
            let next = text[i + p.len()..].chars().next();
            !next.is_some_and(|c| c.is_alphanumeric() || matches!(c, '-' | '_' | '.'))
        })
    })
}

fn header<'a>(r: &'a Request, name: &'static str) -> Option<&'a str> {
    r.headers().iter().find(|h| h.field.equiv(name)).map(|h| h.value.as_str())
}

fn refuse(log: &(dyn Fn(bool, String) + Send + Sync), request: Request, status: u16, message: &str) {
    log(true, format!("{status} {message}"));
    let body = json!({ "type": "error", "error": { "type": "caviar_proxy", "message": message } });
    let kind = Header::from_bytes("Content-Type", "application/json").expect("en-tête valide");
    let _ = request.respond(Response::from_string(body.to_string()).with_status_code(status).with_header(kind));
}

/// Sert jusqu'à `server.unblock()`.
pub fn serve(server: Arc<Server>, proxy: Arc<Proxy>) {
    let port = server.server_addr().to_ip().map_or(0, |a| a.port());
    let config = Agent::config_builder()
        .http_status_as_error(false)
        // Une redirection emporterait la clé d'API ailleurs.
        .max_redirects(0)
        .max_redirects_will_error(false)
        // Les certificats de Windows : un réseau d'entreprise peut avoir les siens.
        .tls_config(TlsConfig::builder().root_certs(RootCerts::PlatformVerifier).build())
        .build();
    let agent: Agent = config.into();
    for request in server.incoming_requests() {
        let (proxy, agent) = (proxy.clone(), agent.clone());
        std::thread::spawn(move || proxy.handle(&agent, port, request));
    }
}

impl Proxy {
    fn handle(&self, agent: &Agent, port: u16, mut request: Request) {
        // Une page web ne doit pas pouvoir se servir du proxy pour faire restaurer des
        // valeurs : ni requête venant d'un navigateur, ni nom d'hôte détourné.
        let host = header(&request, "Host").unwrap_or("");
        let ours = host == format!("127.0.0.1:{port}") || host == format!("localhost:{port}");
        if header(&request, "Origin").is_some() || !ours {
            return refuse(&self.log, request, 403, tr("requête refusée : réservé aux programmes de cette machine"));
        }
        let url = request.url().to_owned();
        let path = url.split('?').next().unwrap_or("");
        let method = request.method().clone();
        if request.method() == &Method::Post && path == hook::PATH {
            return self.hook(request);
        }
        let config = self.config();
        if !config.ready {
            return refuse(&self.log, request, 503, tr("passerelle pas prête : ouvrir le coffre de Caviar"));
        }
        let default = match (&method, path) {
            (Method::Post, "/v1/messages" | "/v1/messages/count_tokens") => ANTHROPIC,
            (Method::Post, "/v1/chat/completions" | "/v1/responses") => OPENAI,
            (Method::Get, "/v1/models") if header(&request, "anthropic-version").is_some() => ANTHROPIC,
            (Method::Get, "/v1/models") => OPENAI,
            (Method::Post, "/backend-api/codex/responses") => CHATGPT,
            (Method::Get, p) if p.starts_with("/backend-api/codex/") => CHATGPT,
            // Ce qui n'est pas compris n'est pas transmis : rien ne part en clair par mégarde.
            _ => return refuse(&self.log, request, 404, &trf!("adresse non prise en charge : {path}", path = path)),
        };
        let target = format!("{}{url}", self.upstream.as_deref().unwrap_or(default));

        let mut raw = vec![];
        if let Err(e) = request.as_reader().take(BODY_LIMIT + 1).read_to_end(&mut raw) {
            return refuse(&self.log, request, 400, &e.to_string());
        }
        if raw.len() as u64 > BODY_LIMIT {
            return refuse(&self.log, request, 413, tr("plus de 50 Mo"));
        }
        // Passerelle coupée : rien n'est lu ni modifié, à l'aller comme au retour.
        let rules = match config.anonymize {
            false => None,
            true if method == Method::Post && !selected(&raw, &config.projects, &config.excluded_projects) => {
                (self.log)(false, format!("{path} : {}", tr("autre projet, transmis tel quel")));
                None
            }
            true if method == Method::Post => match self.anonymize(&config, &raw, path) {
                Ok((b, rules, parts)) => {
                    raw = b;
                    if let Some(j) = &self.journal {
                        j.request(path, parts);
                    }
                    Some(rules)
                }
                Err((status, e)) => return refuse(&self.log, request, status, &e),
            },
            true => Some(Arc::new(config.rules.clone())),
        };

        let mut forward = ureq::http::Request::builder().method(method.as_str()).uri(&target);
        for h in request.headers() {
            let name = h.field.as_str().as_str();
            if !HOP.iter().any(|x| x.eq_ignore_ascii_case(name)) {
                forward = forward.header(name, h.value.as_str());
            }
        }
        let sent = match method {
            Method::Post => forward.body(raw).map(|r| agent.run(r)),
            _ => forward.body(()).map(|r| agent.run(r)),
        };
        let response = match sent {
            Ok(Ok(r)) => r,
            Ok(Err(e)) => return refuse(&self.log, request, 502, &trf!("fournisseur injoignable : {e}", e = e)),
            Err(e) => return refuse(&self.log, request, 400, &e.to_string()),
        };
        // Une liste de modèles (GET) n'est pas un échange avec le modèle.
        let source = (method == Method::Post).then_some(path);
        self.answer(request, response, rules.as_deref(), source);
    }

    /// Rend la requête anonymisée et les règles appliquées, qui serviront au retour.
    fn anonymize(&self, config: &Config, raw: &[u8], path: &str) -> Result<(Vec<u8>, Arc<Rules>, Vec<Part>), (u16, String)> {
        let mut body: Value = serde_json::from_slice(raw)
            .ok()
            .filter(Value::is_object)
            .ok_or_else(|| (400, tr("requête illisible : rien n'est transmis").to_owned()))?;
        let held = config.messages_only.then(|| Held::take(&mut body, &self.calls.lock().unwrap_or_else(PoisonError::into_inner)));
        let (rules, parts) = self.anonymize_body(config, &mut body, path, config.allow_binary)?;
        if let Some(h) = held {
            h.put_back(&mut body);
        }
        Ok((body.to_string().into_bytes(), rules, parts))
    }

    /// Anonymise un corps de requête sur place ; rend les règles appliquées, qui serviront
    /// au retour, et les textes traités. `path` : libellé du journal.
    fn anonymize_body(
        &self,
        config: &Config,
        body: &mut Value,
        path: &str,
        allow_binary: bool,
    ) -> Result<(Arc<Rules>, Vec<Part>), (u16, String)> {
        let (found, added) = self.analyze(config, body)?;
        let rules = match found.is_empty() {
            true => Cow::Borrowed(&config.rules),
            false => {
                let mut r = config.rules.clone();
                r.keywords.extend(found);
                Cow::Owned(r)
            }
        };
        let mut map = self.mapping.lock().unwrap_or_else(PoisonError::into_inner);
        let (n, mut parts) = rules.anonymize(body, &mut map, allow_binary).map_err(|e| (400, e))?;
        self.attribute(&mut parts, true);
        if let Some(p) = &self.mapping_file {
            vault::save_mapping(p, &map).map_err(|e| (500, e))?;
        }
        // Ni contenu ni valeurs dans le journal.
        let mut line = format!("{path} : {}", crate::lang::count(n, "remplacement", "remplacements"));
        if added > 0 {
            line += &format!(", {}", crate::lang::count(added, "nom trouvé par l'IA", "noms trouvés par l'IA"));
        }
        (self.log)(false, line);
        Ok((Arc::new(rules.into_owned()), parts))
    }

    /// Précise, sur chaque valeur changée, ce qui l'a repérée.
    fn attribute(&self, parts: &mut [Part], to_model: bool) {
        let mut origins = self.origins.lock().unwrap_or_else(PoisonError::into_inner);
        for r in parts.iter_mut().flat_map(|p| &mut p.rows) {
            // À l'aller, le moteur sait quel motif a servi : le retenir pour le retour.
            if to_model && r.kind != Kind::Keyword {
                origins.insert(r.after.clone(), r.label.clone());
            } else if let Some(o) = origins.get(if to_model { &r.after } else { &r.before }) {
                r.label.clone_from(o);
            }
        }
    }

    /// Règles du moment pour restaurer : celles de Caviar et les noms trouvés par l'IA.
    fn current_rules(&self, config: &Config) -> Rules {
        let mut rules = config.rules.clone();
        rules.keywords.extend(self.ai.lock().unwrap_or_else(PoisonError::into_inner).keywords.iter().cloned());
        rules
    }

    /// Anonymise toutes les chaînes d'une valeur (texte, résultat d'outil…), avec les
    /// correspondances de la passerelle : mêmes remplaçants partout. Rend les textes traités.
    pub fn protect(&self, value: &mut Value, label: &str) -> Result<Vec<Part>, String> {
        let config = self.config();
        if !config.ready {
            return Err(tr("passerelle pas prête : ouvrir le coffre de Caviar").into());
        }
        let mut body = json!({ "messages": [{ "role": "user", "content": value.take() }] });
        let done = self.anonymize_body(&config, &mut body, label, true).map(|(_, parts)| parts).map_err(|(_, e)| e);
        *value = body["messages"][0]["content"].take();
        done
    }

    /// Ajoute à l'historique un échange qui ne passe pas par la passerelle (hook, raccourci).
    pub fn note(&self, source: &str, to_model: bool, parts: Vec<Part>) {
        if let Some(j) = &self.journal {
            j.add(source, to_model, parts);
        }
    }

    /// Restaure toutes les chaînes d'une valeur ; rend les textes traités.
    pub fn restore(&self, value: &mut Value) -> Vec<Part> {
        let rules = self.current_rules(&self.config());
        let map = self.mapping.lock().unwrap_or_else(PoisonError::into_inner).clone();
        let mut parts = rules.restore(value, &map);
        self.attribute(&mut parts, false);
        parts
    }

    /// Anonymise un texte tapé ou collé par l'utilisateur, peut-être déjà passé par Caviar puis
    /// modifié : ses jetons restent, seul le reste est traité. Le restaurer d'abord ferait
    /// perdre les valeurs reconnues à leur contexte (« user=marie » devenu « pour marie »).
    pub fn protect_typed(&self, text: &str, label: &str) -> Result<(String, Vec<Part>), String> {
        let mut value = Value::String(text.to_owned());
        let mut parts = self.protect(&mut value, label)?;
        if value.as_str() == Some(text) {
            // Rien à changer : l'historique montre ce que cachent les jetons.
            parts = self.restore(&mut value.clone()).into_iter().map(Part::reversed).collect();
        }
        Ok((value.as_str().unwrap_or_default().to_owned(), parts))
    }

    pub fn protect_text(&self, text: &str, label: &str) -> Result<String, String> {
        let mut v = Value::String(text.to_owned());
        self.protect(&mut v, label)?;
        Ok(v.as_str().unwrap_or_default().to_owned())
    }

    pub fn restore_text(&self, text: &str) -> String {
        let mut v = Value::String(text.to_owned());
        self.restore(&mut v);
        v.as_str().unwrap_or_default().to_owned()
    }

    /// Analyse par IA des textes encore jamais vus. Rend tous les noms trouvés depuis le
    /// lancement, et combien sont nouveaux. Un échec arrête la requête : partielle,
    /// l'analyse passerait pour complète.
    fn analyze(&self, config: &Config, body: &Value) -> Result<(Vec<Keyword>, usize), (u16, String)> {
        let Some(settings) = &config.ai else { return Ok((vec![], 0)) };
        let mut state = self.ai.lock().unwrap_or_else(PoisonError::into_inner);
        if state.settings.as_ref() != Some(settings) {
            *state = AiState { settings: Some(settings.clone()), keywords: std::mem::take(&mut state.keywords), ..Default::default() };
        }
        let AiState { seen, keywords, .. } = &mut *state;
        let failed = |e: String| (503, trf!("analyse par IA impossible : {e}", e = e));
        let mut added = 0;
        for text in body::texts(body) {
            let mut h = std::collections::hash_map::DefaultHasher::new();
            text.hash(&mut h);
            let h = h.finish();
            if seen.contains(&h) || text.trim().chars().count() < 3 {
                continue;
            }
            let found = self.models.find(settings, &text).map_err(failed)?;
            let low = |v: &str| v.to_lowercase();
            let found: Vec<_> = found
                .into_iter()
                .filter(|f| !AI_IGNORED.contains(&low(&f.value).as_str()) && !config.rules.exclusions.contains(&low(&f.value)))
                .filter(|f| !config.rules.keywords.iter().any(|k| low(&k.find) == low(&f.value)))
                .collect();
            // Les règles de Caviar d'abord : un remplaçant ne doit pas en doubler un autre.
            let mut all: Vec<Keyword> = config.rules.keywords.iter().chain(keywords.iter()).cloned().collect();
            let before = all.len();
            added += {
                let map = self.mapping.lock().unwrap_or_else(PoisonError::into_inner);
                crate::ia::add_keywords(&found, &text, &mut all, |t| map.tokens.is_reserved(t))
            };
            let mut origins = self.origins.lock().unwrap_or_else(PoisonError::into_inner);
            for k in &all[before..] {
                // Absent des noms rendus par le modèle : tiré d'un nom complet (« Lambert »).
                let by = found.iter().find(|f| f.value == k.find).map(|f| f.origin(settings));
                origins.insert(k.replace.clone(), by.unwrap_or_else(|| tr("IA : partie d'un nom connu").into()));
            }
            drop(origins);
            keywords.extend(all.drain(before..).filter(|k| !config.rules.exclusions.contains(&low(&k.find))));
            seen.insert(h);
        }
        // Les plus longs d'abord : un nom de famille déjà connu ne doit pas couper un nom complet
        // trouvé plus tard, dont le prénom resterait en clair.
        let mut found = keywords.clone();
        found.sort_by_key(|k| std::cmp::Reverse(k.find.len()));
        Ok((found, added))
    }

    fn answer(&self, request: Request, response: ureq::http::Response<ureq::Body>, rules: Option<&Rules>, source: Option<&str>) {
        let status = response.status().as_u16();
        let headers: Vec<(String, String)> = response
            .headers()
            .iter()
            .filter(|(n, _)| !HOP.contains(&n.as_str()))
            .filter_map(|(n, v)| Some((n.as_str().to_owned(), v.to_str().ok()?.to_owned())))
            .collect();
        let note = |mut parts: Vec<Part>| {
            if let (Some(j), Some(source)) = (&self.journal, source) {
                self.attribute(&mut parts, false);
                j.response(source, parts);
            }
        };
        let streamed = headers.iter().any(|(n, v)| n == "content-type" && v.starts_with("text/event-stream"));
        let body = response.into_body();
        // Une copie : le verrou ne doit pas retenir les autres requêtes pendant le flux.
        let map = self.mapping.lock().unwrap_or_else(PoisonError::into_inner).clone();

        if streamed {
            let reader = BufReader::new(body.into_with_config().limit(u64::MAX).reader());
            let done = match rules {
                Some(rules) => {
                    let mut restorer = stream::Restorer::new(rules, &map, &self.calls);
                    let done = stream_restored(request.into_writer(), status, &headers, reader, &mut restorer);
                    note(restorer.into_parts()); // même interrompu : ce qui est passé est passé
                    done
                }
                None => stream_raw(request.into_writer(), status, &headers, reader),
            };
            if let Err(e) = done {
                (self.log)(true, trf!("flux interrompu : {e}", e = e));
            }
            return;
        }
        let mut raw = vec![];
        if let Err(e) = body.into_with_config().limit(BODY_LIMIT).reader().read_to_end(&mut raw) {
            return refuse(&self.log, request, 502, &trf!("fournisseur injoignable : {e}", e = e));
        }
        let raw = match (rules, serde_json::from_slice::<Value>(&raw)) {
            (None, _) => raw,
            (Some(rules), Ok(mut v)) => {
                let mut written = v.clone();
                let parts = rules.restore(&mut v, &map);
                self.calls.lock().unwrap_or_else(PoisonError::into_inner).learn_all(&mut written, &mut v);
                note(parts);
                v.to_string().into_bytes()
            }
            (Some(rules), Err(_)) => rules.restore_text(&String::from_utf8_lossy(&raw), &map).0.into_bytes(),
        };
        let mut out = Response::from_data(raw).with_status_code(status);
        for (n, v) in headers {
            if let Ok(h) = Header::from_bytes(n.as_bytes(), v.as_bytes()) {
                out.add_header(h);
            }
        }
        let _ = request.respond(out);
    }
}

fn stream_head(w: &mut Box<dyn Write + Send>, status: u16, headers: &[(String, String)]) -> std::io::Result<()> {
    write!(w, "HTTP/1.1 {status} OK\r\nTransfer-Encoding: chunked\r\n")?;
    for (n, v) in headers {
        write!(w, "{n}: {v}\r\n")?;
    }
    w.write_all(b"\r\n")?;
    w.flush()
}

fn send_chunk(w: &mut Box<dyn Write + Send>, out: &[u8]) -> std::io::Result<()> {
    if out.is_empty() {
        return Ok(()); // un morceau vide terminerait la réponse
    }
    write!(w, "{:x}\r\n", out.len())?;
    w.write_all(out)?;
    w.write_all(b"\r\n")?;
    w.flush()
}

/// Passerelle coupée : le flux est recopié tel quel, morceau par morceau.
fn stream_raw(mut w: Box<dyn Write + Send>, status: u16, headers: &[(String, String)], mut reader: impl BufRead) -> std::io::Result<()> {
    stream_head(&mut w, status, headers)?;
    loop {
        let buf = reader.fill_buf()?;
        if buf.is_empty() {
            break;
        }
        let n = buf.len();
        send_chunk(&mut w, buf)?;
        reader.consume(n);
    }
    w.write_all(b"0\r\n\r\n")?;
    w.flush()
}

/// Écrit la réponse restaurée par morceaux, envoyés dès qu'ils sont prêts.
fn stream_restored(
    mut w: Box<dyn Write + Send>,
    status: u16,
    headers: &[(String, String)],
    reader: impl BufRead,
    restorer: &mut stream::Restorer,
) -> std::io::Result<()> {
    stream_head(&mut w, status, headers)?;
    let (mut name, mut data) = (None::<String>, String::new());
    for line in reader.lines() {
        let line = line?;
        if let Some(v) = line.strip_prefix("event:") {
            name = Some(v.trim().to_owned());
        } else if let Some(v) = line.strip_prefix("data:") {
            if !data.is_empty() {
                data.push('\n');
            }
            data.push_str(v.strip_prefix(' ').unwrap_or(v));
        } else if line.is_empty() && !data.is_empty() {
            send_chunk(&mut w, restorer.event(name.take().as_deref(), &data).as_bytes())?;
            data.clear();
        }
    }
    send_chunk(&mut w, restorer.finish().as_bytes())?;
    w.write_all(b"0\r\n\r\n")?;
    w.flush()
}
