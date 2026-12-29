//! Détecteurs intégrés et personnalisés. Dans un motif, le premier groupe nommé présent
//! (v, v2…) désigne la partie à remplacer ; sans groupe, toute la correspondance.
use super::validate::Check;
use crate::lang::tr;
use fancy_regex::{Captures, Regex, RegexBuilder};
use serde::{Deserialize, Serialize};
use std::collections::HashMap;
use std::ops::Range;
use std::sync::{Arc, LazyLock, Mutex};

#[derive(Clone, Debug, PartialEq)]
pub struct Detector {
    pub id: String,
    pub name: String,
    pub pattern: String,
    pub token: String,
    pub check: Check,
    pub on: bool,
    pub builtin: bool,
}

impl Detector {
    /// Nom affiché : traduit pour un détecteur intégré, tel que saisi sinon.
    pub fn label(&self) -> &str {
        if self.builtin { tr(&self.name) } else { &self.name }
    }

    pub fn token_or_default(&self) -> String {
        if self.token.trim().is_empty() { self.name.to_uppercase().replace(' ', "_") } else { self.token.clone() }
    }
}

/// Forme enregistrée : pour un détecteur intégré, seuls l'état et le jeton comptent.
#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct StoredDetector {
    pub id: String,
    pub on: bool,
    pub token: String,
    /// (nom, motif) d'un détecteur personnalisé
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub custom: Option<(String, String)>,
}

impl From<&Detector> for StoredDetector {
    fn from(d: &Detector) -> Self {
        Self {
            id: d.id.clone(),
            on: d.on,
            token: d.token.clone(),
            custom: (!d.builtin).then(|| (d.name.clone(), d.pattern.clone())),
        }
    }
}

const SERVER: &str = r"(?:srv|serv|server|host|vm|vps|web|www|db|sql|app|api|dc|ad|fw|sw|rtr|router|proxy|lb|mail|smtp|exch|esx|esxi|nas|san|wks|pc|lpt|ctx|rds|ftp|dns|dhcp|ntp|vpn|bkp|backup|git|ci)";

const SECRET: [&str; 8] = [
    r"-----BEGIN [A-Z ]*PRIVATE KEY-----[\s\S]+?-----END [A-Z ]*PRIVATE KEY-----",
    r#"(?i:\b(?:[a-z0-9]+[_-])*(?:password|passwd|pwd|pass|secret|token|api[_-]?key|apikey|access[_-]?key|client[_-]?secret|auth[_-]?token)\b["']?\s*[=:]\s*["']?(?P<v>[^\s"'&,;]{3,}))"#,
    r"(?i:\b(?:Bearer|Basic)\s+(?P<v2>[A-Za-z0-9._~+/=-]{8,}))",
    r"\beyJ[A-Za-z0-9_-]{5,}\.[A-Za-z0-9_-]{5,}\.[A-Za-z0-9_-]{5,}",
    r"\b(?:AKIA|ASIA)[0-9A-Z]{16}\b",
    r"\b(?:sk|pk|rk)_(?:live|test)_[0-9A-Za-z]{16,}",
    r"\bgh[pousr]_[A-Za-z0-9]{36}\b",
    r"\bxox[baprs]-[A-Za-z0-9-]{10,}",
];

const USER: [&str; 5] = [
    r#"(?i:\b(?:user(?:name)?|uid|login|account|owner|sAMAccountName)\s*[=:]\s*"?(?P<v>[a-z_][\w.$-]{1,31}))"#,
    r"(?i:\bfor (?:invalid user |user )?(?P<v2>[a-z_][\w.$-]{1,31})(?= from\b))",
    r"(?i:\b(?:invalid|illegal) user (?P<v3>[a-z_][\w.$-]{1,31}))",
    r"(?<![\\/:.\w])[A-Z][\w-]{1,15}\\(?P<v4>[A-Za-z_][\w.$-]{1,31})(?![\\/\w])",
    r"\b(?:su|sudo)(?:\[\d+\])?:\s+(?P<v5>[a-z_][\w.$-]{1,31})\s*:",
];

/// Liste intégrée, dans l'ordre de priorité.
pub fn builtin() -> Vec<Detector> {
    // Deuxième mot d'une ligne de journal (syslog ou ISO 8601), ou nom préfixé et numéroté.
    let server = format!(
        r"(?im)^(?:[A-Z][a-z]{{2}}\s+\d{{1,2}}\s\d{{2}}:\d{{2}}:\d{{2}}|\d{{4}}-\d{{2}}-\d{{2}}[T ][\d:.+Z-]+)\s+(?P<v>[A-Za-z][\w-]*)(?=\s)|\b(?P<v2>{SERVER}[-_]?[A-Za-z0-9-]*\d[A-Za-z0-9-]*)\b"
    );
    let list: Vec<(&str, &str, &str, Check, String)> = vec![
        ("email", "Email", "user{n}@mail.example", Check::None, r"[A-Za-z0-9._%+-]+@(?:[A-Za-z0-9_-]+\.)+[A-Za-z]{2,}".into()),
        ("url", "URL", "https://url{n}.example", Check::None, r#"\b(?:https?|ftp|ldaps?|smb)://[^\s"'<>]+"#.into()),
        ("secret", "Secret, mot de passe", "SECRET_{n}", Check::None, SECRET.join("|")),
        ("ipv6", "Adresse IPv6", "2001:db8::{n}", Check::Ipv6, r"(?<![\w:.])(?=[0-9A-Fa-f:]*::?[0-9A-Fa-f])[0-9A-Fa-f]{0,4}(?::[0-9A-Fa-f]{0,4}){2,7}(?:%[\w.]+)?(?![\w:])".into()),
        ("mac", "Adresse MAC", "02:00:00:00:{mac}", Check::Mac, r"(?<![\w:.-])[0-9A-Fa-f]{2}(?:(?::[0-9A-Fa-f]{2}){5}|(?:-[0-9A-Fa-f]{2}){5})(?![\w:-])|(?<![\w.])[0-9A-Fa-f]{4}\.[0-9A-Fa-f]{4}\.[0-9A-Fa-f]{4}(?![\w.])".into()),
        ("sid", "SID Windows", "SID_{n}", Check::None, r"\bS-1-5-21(?:-\d{1,10}){3}(?:-\d{1,10})?\b".into()),
        ("home", "Dossier utilisateur", "USER_{n}", Check::Account, r#"(?i)(?:\b[a-z]:\\Users\\|\\\\[^\\\s]+\\Users\\|/home/|/Users/)(?P<v>[^\\/\s"':*?<>|]+)"#.into()),
        ("server", "Nom de serveur", "SRV_{n}", Check::None, server),
        ("user", "Nom d'utilisateur", "USER_{n}", Check::Account, USER.join("|")),
        // Écarte les fichiers de réglages locaux (settings.local.json). Noms connus seulement :
        // « acme.local.json » peut porter un vrai domaine interne et reste masqué.
        ("domain", "Nom de domaine", "domain{n}.example", Check::None, r"(?i)(?<![\w.-])(?!(?:settings|config|appsettings|application|docker-compose|compose|claude)\.local\.(?:jsonc?|ya?ml|toml|ini|md|[cm]?[jt]s|php|py|properties)(?![\w-]|\.\w))(?:[a-z0-9_](?:[a-z0-9_-]{0,61}[a-z0-9_])?\.)+(?:com|net|org|fr|ch|be|de|eu|uk|it|es|io|co|local|lan|corp|intra|internal|int|gov|edu|info|biz|cloud|online|tech)\b".into()),
        ("nir", "Numéro de sécurité sociale", "NIR_{n}", Check::Nir, r"(?<!\w)[12378] ?\d{2} ?(?:0[1-9]|1[0-2]|[2-9]\d) ?(?:\d{2}|2[ABab]) ?\d{3} ?\d{3} ?\d{2}(?!\w)".into()),
        ("phone", "Téléphone", "PHONE_{n}", Check::None, r"(?<![\w+.])(?:\+\d{1,3}[ .-]?(?:\(0\)[ .-]?)?\d{1,3}(?:[ .-]?\d{2,4}){2,4}|0[1-9](?:[ .-]?\d{2}){4})(?![\w.]?\d)".into()),
        ("iban", "IBAN", "IBAN_{n}", Check::Iban, r"\b[A-Z]{2}\d{2}(?: ?[A-Z0-9]{4}){2,7}(?: ?[A-Z0-9]{1,4})?\b".into()),
        ("rib", "RIB", "RIB_{n}", Check::Rib, r"(?<!\d)\d{5} ?\d{5} ?[A-Z0-9]{11} ?\d{2}(?!\d)".into()),
        ("card", "Carte bancaire", "CARD_{n}", Check::Card, r"(?<!\d)(?:\d[ -]?){12,18}\d(?!\d)".into()),
    ];
    list.into_iter()
        .map(|(id, name, token, check, pattern)| Detector {
            id: id.into(),
            name: name.into(),
            pattern,
            token: token.into(),
            check,
            on: true,
            builtin: true,
        })
        .collect()
}

/// Détecteurs intégrés à jour, avec l'état enregistré, suivis des détecteurs personnalisés.
pub fn merge(saved: &[StoredDetector]) -> Vec<Detector> {
    let mut out = builtin();
    for s in saved {
        match &s.custom {
            Some((name, pattern)) => out.push(Detector {
                id: s.id.clone(),
                name: name.clone(),
                pattern: pattern.clone(),
                token: s.token.clone(),
                check: Check::None,
                on: s.on,
                builtin: false,
            }),
            None => {
                if let Some(d) = out.iter_mut().find(|d| d.builtin && d.id == s.id) {
                    d.on = s.on;
                    d.token = s.token.clone();
                }
            }
        }
    }
    out
}

/// Compile, avec cache et limite de retour arrière (un motif personnalisé peut être coûteux).
pub fn compile(pattern: &str) -> Result<Arc<Regex>, String> {
    static CACHE: LazyLock<Mutex<HashMap<String, Arc<Regex>>>> = LazyLock::new(Default::default);
    let cache = || CACHE.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
    if let Some(r) = cache().get(pattern) {
        return Ok(r.clone());
    }
    // Hors du verrou : la compilation ne doit pas retenir les autres détecteurs.
    let r = RegexBuilder::new(pattern).backtrack_limit(2_000_000).build().map_err(|e| e.to_string())?;
    Ok(cache().entry(pattern.to_owned()).or_insert_with(|| Arc::new(r)).clone())
}

pub fn value_range(rx: &Regex, caps: &Captures) -> Range<usize> {
    rx.capture_names()
        .flatten()
        .find_map(|n| caps.name(n))
        .unwrap_or_else(|| caps.get(0).unwrap())
        .range()
}
