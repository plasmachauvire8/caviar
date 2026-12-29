//! Passerelle IA : serveur local, dans Caviar, entre les outils d'IA et leurs
//! fournisseurs. N'écoute que sur 127.0.0.1 ; s'arrête avec Caviar.
use crate::engine::detectors::StoredDetector;
use crate::engine::{Keyword, Options};
use crate::model::AiSettings;
use crate::proxy::{body::Rules, journal::Journal, serve, Config, Proxy};
use crate::trf;
use serde::{Deserialize, Serialize};
use std::sync::Arc;

/// Réglages donnés à la passerelle par l'interface.
#[derive(Clone, Debug, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct Control {
    /// Faux : coffre fermé, les listes manquent ; le proxy refuse tout.
    pub ready: bool,
    /// Vrai : requêtes anonymisées, réponses restaurées. Faux : tout passe tel quel.
    pub anonymize: bool,
    pub allow_binary: bool,
    /// Seulement la conversation et les résultats d'outils.
    pub messages_only: bool,
    /// Messages des discussions de l'application Claude.
    pub discussions: bool,
    /// Réponses restaurées à l'affichage dans l'application de bureau, par son hook.
    pub restore_display: bool,
    pub keywords: Vec<Keyword>,
    pub detectors: Vec<StoredDetector>,
    pub options: Options,
    pub exclusions: Vec<String>,
    /// Analyse de chaque requête par un modèle, en plus des listes.
    pub ai: Option<AiSettings>,
    /// Dossiers de projet à anonymiser ; vide : tous.
    pub projects: Vec<String>,
    /// Dossiers de projet laissés tels quels ; l'emporte sur `projects`.
    pub excluded_projects: Vec<String>,
}

/// Passerelle en service, pour les raccourcis globaux (fenêtre masquée comprise).
pub static ACTIVE: std::sync::RwLock<Option<Arc<Proxy>>> = std::sync::RwLock::new(None);

pub fn active() -> Option<Arc<Proxy>> {
    ACTIVE.read().unwrap_or_else(std::sync::PoisonError::into_inner).clone()
}

pub struct Gateway {
    server: Arc<tiny_http::Server>,
    pub proxy: Arc<Proxy>,
    pub port: u16,
    /// Derniers réglages appliqués, sérialisés : rien à faire s'ils n'ont pas changé.
    last: String,
}

impl Gateway {
    /// Rien ne passe avant les premiers réglages. `log` : (erreur ?, ligne).
    pub fn start(
        port: u16,
        models: Arc<crate::ia::Shared>,
        journal: Arc<Journal>,
        log: impl Fn(bool, String) + Send + Sync + 'static,
    ) -> Result<Self, String> {
        let server = tiny_http::Server::http(("127.0.0.1", port))
            .map_err(|e| trf!("port {port} indisponible : {e}", port = port, e = e))?;
        let server = Arc::new(server);
        let rules = Rules { keywords: vec![], detectors: vec![], exclusions: Default::default(), options: Default::default() };
        let mut config = Config::new(rules, false);
        config.ready = false;
        let mut proxy = Proxy::new(config, None);
        (proxy.models, proxy.journal, proxy.log) = (models, Some(journal), Box::new(log));
        let proxy = Arc::new(proxy);
        let (s, p) = (server.clone(), proxy.clone());
        std::thread::spawn(move || serve(s, p));
        *ACTIVE.write().unwrap_or_else(std::sync::PoisonError::into_inner) = Some(proxy.clone());
        Ok(Self { server, proxy, port, last: String::new() })
    }

    /// Applique les réglages s'ils ont changé.
    pub fn apply(&mut self, c: &Control) {
        let line = serde_json::to_string(c).unwrap_or_default();
        if line != self.last {
            self.proxy.set_config(Config::from_control(c.clone()));
            self.last = line;
        }
    }
}

impl Drop for Gateway {
    fn drop(&mut self) {
        self.server.unblock();
        let mut active = ACTIVE.write().unwrap_or_else(std::sync::PoisonError::into_inner);
        if active.as_ref().is_some_and(|p| Arc::ptr_eq(p, &self.proxy)) {
            *active = None;
        }
    }
}
