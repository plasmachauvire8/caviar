//! Anonymisation d'une requête et restauration d'une réponse, au format des API
//! Anthropic et OpenAI. Règle : tout texte est traité, sauf ce qui est structurel.
//! Un champ inconnu est donc anonymisé plutôt que transmis en clair.
use crate::engine::{self, detectors::Detector, Keyword, Mapping, Options, Request, Row};
use crate::lang::tr;
use crate::proxy::journal::Part;
use serde_json::Value;
use std::collections::{HashMap, HashSet};
use std::hash::{DefaultHasher, Hash, Hasher};

/// Champs de structure, transmis tels quels. Sans effet dans les arguments d'un outil,
/// où les mêmes noms peuvent porter des données (`{"name": "marie"}`).
const KEPT: &[&str] = &[
    "anthropic_version", "cache_control", "call_id", "effort", "encrypted_content", "finish_reason", "id", "include", "item_id",
    "media_type", "model", "name", "object", "previous_response_id", "prompt_cache_key", "role", "service_tier", "signature",
    "status", "stop_reason", "stream", "stream_options", "thinking", "tool_call_id", "tool_choice", "tool_use_id", "truncation",
    "type", "verbosity",
];

/// Règles de remplacement, communes à toutes les requêtes.
#[derive(Clone)]
pub struct Rules {
    pub keywords: Vec<Keyword>,
    pub detectors: Vec<Detector>,
    pub exclusions: HashSet<String>,
    pub options: Options,
}

impl Rules {
    fn request(&self) -> Request<'_> {
        Request { keywords: &self.keywords, detectors: &self.detectors, exclusions: &self.exclusions, options: &self.options }
    }

    /// Anonymise une requête. `Err` : elle contient ce qui ne peut pas l'être, ne rien
    /// envoyer. Rend le nombre de remplacements et les textes traités, sauf les définitions
    /// d'outils (longues, sans intérêt pour l'historique).
    pub fn anonymize(&self, body: &mut Value, map: &mut Mapping, allow_binary: bool) -> Result<(usize, Vec<Part>), String> {
        let req = self.request();
        let (mut n, mut parts) = (0, vec![]);
        let mut tools = body.get_mut("tools").map(Value::take);
        walk(body, false, allow_binary, &mut |s| {
            let out = engine::anonymize(s, &req, map);
            n += out.spans.len();
            let rows = engine::summary(s, &out);
            let before = std::mem::replace(s, out.text);
            parts.push(Part { before, after: s.clone(), count: out.spans.len(), rows });
        })?;
        if let Some(tools) = &mut tools {
            walk(tools, false, allow_binary, &mut |s| {
                let out = engine::anonymize(s, &req, map);
                n += out.spans.len();
                *s = out.text;
            })?;
            body["tools"] = tools.take();
        }
        Ok((n, parts))
    }

    /// Rend les textes traités.
    pub fn restore(&self, body: &mut Value, map: &Mapping) -> Vec<Part> {
        let mut parts = vec![];
        // Sans refus possible : les contenus binaires sont admis au retour.
        let _ = walk(body, false, true, &mut |s| self.restore_part(s, map, &mut parts));
        parts
    }

    /// Restaure sur place et note le texte dans `parts`.
    fn restore_part(&self, s: &mut String, map: &Mapping, parts: &mut Vec<Part>) {
        let (text, rows) = self.restore_text(s, map);
        let before = std::mem::replace(s, text);
        parts.push(Part { before, after: s.clone(), count: rows.iter().map(|r| r.count).sum(), rows });
    }

    /// Texte restauré et valeurs rétablies.
    pub fn restore_text(&self, text: &str, map: &Mapping) -> (String, Vec<Row>) {
        let out = engine::restore_exact(text, &self.request(), map);
        let rows = engine::summary(text, &out);
        (out.text, rows)
    }

    /// Arguments d'un outil : du JSON écrit dans une chaîne, qu'il faut relire pour que les
    /// valeurs contenant des guillemets ou des barres restent correctement échappées.
    pub fn restore_arguments(&self, json: &str, map: &Mapping, parts: &mut Vec<Part>) -> String {
        match serde_json::from_str::<Value>(json) {
            Ok(mut v) => {
                let _ = walk(&mut v, true, true, &mut |s| self.restore_part(s, map, parts));
                v.to_string()
            }
            Err(_) => {
                let mut s = json.to_owned();
                self.restore_part(&mut s, map, parts);
                s
            }
        }
    }
}

/// Textes d'une requête à soumettre à l'analyse par IA : ceux que l'anonymisation
/// traitera, sauf les définitions d'outils, longues, identiques d'une requête à l'autre et
/// sans donnée personnelle.
pub fn texts(body: &Value) -> Vec<String> {
    let mut copy = body.clone();
    if let Some(o) = copy.as_object_mut() {
        o.remove("tools");
    }
    let mut out = vec![];
    let _ = walk(&mut copy, false, true, &mut |s| out.push(std::mem::take(s)));
    out
}

/// Applique `f` à chaque chaîne non structurelle d'une valeur (contenu binaire compris).
pub fn each_string(v: &mut Value, f: &mut dyn FnMut(&mut String)) {
    let _ = walk(v, false, true, f);
}

/// Appels d'outils écrits par le modèle. Restaurés avant d'agir sur le poste, ils reviennent
/// ainsi dans la conversation au tour suivant : le modèle doit alors retrouver les siens, au
/// caractère près. Clé : empreinte de l'appel restauré ; valeur : ce que le modèle avait écrit,
/// `None` si la restauration n'y avait rien changé.
#[derive(Default)]
pub struct Calls(HashMap<u64, Option<Value>>);

/// Arguments sous une forme unique : objet, qu'ils soient ou non écrits dans une chaîne.
fn parsed(args: &Value) -> Value {
    let inner = args.as_str().and_then(|s| serde_json::from_str::<Value>(s).ok()).filter(Value::is_object);
    inner.unwrap_or_else(|| args.clone())
}

/// Insensible à l'ordre des champs, qu'un outil peut changer.
fn call_key(args: &Value) -> u64 {
    let mut v = parsed(args);
    v.sort_all_objects();
    let mut h = DefaultHasher::new();
    v.to_string().hash(&mut h);
    h.finish()
}

/// Visite les arguments de chaque appel d'outil, toujours dans le même ordre.
fn each_call(v: &mut Value, f: &mut dyn FnMut(&mut Value)) {
    match v {
        Value::Array(a) => a.iter_mut().for_each(|x| each_call(x, f)),
        Value::Object(o) => {
            let field = match o.get("type").and_then(Value::as_str) {
                Some("tool_use" | "server_tool_use" | "mcp_tool_use" | "custom_tool_call") => "input",
                Some("local_shell_call" | "shell_call") => "action",
                // Fonctions d'OpenAI, dans les deux API.
                _ => "arguments",
            };
            match o.get_mut(field) {
                Some(args) => f(args),
                None => o.values_mut().for_each(|x| each_call(x, f)),
            }
        }
        _ => {}
    }
}

impl Calls {
    /// Retient un appel : `written` par le modèle, `restored` pour l'outil.
    pub fn learn(&mut self, written: &Value, restored: &Value) {
        let known = self.0.entry(call_key(restored)).or_default();
        if parsed(written) != parsed(restored) {
            *known = Some(parsed(written));
        }
    }

    /// Retient tous les appels d'une réponse, avant et après restauration.
    pub fn learn_all(&mut self, written: &mut Value, restored: &mut Value) {
        let mut all = vec![];
        each_call(written, &mut |a| all.push(a.clone()));
        let mut all = all.into_iter();
        each_call(restored, &mut |a| {
            if let Some(w) = all.next() {
                self.learn(&w, a);
            }
        });
    }

    /// Ce que le modèle avait écrit ; `None` : appel inconnu.
    fn written(&self, args: &Value) -> Option<Value> {
        match self.0.get(&call_key(args))? {
            None => Some(args.clone()),
            Some(w) if args.is_string() && !w.is_string() => Some(w.to_string().into()),
            Some(w) => Some(w.clone()),
        }
    }
}

/// Parties d'une requête mises de côté pour n'être ni analysées ni anonymisées : consignes de
/// l'outil (celles jointes aux messages aussi), définitions d'outils, appels écrits par le modèle. Restent les messages, le texte
/// des réponses et les résultats d'outils. Un appel inconnu (Caviar relancé depuis) reste aussi :
/// il contient peut-être des valeurs restaurées.
pub struct Held {
    fields: Vec<(&'static str, Value)>,
    /// Contenu des messages « system » et « developer », dans l'ordre.
    system: Vec<Value>,
    /// Textes de l'utilisateur ; `None` : pas une consigne, laissé en place.
    reminders: Vec<Option<Value>>,
    calls: Vec<Option<Value>>,
}

const LISTS: [&str; 2] = ["messages", "input"];

fn each_system(body: &mut Value, f: &mut dyn FnMut(&mut Value)) {
    for list in LISTS {
        for m in body.get_mut(list).and_then(Value::as_array_mut).into_iter().flatten() {
            if matches!(m["role"].as_str(), Some("system" | "developer")) {
                if let Some(c) = m.get_mut("content") {
                    f(c);
                }
            }
        }
    }
}

fn each_past_call(body: &mut Value, f: &mut dyn FnMut(&mut Value)) {
    for list in LISTS {
        if let Some(l) = body.get_mut(list) {
            each_call(l, f);
        }
    }
}

/// Débuts des consignes que Claude Code joint aux messages (CLAUDE.md, mémoire, règles git).
const INSTRUCTIONS: &[&str] = &[
    "Codebase and user instructions are shown below",
    "As you answer the user's questions, you can use the following context",
    "Auto-memory is shown below",
    "Attribution for git commits and pull requests",
];

/// Un bloc de consignes et rien d'autre. La même balise porte aussi le contenu des fichiers
/// mentionnés (« Result of calling the Read tool ») : tout autre début reste anonymisé.
fn is_instructions(text: &str) -> bool {
    let inner = text.trim().strip_prefix("<system-reminder>").and_then(|t| t.strip_suffix("</system-reminder>"));
    inner.is_some_and(|t| !t.contains("</system-reminder>") && INSTRUCTIONS.iter().any(|i| t.trim_start().starts_with(i)))
}

/// Visite les textes des messages de l'utilisateur, résultats d'outils exclus.
fn each_user_text(body: &mut Value, f: &mut dyn FnMut(&mut Value)) {
    for list in LISTS {
        for m in body.get_mut(list).and_then(Value::as_array_mut).into_iter().flatten() {
            if m["role"] != "user" {
                continue;
            }
            match m.get_mut("content") {
                Some(Value::Array(blocks)) => {
                    let texts = blocks.iter_mut().filter(|b| matches!(b["type"].as_str(), Some("text" | "input_text")));
                    texts.filter_map(|b| b.get_mut("text")).for_each(&mut *f);
                }
                Some(c) => f(c),
                None => {}
            }
        }
    }
}

impl Held {
    pub fn take(body: &mut Value, known: &Calls) -> Self {
        let mut held = Self { fields: vec![], system: vec![], reminders: vec![], calls: vec![] };
        for k in ["system", "instructions", "tools"] {
            if let Some(v) = body.get_mut(k) {
                held.fields.push((k, v.take()));
            }
        }
        each_system(body, &mut |c| held.system.push(c.take()));
        each_user_text(body, &mut |t| {
            let ours = t.as_str().is_some_and(is_instructions);
            held.reminders.push(ours.then(|| t.take()));
        });
        each_past_call(body, &mut |a| {
            let written = known.written(a);
            if written.is_some() {
                *a = Value::Null;
            }
            held.calls.push(written);
        });
        held
    }

    pub fn put_back(self, body: &mut Value) {
        // Les appels d'abord : la visite doit retrouver le corps tel que `take` l'a laissé.
        let mut calls = self.calls.into_iter();
        each_past_call(body, &mut |a| {
            if let Some(Some(w)) = calls.next() {
                *a = w;
            }
        });
        let mut reminders = self.reminders.into_iter();
        each_user_text(body, &mut |t| {
            if let Some(Some(r)) = reminders.next() {
                *t = r;
            }
        });
        let mut system = self.system.into_iter();
        each_system(body, &mut |c| *c = system.next().unwrap_or_default());
        for (k, v) in self.fields {
            body[k] = v;
        }
    }
}

/// Contenu que le moteur ne sait pas lire.
fn is_binary(o: &serde_json::Map<String, Value>) -> bool {
    match o.get("type").and_then(Value::as_str) {
        Some("image_url" | "input_audio" | "input_image" | "input_file" | "file") => true,
        Some("image" | "document") => {
            let source = o.get("source").and_then(|s| s.get("type")).and_then(Value::as_str);
            !matches!(source, Some("text" | "content"))
        }
        _ => false,
    }
}

/// `data` : à l'intérieur des arguments d'un outil, où aucun champ n'est structurel.
fn walk(v: &mut Value, data: bool, allow_binary: bool, f: &mut dyn FnMut(&mut String)) -> Result<(), String> {
    match v {
        Value::String(s) => f(s),
        Value::Array(a) => {
            for x in a {
                walk(x, data, allow_binary, f)?;
            }
        }
        Value::Object(o) => {
            if !data {
                // La réflexion du modèle est signée : la modifier la ferait refuser au tour
                // suivant. Elle ne contient que les valeurs de remplacement.
                if matches!(o.get("type").and_then(Value::as_str), Some("thinking" | "redacted_thinking" | "reasoning")) {
                    return Ok(());
                }
                if is_binary(o) {
                    return match allow_binary {
                        true => Ok(()),
                        false => Err(tr("la requête contient une image ou un fichier, impossible à anonymiser").into()),
                    };
                }
            }
            for (k, x) in o.iter_mut() {
                if !data && KEPT.contains(&k.as_str()) {
                    continue;
                }
                match x {
                    Value::String(s) if k == "arguments" => match serde_json::from_str::<Value>(s) {
                        Ok(mut args) => {
                            walk(&mut args, true, allow_binary, f)?;
                            *s = args.to_string();
                        }
                        Err(_) => f(s),
                    },
                    Value::Object(_) if k == "input" => walk(x, true, allow_binary, f)?,
                    _ => walk(x, data, allow_binary, f)?,
                }
            }
        }
        _ => {}
    }
    Ok(())
}
