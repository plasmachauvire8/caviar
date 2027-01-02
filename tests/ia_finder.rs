//! Échanges avec un faux Ollama : aucun modèle n'est nécessaire.
use caviar::engine::{self, Keyword, Mapping, Options, Request};
use caviar::ia::{add_keywords, Api, Finder};
use serde_json::{json, Value};
use std::collections::HashSet;

/// Répond à `/api/show` par `show`, et à `/api/chat` selon le texte reçu.
fn ollama(show: Value, chat: fn(&str) -> Value) -> String {
    let server = tiny_http::Server::http("127.0.0.1:0").unwrap();
    let url = format!("http://{}", server.server_addr().to_ip().unwrap());
    std::thread::spawn(move || {
        for mut r in server.incoming_requests() {
            let body: Value = serde_json::from_reader(r.as_reader()).unwrap();
            let answer = match r.url() {
                "/api/show" => show.clone(),
                _ => chat(body["messages"][1]["content"].as_str().unwrap()),
            };
            let _ = r.respond(tiny_http::Response::from_string(answer.to_string()));
        }
    });
    url
}

fn stop(lists: Value) -> Value {
    json!({ "done_reason": "stop", "message": { "content": lists.to_string() } })
}

#[test]
fn found_names_are_replaced_and_restored() {
    let url = ollama(json!({}), |_| {
        stop(json!({ "personnes": ["Sophie", "Sophie Lambert", "Inventé Durand", "de"], "projets": ["Tournesol"] }))
    });
    let text = "Sophie Lambert suit Tournesol. Sophie remplace PERSONNE_01, chef de quai.";
    let found = Finder::new(&url, "m", Api::Ollama, false).unwrap().find(text).unwrap();
    let mut keywords = vec![Keyword { find: "tournesol".into(), replace: "P1".into(), on: true }];
    assert_eq!(add_keywords(&found, text, &mut keywords, |_| false), 2);
    let options = Options { note: false, ..Default::default() };
    let req = Request { keywords: &keywords, detectors: &[], exclusions: &HashSet::new(), options: &options };
    let out = engine::anonymize(text, &req, &mut Mapping::default());
    assert_eq!(out.text, "PERSONNE_02 suit P1. PERSONNE_03 remplace PERSONNE_01, chef de quai.");
    assert_eq!(engine::restore(&out.text, &req, &Mapping::default()).text, text.replace("Tournesol", "tournesol"));
}

#[test]
fn a_cut_answer_is_retried_in_halves() {
    let url = ollama(json!({}), |t| match t.len() {
        0..=600 => stop(json!({ "machines": ["zeus"] })),
        _ => json!({ "done_reason": "length", "message": { "content": "{\"personnes\": [" } }),
    });
    let text = "ligne sans nom\n".repeat(80) + "zeus est arrêté\n";
    assert_eq!(Finder::new(&url, "m", Api::Ollama, false).unwrap().find(&text).unwrap().len(), 1);
}

#[test]
fn an_unusable_answer_is_an_error() {
    let url = ollama(json!({}), |_| json!({ "done_reason": "length", "message": { "content": "" } }));
    assert!(Finder::new(&url, "m", Api::Ollama, false).unwrap().find("zeus est arrêté").is_err());
}

#[test]
fn a_remote_model_is_refused() {
    let url = ollama(json!({ "remote_host": "https://ollama.com:443" }), |_| panic!("texte envoyé"));
    assert!(Finder::new(&url, "m", Api::Ollama, false).is_err());
    let url = ollama(json!({}), |_| panic!("texte envoyé"));
    assert!(Finder::new(&url, "gros:120b-cloud", Api::Ollama, false).is_err());
}

#[test]
fn an_openai_style_server_is_understood() {
    let url = ollama(json!({}), |_| {
        let lists = json!({ "personnes": ["Sophie Lambert"], "machines": ["zeus"] });
        json!({ "choices": [{ "finish_reason": "stop", "message": { "content": lists.to_string() } }] })
    });
    let finder = Finder::new(&format!("{url}/v1"), "m", Api::OpenAi, false).unwrap();
    assert_eq!(finder.find("Sophie Lambert redémarre zeus").unwrap().len(), 2);
}
