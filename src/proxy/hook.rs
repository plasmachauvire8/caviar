//! Hooks de Claude Code, pour les outils qui ne passent pas par la passerelle (l'app de
//! bureau Claude) : résultats d'outils anonymisés avant que le modèle les lise, entrées
//! d'outils restaurées avant d'agir sur le poste, message non anonymisé bloqué, réponse
//! restaurée à l'affichage seulement (la conversation et le modèle gardent les remplaçants).
//! `caviar-cli hook` transmet chaque appel à Caviar ; sans réponse, il refuse lui-même.
use super::{body, dir_selected, journal::Part, Proxy};
use crate::lang::tr;
use crate::trf;
use fancy_regex::Regex;
use serde_json::{json, Value};
use std::io::Read;
use std::sync::LazyLock;
use tiny_http::{Header, Request, Response};

/// Adresse des hooks sur la passerelle.
pub const PATH: &str = "/caviar/hook";
const LIMIT: u64 = 50 * 1024 * 1024;

/// Outils qui agissent sur ce poste : leurs entrées sont restaurées. Les autres (recherche
/// web, serveurs MCP…) enverraient les vraies valeurs ailleurs : ils gardent les remplaçants.
const LOCAL_TOOLS: &[&str] =
    &["Bash", "PowerShell", "Read", "Write", "Edit", "MultiEdit", "NotebookEdit", "NotebookRead", "Glob", "Grep", "LS", "Monitor"];

fn event(input: &Value) -> &str {
    input["hook_event_name"].as_str().unwrap_or("")
}

/// Réponse prudente quand Caviar ne peut pas traiter l'appel : message bloqué, outil
/// refusé, résultat masqué (même forme, chaque texte remplacé par `why`).
pub fn closed(input: &Value, why: &str) -> Value {
    match event(input) {
        "UserPromptSubmit" => json!({ "decision": "block", "reason": why }),
        "PreToolUse" => json!({ "hookSpecificOutput": {
            "hookEventName": "PreToolUse", "permissionDecision": "deny", "permissionDecisionReason": why } }),
        "PostToolUse" => {
            let mut out = input["tool_response"].clone();
            let masked = format!("[{why}]");
            if out.is_string() {
                out = masked.into();
            } else {
                body::each_string(&mut out, &mut |s| *s = masked.clone());
            }
            json!({ "hookSpecificOutput": { "hookEventName": "PostToolUse", "updatedToolOutput": out } })
        }
        _ => json!({}),
    }
}

/// Balises dont l'application entoure un texte collé. Leur identifiant (« e8d6 ») vient d'elle,
/// pas de l'utilisateur : anonymisé, il ferait bloquer jusqu'au texte déjà anonymisé.
static PASTE_TAG: LazyLock<Regex> = LazyLock::new(|| Regex::new(r#"</?pasted_content id="[0-9a-f]{1,8}">"#).unwrap());

/// Textes d'un message, sans les balises de collage : ce qui est tapé et chaque texte collé.
fn message_texts(prompt: &str) -> Vec<String> {
    let mut out = vec![];
    let mut from = 0;
    for tag in PASTE_TAG.find_iter(prompt).flatten() {
        out.push(&prompt[from..tag.start()]);
        from = tag.end();
    }
    if from == 0 {
        return vec![prompt.to_owned()];
    }
    out.push(&prompt[from..]);
    out.into_iter().map(|t| t.trim_matches(['\r', '\n'])).filter(|t| !t.trim().is_empty()).map(str::to_owned).collect()
}

impl Proxy {
    /// Version anonymisée de chaque texte d'un message, et ce qu'en montrera l'historique.
    /// Un texte déjà passé par Caviar redonne le même.
    fn protect_message(&self, texts: &[String]) -> Result<(Vec<String>, Vec<Part>), String> {
        let mut out = vec![];
        let mut parts = vec![];
        for text in texts {
            let mut value = Value::String(text.clone());
            let restored = self.restore(&mut value);
            if self.is_issued(text) {
                parts.extend(restored.into_iter().map(Part::reversed));
                out.push(text.clone());
                continue;
            }
            // Restauré puis anonymisé : mêmes remplaçants que la première fois.
            parts.extend(self.protect(&mut value, "hook UserPromptSubmit")?);
            out.push(value.as_str().unwrap_or_default().to_owned());
        }
        Ok((out, parts))
    }

    /// Réponse au hook décrit par `input` (le JSON que Claude Code lui donne).
    pub fn hook_answer(&self, input: &Value) -> Value {
        let config = self.config();
        let cwd = input["cwd"].as_str().unwrap_or("");
        // Passerelle coupée, ou projet hors de la liste ou exclu : rien à faire.
        if !config.anonymize || !dir_selected(cwd, &config.projects, &config.excluded_projects) {
            return json!({});
        }
        let failed = |e: String| closed(input, &trf!("Caviar : {e}", e = e));
        match event(input) {
            "UserPromptSubmit" => {
                let prompt = input["prompt"].as_str().unwrap_or("");
                let texts = message_texts(prompt);
                let (again, parts) = match self.protect_message(&texts) {
                    Ok(done) => done,
                    Err(e) => return failed(e),
                };
                let passed = again == texts;
                self.note(if passed { tr("Message") } else { tr("Message bloqué") }, true, parts);
                if passed {
                    return json!({});
                }
                // Recollé en un seul bloc, ou morceau par morceau.
                let whole = again.join("\n\n");
                again.iter().chain([&whole]).for_each(|t| self.issue(t));
                let copied = self.clipboard.load(std::sync::atomic::Ordering::Relaxed) && crate::clipboard::copy(&whole).is_some();
                let reason = match copied {
                    true => tr("Caviar : message non anonymisé, pas envoyé. Sa version anonymisée est dans le presse-papiers : coller (Ctrl+V) puis envoyer. Ctrl+Alt+A anonymise le champ avant l'envoi."),
                    false => tr("Caviar : message non anonymisé, pas envoyé. Ctrl+Alt+A dans le champ l'anonymise avant l'envoi."),
                };
                json!({ "decision": "block", "reason": reason, "hookSpecificOutput": {
                    "hookEventName": "UserPromptSubmit", "suppressOriginalPrompt": true } })
            }
            "PreToolUse" => {
                let tool = input["tool_name"].as_str().unwrap_or("");
                if !LOCAL_TOOLS.contains(&tool) {
                    return json!({});
                }
                let mut tool_input = input["tool_input"].clone();
                let parts = self.restore(&mut tool_input);
                self.note(tool, false, parts);
                if tool_input == input["tool_input"] {
                    return json!({});
                }
                json!({ "hookSpecificOutput": { "hookEventName": "PreToolUse", "updatedInput": tool_input } })
            }
            "PostToolUse" => {
                let mut out = input["tool_response"].clone();
                let tool = input["tool_name"].as_str().unwrap_or("?");
                match self.protect(&mut out, &format!("hook {tool}")) {
                    Ok(parts) => self.note(tool, true, parts),
                    Err(e) => return failed(e),
                }
                if out == input["tool_response"] {
                    return json!({});
                }
                json!({ "hookSpecificOutput": { "hookEventName": "PostToolUse", "updatedToolOutput": out } })
            }
            // Lignes entières, sauf à la fin du message : aucun remplaçant n'est coupé.
            "MessageDisplay" if config.restore_display => {
                let mut shown = input["delta"].clone();
                let parts = self.restore(&mut shown);
                if shown == input["delta"] {
                    return json!({});
                }
                self.note(tr("Réponse affichée"), false, parts);
                json!({ "hookSpecificOutput": { "hookEventName": "MessageDisplay", "displayContent": shown } })
            }
            _ => json!({}),
        }
    }

    pub(super) fn hook(&self, mut request: Request) {
        let mut raw = vec![];
        let _ = request.as_reader().take(LIMIT).read_to_end(&mut raw);
        let answer = match serde_json::from_slice::<Value>(&raw) {
            Ok(input) => self.hook_answer(&input),
            Err(_) => json!({ "decision": "block", "reason": tr("Caviar : appel de hook illisible") }),
        };
        let kind = Header::from_bytes("Content-Type", "application/json").expect("en-tête valide");
        let _ = request.respond(Response::from_string(answer.to_string()).with_header(kind));
    }
}

/// Outils qui lisent les mêmes réglages que l'application de bureau mais passent par la
/// passerelle. Une origine inconnue reste protégée.
fn uses_gateway(entrypoint: Option<&str>) -> bool {
    matches!(entrypoint, Some("cli" | "sdk-cli" | "claude-vscode"))
}

/// `caviar-cli hook [--port n] [--desktop]` : lit l'appel sur l'entrée standard, le transmet à Caviar et
/// écrit sa réponse. `--desktop` : sans effet hors de l'application de bureau. Caviar injoignable : réponse prudente, rien ne passe en clair.
pub fn cli(args: Vec<String>) -> std::process::ExitCode {
    let mut port = 8484u16;
    let mut desktop = false;
    let mut it = args.into_iter();
    while let Some(a) = it.next() {
        if a == "--port" {
            port = it.next().and_then(|p| p.parse().ok()).unwrap_or(port);
        }
        desktop |= a == "--desktop";
    }
    if desktop && uses_gateway(std::env::var("CLAUDE_CODE_ENTRYPOINT").ok().as_deref()) {
        println!("{{}}");
        return std::process::ExitCode::SUCCESS;
    }
    let mut raw = String::new();
    let _ = std::io::stdin().read_to_string(&mut raw);
    let input: Value = serde_json::from_str(&raw).unwrap_or(Value::Null);
    let agent: ureq::Agent = ureq::Agent::config_builder()
        .http_status_as_error(false)
        .proxy(None)
        .timeout_global(Some(std::time::Duration::from_secs(110)))
        .build()
        .into();
    let url = format!("http://127.0.0.1:{port}{PATH}");
    let answer = agent
        .post(&url)
        .header("Content-Type", "application/json")
        .send(raw.as_str())
        .ok()
        .filter(|r| r.status().is_success())
        .and_then(|mut r| r.body_mut().with_config().limit(LIMIT).read_to_string().ok())
        .and_then(|t| serde_json::from_str::<Value>(&t).ok());
    let answer = answer.unwrap_or_else(|| closed(&input, tr("Caviar n'est pas lancé : rien n'est transmis en clair")));
    println!("{answer}");
    std::process::ExitCode::SUCCESS
}
