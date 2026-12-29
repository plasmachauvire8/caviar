//! Réglages des outils d'IA, écrits sur demande : Claude Code en ligne de commande et Codex
//! passent par la passerelle, l'application de bureau Claude par des hooks.
use crate::lang::tr;
use crate::trf;
use serde_json::{Map, Value};
use std::path::{Path, PathBuf};
use toml_edit::{value, DocumentMut, Item, Table};

const CLAUDE_KEY: &str = "ANTHROPIC_BASE_URL";

pub fn base_url(port: u16) -> String {
    format!("http://127.0.0.1:{port}")
}

/// Fichier de réglages de Claude Code pour ce compte (application et ligne de commande).
pub fn claude_settings() -> PathBuf {
    match std::env::var_os("CLAUDE_CONFIG_DIR") {
        Some(d) => PathBuf::from(d).join("settings.json"),
        None => PathBuf::from(std::env::var_os("USERPROFILE").unwrap_or_default()).join(".claude").join("settings.json"),
    }
}

#[derive(Debug, PartialEq)]
pub enum State {
    /// Protégé par Caviar.
    Ok,
    /// Rien de posé : l'outil va directement chez son fournisseur.
    Off,
    /// Posé par Caviar, mais avec un ancien port, une ancienne connexion ou un programme déplacé.
    Stale,
    /// Une autre adresse, posée par quelqu'un d'autre : on n'y touche pas.
    Other(String),
}

fn read(path: &Path) -> Result<Map<String, Value>, String> {
    let text = match std::fs::read_to_string(path) {
        Ok(t) => t,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(Map::new()),
        Err(e) => return Err(trf!("{name} : ouverture impossible ({e})", name = path.display(), e = e)),
    };
    if text.trim().is_empty() {
        return Ok(Map::new());
    }
    match serde_json::from_str::<Value>(text.trim_start_matches('\u{feff}')) {
        Ok(Value::Object(m)) => Ok(m),
        _ => Err(trf!("{name} : fichier illisible, laissé tel quel", name = path.display())),
    }
}

/// Écriture puis renommage : une coupure ne laisse pas un fichier tronqué.
fn write_text(path: &Path, text: String) -> Result<(), String> {
    let failed = |e: std::io::Error| trf!("{name} : écriture impossible ({e})", name = path.display(), e = e);
    if let Some(d) = path.parent() {
        std::fs::create_dir_all(d).map_err(failed)?;
    }
    let tmp = path.with_extension("caviar-tmp");
    std::fs::write(&tmp, text).map_err(failed)?;
    std::fs::rename(&tmp, path).map_err(failed)
}

fn write(path: &Path, m: &Map<String, Value>) -> Result<(), String> {
    write_text(path, serde_json::to_string_pretty(m).expect("réglages sérialisables") + "\n")
}

/// Copie du fichier d'origine, gardée à côté la première fois.
fn back_up(path: &Path, extension: &str) -> Result<(), String> {
    let backup = path.with_extension(format!("{extension}.avant-caviar"));
    if path.exists() && !backup.exists() {
        std::fs::copy(path, &backup).map_err(|e| trf!("{name} : copie impossible ({e})", name = backup.display(), e = e))?;
    }
    Ok(())
}

pub fn claude_state(path: &Path, port: u16) -> Result<State, String> {
    let m = read(path)?;
    Ok(match m.get("env").and_then(|e| e.get(CLAUDE_KEY)).and_then(Value::as_str) {
        None => State::Off,
        Some(u) if u.trim_end_matches('/') == base_url(port) => State::Ok,
        Some(u) => State::Other(u.to_owned()),
    })
}

/// Pose `env.ANTHROPIC_BASE_URL`, sans toucher au reste. Une copie du fichier d'origine
/// est gardée à côté la première fois.
pub fn claude_apply(path: &Path, port: u16) -> Result<(), String> {
    let mut m = read(path)?;
    if let State::Other(u) = claude_state(path, port)? {
        return Err(trf!("Claude Code passe déjà par {url} : à retirer d'abord à la main", url = u));
    }
    back_up(path, "json")?;
    let env = m.entry("env").or_insert_with(|| Value::Object(Map::new()));
    let Some(env) = env.as_object_mut() else { return Err(tr("réglage « env » inattendu dans le fichier de Claude Code").into()) };
    env.insert(CLAUDE_KEY.into(), base_url(port).into());
    write(path, &m)
}

/// Retire la passerelle, et elle seule.
pub fn claude_remove(path: &Path, port: u16) -> Result<(), String> {
    if claude_state(path, port)? != State::Ok {
        return Ok(());
    }
    let mut m = read(path)?;
    if let Some(env) = m.get_mut("env").and_then(Value::as_object_mut) {
        env.remove(CLAUDE_KEY);
        if env.is_empty() {
            m.remove("env");
        }
    }
    write(path, &m)
}

// ------------------------------------------------------------------ Codex

const CODEX_ID: &str = "caviar";

/// Dossier de Codex, commun à l'application de bureau, à la ligne de commande et aux éditeurs.
pub fn codex_dir() -> PathBuf {
    match std::env::var_os("CODEX_HOME") {
        Some(d) => PathBuf::from(d),
        None => PathBuf::from(std::env::var_os("USERPROFILE").unwrap_or_default()).join(".codex"),
    }
}

/// Adresse selon la connexion de Codex : clé d'API, ou compte ChatGPT (cas par défaut).
fn codex_url(dir: &Path, port: u16) -> String {
    let auth = read(&dir.join("auth.json")).unwrap_or_default();
    let api_key = match auth.get("auth_mode").and_then(Value::as_str) {
        Some(mode) => mode.eq_ignore_ascii_case("apikey"),
        None => auth.get("OPENAI_API_KEY").is_some_and(Value::is_string),
    };
    format!("{}{}", base_url(port), if api_key { "/v1" } else { "/backend-api/codex" })
}

fn codex_read(path: &Path) -> Result<DocumentMut, String> {
    match std::fs::read_to_string(path) {
        Ok(t) => t.trim_start_matches('\u{feff}').parse().map_err(|_| trf!("{name} : fichier illisible, laissé tel quel", name = path.display())),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(DocumentMut::new()),
        Err(e) => Err(trf!("{name} : ouverture impossible ({e})", name = path.display(), e = e)),
    }
}

pub fn codex_state(dir: &Path, port: u16) -> Result<State, String> {
    let doc = codex_read(&dir.join("config.toml"))?;
    let provider = doc.get("model_provider").and_then(|v| v.as_str()).unwrap_or("openai");
    let url = doc.get("model_providers").and_then(|p| p.get(provider)).and_then(|p| p.get("base_url")).and_then(|u| u.as_str());
    Ok(match (provider, url) {
        (CODEX_ID, Some(u)) if u == codex_url(dir, port) => State::Ok,
        // Port ou connexion changés depuis : à reposer.
        (CODEX_ID, _) => State::Stale,
        ("openai", _) => match doc.get("openai_base_url").and_then(|u| u.as_str()) {
            Some(u) => State::Other(u.to_owned()),
            None => State::Off,
        },
        (other, u) => State::Other(u.unwrap_or(other).to_owned()),
    })
}

/// Pose le fournisseur « caviar » dans config.toml, sans toucher au reste ni aux commentaires.
pub fn codex_apply(dir: &Path, port: u16) -> Result<(), String> {
    if let State::Other(u) = codex_state(dir, port)? {
        return Err(trf!("Codex passe déjà par {url} : à retirer d'abord à la main", url = u));
    }
    let path = dir.join("config.toml");
    let mut doc = codex_read(&path)?;
    let mut ours = Table::new();
    ours["name"] = value("Caviar");
    ours["base_url"] = value(codex_url(dir, port));
    ours["requires_openai_auth"] = value(true);
    ours["wire_api"] = value("responses");
    let providers = doc.entry("model_providers").or_insert_with(|| {
        let mut t = Table::new();
        t.set_implicit(true);
        Item::Table(t)
    });
    let Some(providers) = providers.as_table_like_mut() else {
        return Err(tr("réglage « model_providers » inattendu dans le fichier de Codex").into());
    };
    providers.insert(CODEX_ID, Item::Table(ours));
    doc["model_provider"] = value(CODEX_ID);
    back_up(&path, "toml")?;
    write_text(&path, doc.to_string())
}

/// Retire le fournisseur « caviar », et lui seul.
pub fn codex_remove(dir: &Path) -> Result<(), String> {
    let path = dir.join("config.toml");
    let mut doc = codex_read(&path)?;
    if doc.get("model_provider").and_then(|v| v.as_str()) == Some(CODEX_ID) {
        doc.remove("model_provider");
    }
    if let Some(p) = doc.get_mut("model_providers").and_then(|p| p.as_table_like_mut()) {
        p.remove(CODEX_ID);
        if p.is_empty() {
            doc.remove("model_providers");
        }
    }
    write_text(&path, doc.to_string())
}

// ------------------------------------------------------------------ hooks de l'application de bureau Claude

/// Commande des hooks : Caviar.exe lui-même, relié à la passerelle ; aucun autre fichier requis.
/// `--desktop` : sans effet dans le terminal et VS Code, qui lisent les mêmes réglages mais
/// passent, eux, par la passerelle.
pub fn hook_command(port: u16) -> Option<String> {
    let exe = std::env::current_exe().ok()?;
    Some(format!("\"{}\" hook --port {port} --desktop", exe.display().to_string().replace('\\', "/")))
}

/// Posé par Caviar, quel que soit le nom du programme ; caviar-cli jusqu'à la 0.9.0.
fn is_ours(entry: &Value) -> bool {
    let ours = |c: &str| (c.contains("caviar-cli") && c.contains(" hook")) || (c.contains(" hook --port ") && c.ends_with(" --desktop"));
    entry["hooks"].as_array().is_some_and(|h| h.iter().any(|x| x["command"].as_str().is_some_and(ours)))
}

const EVENTS: [&str; 4] = ["UserPromptSubmit", "PreToolUse", "PostToolUse", "MessageDisplay"];

/// Réglages locaux d'un projet : les versions précédentes de Caviar y posaient les hooks.
pub fn project_settings(dir: &Path) -> PathBuf {
    dir.join(".claude").join("settings.local.json")
}

/// État des hooks dans un fichier de réglages ; `command` : celle attendue.
pub fn hooks_state(path: &Path, command: Option<&str>) -> Result<State, String> {
    let m = read(path)?;
    let lists = EVENTS.map(|e| m.get("hooks").and_then(|h| h.get(e)).and_then(Value::as_array));
    let any = |test: &dyn Fn(&Value) -> bool| lists.iter().filter(|l| l.is_some_and(|a| a.iter().any(test))).count();
    let current = |e: &Value| e["hooks"].as_array().is_some_and(|h| h.iter().any(|x| x["command"].as_str().is_some_and(|c| Some(c) == command)));
    Ok(match (any(&current), any(&is_ours)) {
        _ if m.get("disableAllHooks").and_then(Value::as_bool) == Some(true) => State::Stale,
        (n, _) if n == EVENTS.len() => State::Ok,
        (_, 0) => State::Off,
        _ => State::Stale,
    })
}

/// Pose les hooks de Caviar, sans toucher aux autres.
pub fn hooks_install(path: &Path, command: &str) -> Result<(), String> {
    let mut m = read(path)?;
    if m.get("disableAllHooks").and_then(Value::as_bool) == Some(true) {
        return Err(tr("hooks désactivés dans les réglages de Claude Code (disableAllHooks)").into());
    }
    let hooks = m.entry("hooks").or_insert_with(|| Value::Object(Map::new()));
    let Some(hooks) = hooks.as_object_mut() else { return Err(tr("réglage « hooks » inattendu dans le fichier de Claude Code").into()) };
    for event in EVENTS {
        let list = hooks.entry(event).or_insert_with(|| Value::Array(vec![]));
        let Some(list) = list.as_array_mut() else { return Err(tr("réglage « hooks » inattendu dans le fichier de Claude Code").into()) };
        list.retain(|e| !is_ours(e));
        // Analyse IA possible : jusqu'à deux minutes. L'affichage, lui, n'attend pas.
        let timeout = if event == "MessageDisplay" { 10 } else { 120 };
        let mut entry = serde_json::json!({ "hooks": [{ "type": "command", "command": command, "timeout": timeout }] });
        if event.ends_with("ToolUse") {
            entry["matcher"] = "*".into();
        }
        list.push(entry);
    }
    back_up(path, "json")?;
    write(path, &m)
}

/// Retire les hooks de Caviar, et eux seuls. Rien à retirer : fichier intact.
pub fn hooks_remove(path: &Path) -> Result<(), String> {
    if hooks_state(path, None)? == State::Off {
        return Ok(());
    }
    let mut m = read(path)?;
    if let Some(hooks) = m.get_mut("hooks").and_then(Value::as_object_mut) {
        for list in hooks.values_mut().filter_map(Value::as_array_mut) {
            list.retain(|e| !is_ours(e));
        }
        hooks.retain(|_, v| v.as_array().is_none_or(|a| !a.is_empty()));
        if hooks.is_empty() {
            m.remove("hooks");
        }
    }
    write(path, &m)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn claude_settings_are_changed_and_restored_without_loss() {
        let dir = std::env::temp_dir().join(format!("caviar-outils-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        let path = dir.join("settings.json");
        assert_eq!(claude_state(&path, 8484).unwrap(), State::Off);
        let before = "{\n  \"model\": \"opus\",\n  \"env\": { \"AUTRE\": \"1\" },\n  \"hooks\": {}\n}\n";
        std::fs::create_dir_all(&dir).unwrap();
        std::fs::write(&path, before).unwrap();
        claude_apply(&path, 8484).unwrap();
        assert_eq!(claude_state(&path, 8484).unwrap(), State::Ok);
        assert_eq!(claude_state(&path, 9000).unwrap(), State::Other("http://127.0.0.1:8484".into()));
        assert!(claude_apply(&path, 9000).is_err());
        let text = std::fs::read_to_string(&path).unwrap();
        assert!(text.find("model").unwrap() < text.find("hooks").unwrap(), "ordre gardé : {text}");
        assert_eq!(std::fs::read_to_string(path.with_extension("json.avant-caviar")).unwrap(), before);
        claude_remove(&path, 8484).unwrap();
        let after: Value = serde_json::from_str(&std::fs::read_to_string(&path).unwrap()).unwrap();
        assert_eq!(after, serde_json::from_str::<Value>(before).unwrap());
        std::fs::write(&path, "pas du json").unwrap();
        assert!(claude_apply(&path, 8484).is_err());
        assert_eq!(std::fs::read_to_string(&path).unwrap(), "pas du json");
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn hooks_are_added_and_removed_without_loss() {
        let dir = std::env::temp_dir().join(format!("caviar-hooks-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let path = dir.join("settings.json");
        let theirs = r#"{"permissions":{"allow":["Bash(ls)"]},"hooks":{"PreToolUse":[{"matcher":"Bash","hooks":[{"type":"command","command":"autre.exe"}]}]}}"#;
        std::fs::write(&path, theirs).unwrap();
        let command = "\"C:/x/Caviar (1).exe\" hook --port 8484 --desktop";
        assert_eq!(hooks_state(&path, Some(command)).unwrap(), State::Off);
        // Un ancien port est remplacé, pas doublé.
        hooks_install(&path, "\"C:/x/caviar-cli.exe\" hook --port 9000").unwrap();
        assert_eq!(hooks_state(&path, Some(command)).unwrap(), State::Stale);
        hooks_install(&path, command).unwrap();
        assert_eq!(hooks_state(&path, Some(command)).unwrap(), State::Ok);
        assert_eq!(read(&path).unwrap()["hooks"]["PreToolUse"].as_array().unwrap().len(), 2);
        hooks_remove(&path).unwrap();
        let after: Value = serde_json::from_str(&std::fs::read_to_string(&path).unwrap()).unwrap();
        assert_eq!(after, serde_json::from_str::<Value>(theirs).unwrap());
        std::fs::write(&path, r#"{"disableAllHooks":true}"#).unwrap();
        assert!(hooks_install(&path, command).is_err());
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn codex_config_is_changed_and_restored_without_loss() {
        let dir = std::env::temp_dir().join(format!("caviar-codex-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let path = dir.join("config.toml");
        let before = "# à garder\nmodel = \"gpt-5\"\n\n[mcp_servers.x]\ncommand = \"y\" # ici aussi\n";
        std::fs::write(&path, before).unwrap();
        assert_eq!(codex_state(&dir, 8484).unwrap(), State::Off);
        codex_apply(&dir, 8484).unwrap();
        assert_eq!(codex_state(&dir, 8484).unwrap(), State::Ok);
        let text = std::fs::read_to_string(&path).unwrap();
        assert!(text.contains("http://127.0.0.1:8484/backend-api/codex"), "{text}");
        assert!(text.find("model_provider =").unwrap() < text.find("[mcp_servers.x]").unwrap(), "{text}");
        // Port changé, puis connexion par clé d'API : à reposer.
        assert_eq!(codex_state(&dir, 9000).unwrap(), State::Stale);
        std::fs::write(dir.join("auth.json"), r#"{"OPENAI_API_KEY":"sk-essai"}"#).unwrap();
        assert_eq!(codex_state(&dir, 8484).unwrap(), State::Stale);
        codex_apply(&dir, 8484).unwrap();
        assert!(std::fs::read_to_string(&path).unwrap().contains("http://127.0.0.1:8484/v1"));
        codex_remove(&dir).unwrap();
        assert_eq!(std::fs::read_to_string(&path).unwrap(), before);
        std::fs::write(&path, "model_provider = \"azure\"\n").unwrap();
        assert_eq!(codex_state(&dir, 8484).unwrap(), State::Other("azure".into()));
        assert!(codex_apply(&dir, 8484).is_err());
        let _ = std::fs::remove_dir_all(&dir);
    }
}
