//! Restauration d'une réponse en flux (évènements SSE). Une valeur de remplacement peut
//! être coupée entre deux morceaux : le texte n'est rendu que jusqu'au dernier espace,
//! et les arguments d'outil seulement quand ils sont complets.
use crate::proxy::body::{Calls, Rules};
use crate::engine::Mapping;
use crate::proxy::journal::Part;
use serde_json::{json, Value};
use std::collections::BTreeMap;
use std::sync::{Mutex, PoisonError};

/// (choix ou bloc, rang de l'appel d'outil)
type Slot = (u64, u64);

pub struct Restorer<'a> {
    rules: &'a Rules,
    map: &'a Mapping,
    /// Retenus avant l'envoi : l'outil peut répondre aussitôt.
    known: &'a Mutex<Calls>,
    /// Valeurs de remplacement contenant un espace, à ne pas couper.
    spaced: Vec<String>,
    text: BTreeMap<u64, String>,
    arguments: BTreeMap<Slot, String>,
    /// Pour l'historique : textes entiers par bloc, puis arguments d'outils.
    texts: BTreeMap<u64, Part>,
    calls: Vec<Part>,
}

/// Jusqu'où le texte reçu peut être restauré sans couper une valeur de remplacement.
fn safe_cut(buf: &str, spaced: &[String]) -> usize {
    let mut cut = buf.char_indices().rfind(|(_, c)| c.is_whitespace()).map_or(0, |(i, c)| i + c.len_utf8());
    loop {
        let before = cut;
        for r in spaced {
            let split = |s: usize| {
                let tail = &buf[s..];
                (tail.starts_with(r.as_str()) && s + r.len() > cut) || (tail.len() < r.len() && r.starts_with(tail))
            };
            let found = buf[..cut].char_indices().rev().map(|(s, _)| s).take_while(|s| cut - s < r.len()).find(|s| split(*s));
            if let Some(s) = found {
                cut = s;
            }
        }
        if cut == before {
            return cut;
        }
    }
}

/// Un évènement SSE : sa ligne `event:` éventuelle et ses données.
fn event(name: Option<&str>, data: &str) -> String {
    let head = name.map(|n| format!("event: {n}\n")).unwrap_or_default();
    format!("{head}data: {data}\n\n")
}

fn anthropic_delta(index: u64, delta: Value) -> String {
    let data = json!({ "type": "content_block_delta", "index": index, "delta": delta });
    event(Some("content_block_delta"), &data.to_string())
}

impl<'a> Restorer<'a> {
    pub fn new(rules: &'a Rules, map: &'a Mapping, known: &'a Mutex<Calls>) -> Self {
        let words = rules.keywords.iter().map(|k| &k.replace).chain(map.tokens.entries().map(|(_, t)| t));
        let spaced = words.filter(|w| w.contains(char::is_whitespace)).cloned().collect();
        Self { rules, map, known, spaced, text: BTreeMap::new(), arguments: BTreeMap::new(), texts: BTreeMap::new(), calls: vec![] }
    }

    /// Ajoute un morceau et rend ce qui est prêt, restauré.
    fn push(&mut self, index: u64, piece: &str) -> String {
        let buf = self.text.entry(index).or_default();
        buf.push_str(piece);
        let cut = safe_cut(buf, &self.spaced);
        let ready: String = buf.drain(..cut).collect();
        self.restored(index, &ready)
    }

    /// Restaure un morceau et l'ajoute au texte noté pour ce bloc.
    fn restored(&mut self, index: u64, piece: &str) -> String {
        let (text, rows) = self.rules.restore_text(piece, self.map);
        let part = self.texts.entry(index).or_default();
        part.before.push_str(piece);
        part.after.push_str(&text);
        part.count += rows.iter().map(|r| r.count).sum::<usize>();
        part.rows.extend(rows);
        text
    }

    /// Restaure les arguments complets d'un appel d'outil et les retient.
    fn call(&mut self, args: &str) -> String {
        let out = self.rules.restore_arguments(args, self.map, &mut self.calls);
        self.known.lock().unwrap_or_else(PoisonError::into_inner).learn(&args.into(), &out.as_str().into());
        out
    }

    /// Restaure un évènement entier, appels d'outils compris.
    fn whole(&mut self, v: &mut Value) {
        let mut written = v.clone();
        self.rules.restore(v, self.map);
        self.known.lock().unwrap_or_else(PoisonError::into_inner).learn_all(&mut written, v);
    }

    /// Ce que le flux a apporté jusqu'ici, avant et après restauration.
    pub fn into_parts(self) -> Vec<Part> {
        self.texts.into_values().chain(self.calls).collect()
    }

    fn rest(&mut self, index: u64) -> Option<String> {
        let buf = self.text.remove(&index).filter(|b| !b.is_empty())?;
        Some(self.restored(index, &buf))
    }

    /// Transforme un évènement ; rend ce qu'il faut envoyer au client, peut-être rien.
    pub fn event(&mut self, name: Option<&str>, data: &str) -> String {
        if data == "[DONE]" {
            return self.finish() + &event(name, data);
        }
        let Ok(mut v) = serde_json::from_str::<Value>(data) else { return event(name, data) };
        if v.get("choices").is_some() {
            self.openai(&mut v);
            return event(name, &v.to_string());
        }
        if v["type"].as_str().is_some_and(|t| t.starts_with("response.")) {
            return self.responses(name, v);
        }
        let index = v["index"].as_u64().unwrap_or(0);
        match v["type"].as_str() {
            Some("content_block_delta") => match v["delta"]["type"].as_str() {
                Some("text_delta") => {
                    let ready = self.push(index, v["delta"]["text"].as_str().unwrap_or(""));
                    if ready.is_empty() {
                        return String::new();
                    }
                    v["delta"]["text"] = ready.into();
                }
                Some("input_json_delta") => {
                    let piece = v["delta"]["partial_json"].as_str().unwrap_or("");
                    self.arguments.entry((index, 0)).or_default().push_str(piece);
                    return String::new();
                }
                // Réflexion et signature : transmises telles quelles.
                _ => return event(name, data),
            },
            Some("content_block_stop") => {
                let mut out = String::new();
                if let Some(text) = self.rest(index) {
                    out += &anthropic_delta(index, json!({ "type": "text_delta", "text": text }));
                }
                if let Some(a) = self.arguments.remove(&(index, 0)) {
                    let a = self.call(&a);
                    out += &anthropic_delta(index, json!({ "type": "input_json_delta", "partial_json": a }));
                }
                return out + &event(name, data);
            }
            _ => self.whole(&mut v),
        }
        event(name, &v.to_string())
    }

    fn openai(&mut self, v: &mut Value) {
        let Some(choices) = v["choices"].as_array_mut() else { return };
        for c in choices {
            let index = c["index"].as_u64().unwrap_or(0);
            let done = !c["finish_reason"].is_null();
            if let Some(piece) = c["delta"]["content"].as_str().map(str::to_owned) {
                c["delta"]["content"] = self.push(index, &piece).into();
            }
            if let Some(calls) = c["delta"]["tool_calls"].as_array_mut() {
                for call in calls {
                    let slot = (index, call["index"].as_u64().unwrap_or(0));
                    if let Some(piece) = call["function"]["arguments"].as_str().map(str::to_owned) {
                        self.arguments.entry(slot).or_default().push_str(&piece);
                        call["function"]["arguments"] = "".into();
                    }
                }
            }
            if !done {
                continue;
            }
            if let Some(rest) = self.rest(index) {
                let shown = c["delta"]["content"].as_str().unwrap_or("").to_owned();
                c["delta"]["content"] = (shown + &rest).into();
            }
            let slots: Vec<Slot> = self.arguments.keys().filter(|s| s.0 == index).copied().collect();
            let whole: Vec<(u64, String)> = slots.iter().filter_map(|s| Some((s.1, self.arguments.remove(s)?))).collect();
            let calls: Vec<Value> = whole
                .into_iter()
                .map(|(i, a)| json!({ "index": i, "function": { "arguments": self.call(&a) } }))
                .collect();
            if !calls.is_empty() {
                c["delta"]["tool_calls"] = calls.into();
            }
        }
    }

    /// API Responses (Codex) : textes et arguments par élément de la sortie.
    fn responses(&mut self, name: Option<&str>, mut v: Value) -> String {
        let output = v["output_index"].as_u64().unwrap_or(0);
        let slot = output * 1000 + v["content_index"].as_u64().unwrap_or(0);
        let mut out = String::new();
        match v["type"].as_str().unwrap_or("") {
            "response.output_text.delta" => {
                let ready = self.push(slot, v["delta"].as_str().unwrap_or(""));
                if ready.is_empty() {
                    return out;
                }
                v["delta"] = ready.into();
                return event(name, &v.to_string());
            }
            "response.output_text.done" => {
                if let Some(rest) = self.rest(slot) {
                    let mut d = v.clone();
                    d["type"] = "response.output_text.delta".into();
                    d["delta"] = rest.into();
                    if let Some(o) = d.as_object_mut() {
                        o.remove("text");
                    }
                    out += &event(Some("response.output_text.delta"), &d.to_string());
                }
            }
            "response.function_call_arguments.delta" => {
                let piece = v["delta"].as_str().unwrap_or("");
                self.arguments.entry((output, 0)).or_default().push_str(piece);
                return out;
            }
            "response.function_call_arguments.done" => {
                let all = self.arguments.remove(&(output, 0)).unwrap_or_default();
                let mut d = v.clone();
                d["type"] = "response.function_call_arguments.delta".into();
                d["delta"] = self.call(&all).into();
                if let Some(o) = d.as_object_mut() {
                    o.remove("arguments");
                }
                out += &event(Some("response.function_call_arguments.delta"), &d.to_string());
                if let Some(a) = v["arguments"].as_str().map(str::to_owned) {
                    v["arguments"] = self.rules.restore_arguments(&a, self.map, &mut vec![]).into();
                }
                return out + &event(name, &v.to_string());
            }
            _ => {}
        }
        self.whole(&mut v);
        out + &event(name, &v.to_string())
    }

    /// Texte encore en attente quand le flux s'arrête sans clore ses blocs.
    pub fn finish(&mut self) -> String {
        let mut out = String::new();
        for index in self.text.keys().copied().collect::<Vec<_>>() {
            if let Some(text) = self.rest(index) {
                let data = json!({ "choices": [{ "index": index, "delta": { "content": text } }] });
                out += &event(None, &data.to_string());
            }
        }
        out
    }
}

#[cfg(test)]
mod tests {
    use super::safe_cut;

    #[test]
    fn cuts_after_a_space_without_splitting_a_replacement() {
        let none: [String; 0] = [];
        assert_eq!(safe_cut("bonjour SRV_0", &none), 8);
        assert_eq!(safe_cut("SRV_01", &none), 0);
        assert_eq!(safe_cut("é\nx", &none), 3);
        let spaced = ["Client Un".to_owned()];
        assert_eq!(safe_cut("chez Client ", &spaced), 5);
        assert_eq!(safe_cut("chez Client Un", &spaced), 5);
        assert_eq!(safe_cut("chez Client Un ok ", &spaced), 18);
    }
}
