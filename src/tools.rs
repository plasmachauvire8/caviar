//! Réglages des outils d'IA pour passer par la passerelle : Claude Code (écrit sur
//! demande, dans son fichier de réglages), Codex et les autres (texte à copier).
use crate::lang::tr;
use crate::trf;
use serde_json::{Map, Value};
use std::path::{Path, PathBuf};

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
pub enum ClaudeState {
    /// Pas de fournisseur imposé : Claude Code va directement chez Anthropic.
    Direct,
    /// Passe par la passerelle sur ce port.
    Gateway,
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
fn write(path: &Path, m: &Map<String, Value>) -> Result<(), String> {
    let failed = |e: std::io::Error| trf!("{name} : écriture impossible ({e})", name = path.display(), e = e);
    if let Some(d) = path.parent() {
        std::fs::create_dir_all(d).map_err(failed)?;
    }
    let text = serde_json::to_string_pretty(m).expect("réglages sérialisables") + "\n";
    let tmp = path.with_extension("json.caviar-tmp");
    std::fs::write(&tmp, text).map_err(failed)?;
    std::fs::rename(&tmp, path).map_err(failed)
}

pub fn claude_state(path: &Path, port: u16) -> Result<ClaudeState, String> {
    let m = read(path)?;
    Ok(match m.get("env").and_then(|e| e.get(CLAUDE_KEY)).and_then(Value::as_str) {
        None => ClaudeState::Direct,
        Some(u) if u.trim_end_matches('/') == base_url(port) => ClaudeState::Gateway,
        Some(u) => ClaudeState::Other(u.to_owned()),
    })
}

/// Pose `env.ANTHROPIC_BASE_URL`, sans toucher au reste. Une copie du fichier d'origine
/// est gardée à côté la première fois.
pub fn claude_apply(path: &Path, port: u16) -> Result<(), String> {
    let mut m = read(path)?;
    if let ClaudeState::Other(u) = claude_state(path, port)? {
        return Err(trf!("Claude Code passe déjà par {url} : à retirer d'abord à la main", url = u));
    }
    let backup = path.with_extension("json.avant-caviar");
    if path.exists() && !backup.exists() {
        std::fs::copy(path, &backup).map_err(|e| trf!("{name} : copie impossible ({e})", name = backup.display(), e = e))?;
    }
    let env = m.entry("env").or_insert_with(|| Value::Object(Map::new()));
    let Some(env) = env.as_object_mut() else { return Err(tr("réglage « env » inattendu dans le fichier de Claude Code").into()) };
    env.insert(CLAUDE_KEY.into(), base_url(port).into());
    write(path, &m)
}

/// Retire la passerelle, et elle seule.
pub fn claude_remove(path: &Path, port: u16) -> Result<(), String> {
    if claude_state(path, port)? != ClaudeState::Gateway {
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

/// Réglage de Claude Code pour un seul projet (.claude/settings.local.json).
pub fn claude_snippet(port: u16) -> String {
    format!("{{\n  \"env\": {{\n    \"{CLAUDE_KEY}\": \"{}\"\n  }}\n}}\n", base_url(port))
}

/// Fournisseur pour Codex, à ajouter à %USERPROFILE%\.codex\config.toml.
pub fn codex_snippet(port: u16) -> String {
    let url = base_url(port);
    format!(
        "# {}\nmodel_provider = \"caviar\"\n\n[model_providers.caviar]\nname = \"Caviar\"\nbase_url = \"{url}/v1\"\nenv_key = \"OPENAI_API_KEY\"\nwire_api = \"responses\"\n\n# {}\n# base_url = \"{url}/backend-api/codex\"\n# requires_openai_auth = true\n",
        tr("Avec une clé d'API OpenAI (model_provider en tête de fichier, avant tout [tableau])"),
        tr("Connexion par compte ChatGPT : remplacer base_url et env_key par")
    )
}

/// Variables d'environnement reconnues par la plupart des outils.
pub fn env_snippet(port: u16) -> String {
    let url = base_url(port);
    format!("ANTHROPIC_BASE_URL={url}\nOPENAI_BASE_URL={url}/v1\n")
}

// ------------------------------------------------------------------ hooks d'un projet

/// Commande des hooks : caviar-cli.exe à côté de Caviar.exe, relié à la passerelle.
pub fn hook_command(port: u16) -> Option<String> {
    let cli = std::env::current_exe().ok()?.parent()?.join("caviar-cli.exe");
    cli.is_file().then(|| format!("\"{}\" hook --port {port}", cli.display().to_string().replace('\\', "/")))
}

fn is_ours(entry: &Value) -> bool {
    entry["hooks"].as_array().is_some_and(|h| {
        h.iter().any(|x| x["command"].as_str().is_some_and(|c| c.contains("caviar-cli") && c.contains(" hook")))
    })
}

/// Réglages locaux du projet : seul ce projet est concerné, et le fichier n'est pas partagé.
pub fn project_settings(dir: &Path) -> PathBuf {
    dir.join(".claude").join("settings.local.json")
}

pub fn hooks_installed(dir: &Path) -> bool {
    let Ok(m) = read(&project_settings(dir)) else { return false };
    ["UserPromptSubmit", "PreToolUse", "PostToolUse"]
        .iter()
        .all(|e| m.get("hooks").and_then(|h| h.get(*e)).and_then(Value::as_array).is_some_and(|a| a.iter().any(is_ours)))
}

/// Pose les hooks de Caviar dans le projet, sans toucher aux autres.
pub fn hooks_install(dir: &Path, port: u16) -> Result<(), String> {
    let command = hook_command(port).ok_or_else(|| tr("caviar-cli.exe absent à côté de Caviar.exe").to_owned())?;
    let path = project_settings(dir);
    let mut m = read(&path)?;
    let hooks = m.entry("hooks").or_insert_with(|| Value::Object(Map::new()));
    let Some(hooks) = hooks.as_object_mut() else { return Err(tr("réglage « hooks » inattendu dans le fichier du projet").into()) };
    // Analyse IA possible : jusqu'à deux minutes.
    let ours = serde_json::json!([{ "type": "command", "command": command, "timeout": 120 }]);
    for (event, matcher) in [("UserPromptSubmit", None), ("PreToolUse", Some("*")), ("PostToolUse", Some("*"))] {
        let list = hooks.entry(event).or_insert_with(|| Value::Array(vec![]));
        let Some(list) = list.as_array_mut() else { return Err(tr("réglage « hooks » inattendu dans le fichier du projet").into()) };
        list.retain(|e| !is_ours(e));
        let mut entry = serde_json::json!({ "hooks": ours });
        if let Some(m) = matcher {
            entry["matcher"] = m.into();
        }
        list.push(entry);
    }
    write(&path, &m)
}

/// Retire les hooks de Caviar du projet, et eux seuls.
pub fn hooks_remove(dir: &Path) -> Result<(), String> {
    let path = project_settings(dir);
    let mut m = read(&path)?;
    if let Some(hooks) = m.get_mut("hooks").and_then(Value::as_object_mut) {
        for list in hooks.values_mut().filter_map(Value::as_array_mut) {
            list.retain(|e| !is_ours(e));
        }
        hooks.retain(|_, v| v.as_array().is_none_or(|a| !a.is_empty()));
        if hooks.is_empty() {
            m.remove("hooks");
        }
    }
    write(&path, &m)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn claude_settings_are_changed_and_restored_without_loss() {
        let dir = std::env::temp_dir().join(format!("caviar-outils-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        let path = dir.join("settings.json");
        assert_eq!(claude_state(&path, 8484).unwrap(), ClaudeState::Direct);
        let before = "{\n  \"model\": \"opus\",\n  \"env\": { \"AUTRE\": \"1\" },\n  \"hooks\": {}\n}\n";
        std::fs::create_dir_all(&dir).unwrap();
        std::fs::write(&path, before).unwrap();
        claude_apply(&path, 8484).unwrap();
        assert_eq!(claude_state(&path, 8484).unwrap(), ClaudeState::Gateway);
        assert_eq!(claude_state(&path, 9000).unwrap(), ClaudeState::Other("http://127.0.0.1:8484".into()));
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
    fn project_hooks_are_added_and_removed_without_loss() {
        let dir = std::env::temp_dir().join(format!("caviar-hooks-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        let path = project_settings(&dir);
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        let theirs = r#"{"permissions":{"allow":["Bash(ls)"]},"hooks":{"PreToolUse":[{"matcher":"Bash","hooks":[{"type":"command","command":"autre.exe"}]}]}}"#;
        std::fs::write(&path, theirs).unwrap();
        // Sans caviar-cli.exe à côté du programme de test : refusé, fichier intact.
        if hook_command(8484).is_none() {
            assert!(hooks_install(&dir, 8484).is_err());
            assert_eq!(std::fs::read_to_string(&path).unwrap(), theirs);
        }
        // Pose à la main, comme le ferait hooks_install, puis retrait.
        let mut m = read(&path).unwrap();
        let ours = serde_json::json!({ "matcher": "*", "hooks": [{ "type": "command", "command": "\"C:/x/caviar-cli.exe\" hook --port 8484" }] });
        for e in ["UserPromptSubmit", "PreToolUse", "PostToolUse"] {
            let list = m.entry("hooks").or_insert(serde_json::json!({}))[e].as_array().cloned().unwrap_or_default();
            let mut list = list;
            list.push(ours.clone());
            m["hooks"][e] = list.into();
        }
        write(&path, &m).unwrap();
        assert!(hooks_installed(&dir));
        hooks_remove(&dir).unwrap();
        assert!(!hooks_installed(&dir));
        let after: Value = serde_json::from_str(&std::fs::read_to_string(&path).unwrap()).unwrap();
        assert_eq!(after, serde_json::from_str::<Value>(theirs).unwrap());
        let _ = std::fs::remove_dir_all(&dir);
    }
}
