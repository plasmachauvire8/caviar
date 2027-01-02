//! De bout en bout, avec un faux fournisseur sur cette machine.
use caviar::engine::{detectors, Keyword, Options};
use caviar::proxy::{body::Rules, check_upstream, journal::Journal, serve, Config, Proxy};
use serde_json::{json, Value};
use std::sync::mpsc::{channel, Receiver};
use std::sync::Arc;

/// Ce que le fournisseur a reçu.
struct Seen {
    url: String,
    body: String,
    key: String,
}

fn server() -> (tiny_http::Server, u16) {
    let s = tiny_http::Server::http("127.0.0.1:0").unwrap();
    let port = s.server_addr().to_ip().unwrap().port();
    (s, port)
}

/// Un proxy devant un fournisseur qui répond ce que `reply` tire de la requête reçue.
fn setup(kind: &'static str, reply: fn(&str) -> String) -> (String, Receiver<Seen>, Arc<Proxy>) {
    let (up, up_port) = server();
    let (tx, rx) = channel();
    std::thread::spawn(move || {
        for mut r in up.incoming_requests() {
            let mut body = String::new();
            r.as_reader().read_to_string(&mut body).unwrap();
            let key = r.headers().iter().find(|h| h.field.equiv("x-api-key")).map(|h| h.value.to_string()).unwrap_or_default();
            let answer = reply(&body);
            tx.send(Seen { url: r.url().to_owned(), body, key }).unwrap();
            let h = tiny_http::Header::from_bytes("Content-Type", kind).unwrap();
            r.respond(tiny_http::Response::from_string(answer).with_header(h)).unwrap();
        }
    });
    let rules = Rules {
        keywords: vec![Keyword { find: "acme".into(), replace: "Client Un".into(), on: true }],
        detectors: detectors::builtin(),
        exclusions: Default::default(),
        options: Options { note: false, ..Default::default() },
    };
    let mut proxy = Proxy::new(Config::new(rules, false), Some(format!("http://127.0.0.1:{up_port}")));
    proxy.journal = Some(Arc::new(Journal::new(|| {})));
    let proxy = Arc::new(proxy);
    let (s, port) = server();
    let p = proxy.clone();
    std::thread::spawn(move || serve(Arc::new(s), p));
    (format!("http://127.0.0.1:{port}"), rx, proxy)
}

fn agent() -> ureq::Agent {
    ureq::Agent::config_builder().http_status_as_error(false).build().into()
}

fn post(url: &str, body: &Value) -> (u16, String) {
    let mut r = agent().post(url).header("x-api-key", "cle-test").send(body.to_string()).unwrap();
    (r.status().as_u16(), r.body_mut().read_to_string().unwrap())
}

const SECRETS: [&str; 4] = ["jean@acme.fr", "acme", "marie", "srv-db01"];

fn conversation() -> Value {
    json!({
        "model": "claude-x", "max_tokens": 10, "stream": false,
        "system": "Serveur srv-db01",
        "messages": [
            { "role": "user", "content": "Écris à jean@acme.fr" },
            { "role": "assistant", "content": [{ "type": "tool_use", "id": "t1", "name": "run",
                "input": { "name": "user=marie", "path": "C:\\Users\\marie\\x" } }] },
            { "role": "user", "content": [{ "type": "tool_result", "tool_use_id": "t1", "content": "ok user=marie acme" }] }
        ]
    })
}

/// Répond avec les textes reçus, donc anonymisés, comme le ferait un modèle qui les cite.
fn echo(body: &str) -> String {
    let v: Value = serde_json::from_str(body).unwrap();
    json!({ "content": [{ "type": "text", "text": v["messages"][0]["content"] }, v["messages"][1]["content"][0]] }).to_string()
}

#[test]
fn nothing_leaves_in_clear_and_the_answer_is_restored() {
    let (url, seen, _) = setup("application/json", echo);
    let (status, answer) = post(&format!("{url}/v1/messages?beta=true"), &conversation());
    assert_eq!(status, 200, "{answer}");
    let got = seen.recv().unwrap();
    for secret in SECRETS {
        assert!(!got.body.contains(secret), "{secret} : {}", got.body);
    }
    assert_eq!((got.url.as_str(), got.key.as_str()), ("/v1/messages?beta=true", "cle-test"));
    let sent: Value = serde_json::from_str(&got.body).unwrap();
    assert_eq!((&sent["model"], &sent["messages"][1]["content"][0]["name"]), (&json!("claude-x"), &json!("run")));
    let v: Value = serde_json::from_str(&answer).unwrap();
    assert_eq!(v["content"][0]["text"], "Écris à jean@acme.fr");
    assert_eq!(v["content"][1]["input"], conversation()["messages"][1]["content"][0]["input"]);
}

#[test]
fn what_cannot_be_anonymized_is_not_sent() {
    let (url, seen, _) = setup("application/json", echo);
    let image = json!({ "messages": [{ "role": "user", "content": [{ "type": "image", "source": { "type": "base64", "data": "AAAA" } }] }] });
    assert_eq!(post(&format!("{url}/v1/messages"), &image).0, 400);
    assert_eq!(post(&format!("{url}/v1/embeddings"), &conversation()).0, 404);
    let r = agent().post(format!("{url}/v1/messages")).header("Origin", "https://exemple.fr").send("{}").unwrap();
    assert_eq!(r.status().as_u16(), 403);
    let r = agent().post(format!("{url}/v1/messages")).send("pas du json").unwrap();
    assert_eq!(r.status().as_u16(), 400);
    assert!(seen.try_recv().is_err());
}

fn sse(events: &[Value]) -> String {
    events.iter().map(|e| format!("event: {}\ndata: {e}\n\n", e["type"].as_str().unwrap_or("x"))).collect()
}

/// Le texte reçu, découpé au plus mal : en plein milieu des valeurs de remplacement.
fn anthropic_stream(body: &str) -> String {
    let v: Value = serde_json::from_str(body).unwrap();
    let text = v["messages"][0]["content"].as_str().unwrap().to_owned();
    let chars: Vec<char> = text.chars().collect();
    let mut events = vec![json!({ "type": "content_block_start", "index": 0, "content_block": { "type": "text", "text": "" } })];
    for c in chars.chunks(3) {
        let piece: String = c.iter().collect();
        events.push(json!({ "type": "content_block_delta", "index": 0, "delta": { "type": "text_delta", "text": piece } }));
    }
    events.push(json!({ "type": "content_block_stop", "index": 0 }));
    let args = json!({ "to": text }).to_string();
    let (a, b) = args.split_at(args.len() / 2 - 1);
    for piece in [a, b] {
        events.push(json!({ "type": "content_block_delta", "index": 1, "delta": { "type": "input_json_delta", "partial_json": piece } }));
    }
    events.push(json!({ "type": "content_block_stop", "index": 1 }));
    sse(&events)
}

fn deltas(answer: &str, field: &str) -> String {
    let data = answer.lines().filter_map(|l| l.strip_prefix("data: ")).filter_map(|d| serde_json::from_str::<Value>(d).ok());
    data.filter_map(|v| v["delta"][field].as_str().map(str::to_owned)).collect()
}

#[test]
fn split_values_are_restored_in_a_stream() {
    const TEXT: &str = "Contacter jean@acme.fr puis le dossier chez acme, vite";
    let (url, seen, _) = setup("text/event-stream", anthropic_stream);
    let (status, answer) = post(&format!("{url}/v1/messages"), &json!({ "messages": [{ "role": "user", "content": TEXT }] }));
    assert_eq!(status, 200);
    assert!(!seen.recv().unwrap().body.contains("acme"));
    assert_eq!(deltas(&answer, "text"), TEXT, "{answer}");
    let args: Value = serde_json::from_str(&deltas(&answer, "partial_json")).unwrap();
    assert_eq!(args["to"], TEXT);
}

fn openai_stream(body: &str) -> String {
    let v: Value = serde_json::from_str(body).unwrap();
    let text = v["messages"][0]["content"].as_str().unwrap().to_owned();
    let (a, b) = text.split_at(text.len() - 3);
    let chunk = |delta: Value, end: Value| format!("data: {}\n\n", json!({ "choices": [{ "index": 0, "delta": delta, "finish_reason": end }] }));
    let call = |a: &str| json!({ "tool_calls": [{ "index": 0, "function": { "arguments": a } }] });
    let args = json!({ "to": text }).to_string();
    let (x, y) = args.split_at(10);
    [
        chunk(json!({ "content": a }), Value::Null),
        chunk(json!({ "content": b }), Value::Null),
        chunk(call(x), Value::Null),
        chunk(call(y), Value::Null),
        chunk(json!({}), json!("stop")),
        "data: [DONE]\n\n".into(),
    ]
    .concat()
}

#[test]
fn openai_stream_is_restored() {
    const TEXT: &str = "mail à jean@acme.fr";
    let (url, _seen, _) = setup("text/event-stream", openai_stream);
    let (_, answer) = post(&format!("{url}/v1/chat/completions"), &json!({ "messages": [{ "role": "user", "content": TEXT }] }));
    assert!(answer.ends_with("data: [DONE]\n\n"), "{answer}");
    let data: Vec<Value> = answer.lines().filter_map(|l| l.strip_prefix("data: ")).filter_map(|d| serde_json::from_str(d).ok()).collect();
    let text: String = data.iter().filter_map(|v| v["choices"][0]["delta"]["content"].as_str()).collect();
    let args: String = data.iter().filter_map(|v| v["choices"][0]["delta"]["tool_calls"][0]["function"]["arguments"].as_str()).collect();
    assert_eq!((text.as_str(), args), (TEXT, json!({ "to": TEXT }).to_string()));
}

#[test]
fn clear_http_only_to_this_machine() {
    for ok in ["https://api.example", "http://127.0.0.1:11434", "http://localhost/v1/"] {
        assert!(check_upstream(ok).is_ok(), "{ok}");
    }
    for bad in ["http://api.example", "http://localhost.evil.example", "http://127.0.0.1@evil.example", "ftp://x"] {
        assert!(check_upstream(bad).is_err(), "{bad}");
    }
}

/// Passerelle coupée : la requête part telle quelle et la réponse revient telle quelle.
#[test]
fn a_disabled_gateway_lets_everything_through() {
    let (url, seen, proxy) = setup("application/json", |b| b.to_owned());
    let mut config = Config::new(proxy.config().rules.clone(), false);
    config.anonymize = false;
    proxy.set_config(config);
    let (status, answer) = post(&format!("{url}/v1/messages"), &conversation());
    assert_eq!(status, 200);
    let got = seen.recv().unwrap();
    assert!(got.body.contains("jean@acme.fr") && got.body.contains("srv-db01"), "{}", got.body);
    assert_eq!(serde_json::from_str::<Value>(&answer).unwrap(), conversation());
}

#[test]
fn nothing_passes_before_caviar_is_ready() {
    let (url, seen, proxy) = setup("application/json", echo);
    let mut config = Config::new(proxy.config().rules.clone(), false);
    config.ready = false;
    proxy.set_config(config);
    assert_eq!(post(&format!("{url}/v1/messages"), &conversation()).0, 503);
    assert!(seen.try_recv().is_err());
}

/// API Responses (Codex) : texte et arguments découpés au milieu des remplaçants.
fn responses_stream(body: &str) -> String {
    let v: Value = serde_json::from_str(body).unwrap();
    let text = v["input"][0]["content"][0]["text"].as_str().unwrap().to_owned();
    let chars: Vec<char> = text.chars().collect();
    let mut events = vec![];
    for c in chars.chunks(4) {
        let piece: String = c.iter().collect();
        events.push(json!({ "type": "response.output_text.delta", "output_index": 0, "content_index": 0, "delta": piece }));
    }
    events.push(json!({ "type": "response.output_text.done", "output_index": 0, "content_index": 0, "text": text }));
    let args = json!({ "cmd": text }).to_string();
    let (a, b) = args.split_at(9);
    for piece in [a, b] {
        events.push(json!({ "type": "response.function_call_arguments.delta", "output_index": 1, "delta": piece }));
    }
    events.push(json!({ "type": "response.function_call_arguments.done", "output_index": 1, "arguments": args }));
    events.push(json!({ "type": "response.completed", "response": { "output": [{ "type": "message", "content": [{ "type": "output_text", "text": text }] }] } }));
    sse(&events)
}

#[test]
fn responses_stream_is_restored() {
    const TEXT: &str = "ssh marie@srv-db01 pour acme";
    let (url, seen, _) = setup("text/event-stream", responses_stream);
    let body = json!({ "model": "gpt-x", "reasoning": { "effort": "medium" }, "include": ["reasoning.encrypted_content"],
        "input": [{ "type": "message", "role": "user", "content": [{ "type": "input_text", "text": TEXT }] }] });
    let (status, answer) = post(&format!("{url}/v1/responses"), &body);
    assert_eq!(status, 200, "{answer}");
    let sent: Value = serde_json::from_str(&seen.recv().unwrap().body).unwrap();
    assert!(!sent.to_string().contains("acme"), "{sent}");
    assert_eq!((&sent["reasoning"], &sent["include"]), (&body["reasoning"], &body["include"]));
    let data: Vec<Value> = answer.lines().filter_map(|l| l.strip_prefix("data: ")).filter_map(|d| serde_json::from_str(d).ok()).collect();
    let of = |t: &str| data.iter().filter(|v| v["type"] == t).filter_map(|v| v["delta"].as_str()).collect::<String>();
    assert_eq!(of("response.output_text.delta"), TEXT, "{answer}");
    assert_eq!(serde_json::from_str::<Value>(&of("response.function_call_arguments.delta")).unwrap()["cmd"], TEXT);
    let done = data.iter().find(|v| v["type"] == "response.completed").unwrap();
    assert_eq!(done["response"]["output"][0]["content"][0]["text"], TEXT);
}

/// Analyse par IA : un faux Ollama trouve « Sophie Lambert » ; un texte déjà vu n'est pas
/// renvoyé au modèle.
#[test]
fn names_found_by_the_ai_are_replaced_and_restored() {
    use std::sync::atomic::{AtomicUsize, Ordering};
    static CALLS: AtomicUsize = AtomicUsize::new(0);
    let (ollama, ollama_port) = server();
    std::thread::spawn(move || {
        for mut r in ollama.incoming_requests() {
            let body: Value = serde_json::from_reader(r.as_reader()).unwrap();
            let answer = match r.url() {
                "/api/show" => json!({}),
                _ => {
                    CALLS.fetch_add(1, Ordering::SeqCst);
                    let text = body["messages"][1]["content"].as_str().unwrap_or("");
                    let names = if text.contains("Sophie Lambert") { json!(["Sophie Lambert", "Claude"]) } else { json!([]) };
                    json!({ "done_reason": "stop", "message": { "content": json!({ "personnes": names }).to_string() } })
                }
            };
            r.respond(tiny_http::Response::from_string(answer.to_string())).unwrap();
        }
    });
    let (url, seen, proxy) = setup("application/json", echo);
    let mut config = Config::new(proxy.config().rules.clone(), false);
    config.ai = Some(caviar::model::AiSettings {
        analysis: true,
        engine: caviar::model::AiEngine::Ollama,
        url: format!("http://127.0.0.1:{ollama_port}"),
        model: "m".into(),
        ..Default::default()
    });
    proxy.set_config(config);
    let body = json!({ "messages": [{ "role": "user", "content": "Claude, écris à Sophie Lambert" }, { "role": "user", "content": [] }] });
    for _ in 0..2 {
        let (status, answer) = post(&format!("{url}/v1/messages"), &body);
        assert_eq!(status, 200, "{answer}");
        let sent = seen.recv().unwrap().body;
        assert!(!sent.contains("Sophie") && sent.contains("Claude"), "{sent}");
        let v: Value = serde_json::from_str(&answer).unwrap();
        assert_eq!(v["content"][0]["text"], "Claude, écris à Sophie Lambert");
    }
    assert_eq!(CALLS.load(Ordering::SeqCst), 1);
}

/// Liste de projets : un autre dossier passe tel quel ; le projet listé, ses sous-dossiers
/// et les requêtes sans dossier annoncé sont anonymisés.
#[test]
fn only_listed_projects_are_anonymized() {
    use caviar::proxy::selected;
    let req = |system: &str| json!({ "system": system, "messages": [{ "role": "user", "content": "acme" }] }).to_string().into_bytes();
    let projects = ["C:\\Projets\\CaviarTEST".to_owned()];
    let env = |dir: &str| format!("# Environment\n - Primary working directory: {dir}\n - Platform: win32");
    assert!(selected(&req(&env("C:\\Projets\\CaviarTEST")), &projects, &[]));
    assert!(selected(&req(&env("c:/projets/caviartest/src")), &projects, &[]), "sous-dossier, autre écriture");
    assert!(!selected(&req(&env("C:\\Projets\\Autre")), &projects, &[]));
    assert!(!selected(&req(&env("C:\\Projets\\CaviarTEST2")), &projects, &[]), "préfixe de nom seulement");
    assert!(selected(&req("Génère un titre de session"), &projects, &[]), "aucun dossier annoncé : prudence");
    assert!(selected(&req("<environment_context><cwd>C:\\Projets\\CaviarTEST</cwd></environment_context>"), &projects, &[]), "Codex");
    assert!(selected(&req(&(env("C:\\Projets\\Autre") + "\nVoir C:\\Projets\\CaviarTEST\\notes.txt")), &projects, &[]), "projet cité");
    assert!(selected(&req(&env("C:\\Projets\\Autre")), &[], &[]), "liste vide : tout");

    let out = ["C:\\Projets\\Public\\".to_owned()];
    assert!(selected(&req(&env("C:\\Projets\\Autre")), &[], &out), "tout sauf les exclusions");
    assert!(!selected(&req(&env("c:/projets/public/src")), &[], &out), "exclu, sous-dossier");
    assert!(selected(&req(&env("C:\\Projets\\Public2")), &[], &out), "préfixe de nom seulement");
    assert!(selected(&req("Génère un titre de session"), &[], &out), "aucun dossier annoncé : prudence");
    let parent = ["C:\\Projets".to_owned()];
    assert!(!selected(&req(&env("C:\\Projets\\Public")), &parent, &out), "l'exclusion l'emporte");
    assert!(selected(&req(&env("C:\\Projets\\Autre")), &parent, &out));
    let both = env("C:\\Projets\\Public") + "\n" + &env("C:\\Projets\\Autre");
    assert!(selected(&req(&both), &[], &out), "un dossier non exclu suffit");

    let (url, seen, proxy) = setup("application/json", echo);
    let mut config = Config::new(proxy.config().rules.clone(), false);
    config.projects = projects.to_vec();
    proxy.set_config(config);
    let mut other = conversation();
    other["system"] = env("C:\\Projets\\Autre").into();
    assert_eq!(post(&format!("{url}/v1/messages"), &other).0, 200);
    assert!(seen.recv().unwrap().body.contains("jean@acme.fr"), "autre projet : tel quel");
    let mut ours = conversation();
    ours["system"] = env("C:\\Projets\\CaviarTEST").into();
    assert_eq!(post(&format!("{url}/v1/messages"), &ours).0, 200);
    assert!(!seen.recv().unwrap().body.contains("acme"), "projet listé : anonymisé");
}

/// Hooks de Claude Code : message non anonymisé bloqué (sa version anonymisée passe),
/// résultat d'outil anonymisé, entrée d'outil local restaurée, outil réseau laissé tel quel.
#[test]
fn hooks_protect_what_the_model_reads() {
    use caviar::proxy::hook;
    let (url, _seen, proxy) = setup("application/json", echo);
    proxy.clipboard.store(false, std::sync::atomic::Ordering::Relaxed);
    let cwd = "C:\\Projets\\CaviarTEST";
    let mut config = Config::new(proxy.config().rules.clone(), false);
    config.projects = vec![cwd.into()];
    proxy.set_config(config);

    let prompt = |p: &str| json!({ "hook_event_name": "UserPromptSubmit", "cwd": cwd, "prompt": p });
    let blocked = proxy.hook_answer(&prompt("Écris à jean@acme.fr"));
    assert_eq!(blocked["decision"], "block", "{blocked}");
    let clean = proxy.protect_text("Écris à jean@acme.fr", "test").unwrap();
    assert!(!clean.contains("acme"), "{clean}");
    assert_eq!(proxy.hook_answer(&prompt(&clean)), json!({}), "déjà anonymisé : accepté");
    assert_eq!(proxy.hook_answer(&prompt("Bonjour")), json!({}));

    let read = json!({ "hook_event_name": "PostToolUse", "cwd": cwd, "tool_name": "Read",
        "tool_input": { "file_path": "x" }, "tool_response": { "type": "text", "file": { "content": "user=marie sur srv-db01 pour acme" } } });
    let out = proxy.hook_answer(&read);
    let shown = &out["hookSpecificOutput"]["updatedToolOutput"];
    assert_eq!(shown["type"], "text", "même forme");
    let text = shown["file"]["content"].as_str().unwrap();
    assert!(!text.contains("acme") && !text.contains("srv-db01"), "{text}");

    let bash = json!({ "hook_event_name": "PreToolUse", "cwd": cwd, "tool_name": "Bash", "tool_input": { "command": format!("echo {text}") } });
    let restored = proxy.hook_answer(&bash);
    assert_eq!(restored["hookSpecificOutput"]["updatedInput"]["command"], "echo user=marie sur srv-db01 pour acme");
    let web = json!({ "hook_event_name": "PreToolUse", "cwd": cwd, "tool_name": "WebSearch", "tool_input": { "query": text } });
    assert_eq!(proxy.hook_answer(&web), json!({}), "rien de restauré vers le web");

    let other = json!({ "hook_event_name": "PostToolUse", "cwd": "C:\\Projets\\Autre", "tool_name": "Read", "tool_response": "acme" });
    assert_eq!(proxy.hook_answer(&other), json!({}), "autre projet");
    let set = |excluded: &str| {
        let mut config = Config::new(proxy.config().rules.clone(), false);
        config.excluded_projects = vec![excluded.into()];
        proxy.set_config(config);
    };
    set("C:\\Projets\\Autre");
    assert_eq!(proxy.hook_answer(&other), json!({}), "projet exclu");
    set("C:\\Projets\\Public");
    assert_ne!(proxy.hook_answer(&other), json!({}), "aucune liste, non exclu : anonymisé");

    // Par HTTP, comme caviar-cli hook ; et la réponse prudente quand Caviar manque.
    let mut r = agent().post(format!("{url}{}", hook::PATH)).send(read.to_string()).unwrap();
    let v: Value = serde_json::from_str(&r.body_mut().read_to_string().unwrap()).unwrap();
    assert!(!v.to_string().contains("acme"), "{v}");
    let closed = hook::closed(&read, "fermé");
    assert_eq!(closed["hookSpecificOutput"]["updatedToolOutput"]["file"]["content"], "[fermé]");
    assert_eq!(hook::closed(&bash, "fermé")["hookSpecificOutput"]["permissionDecision"], "deny");
}

/// L'application entoure un texte collé de balises à identifiant : la version anonymisée,
/// recollée, doit passer, même en mode strict où « e8d6 » a l'air d'un nom de machine.
#[test]
fn a_pasted_anonymized_message_is_accepted() {
    let (_url, _seen, proxy) = setup("application/json", echo);
    proxy.clipboard.store(false, std::sync::atomic::Ordering::Relaxed);
    let mut rules = proxy.config().rules.clone();
    rules.options.strict = true;
    proxy.set_config(Config::new(rules.clone(), false));
    let send = |p: &str| proxy.hook_answer(&json!({ "hook_event_name": "UserPromptSubmit", "prompt": p }));
    let pasted = |t: &str| format!("\n\n<pasted_content id=\"e8d6\">\n{t}\n</pasted_content id=\"e8d6\">\n");
    let after = || exchanges(&proxy).last().unwrap().2.clone();

    let secret = "De : jean@acme.fr\nserveur web-prod7 chez ACME";
    assert_eq!(send(&pasted(secret))["decision"], "block");
    let clean = after();
    assert!(!clean.contains("pasted_content") && !clean.to_lowercase().contains("acme") && !clean.contains("prod7"), "{clean}");
    assert_eq!(send(&pasted(&clean)), json!({}), "version anonymisée recollée");
    assert_eq!(send(&pasted(&clean.replace('\n', "\r\n"))), json!({}), "fins de ligne du presse-papiers");
    assert_eq!(send(&format!("Résume ceci{}", pasted(&clean))), json!({}), "avec un texte tapé");

    // Ce qui entoure un texte accepté reste contrôlé.
    assert_eq!(send(&format!("Écris à marie@acme.fr{}", pasted(&clean)))["decision"], "block");
    assert_eq!(send(&pasted(&format!("{clean}\nmarie@acme.fr")))["decision"], "block");
    // Une fausse balise ne cache rien.
    assert_eq!(send("<pasted_content id=\"jean@acme.fr\">")["decision"], "block");

    // Nouvelle règle : un texte déjà rendu est contrôlé de nouveau.
    rules.keywords.push(Keyword { find: "chez".into(), replace: "MOT_01".into(), on: true });
    proxy.set_config(Config::new(rules, false));
    assert_eq!(send(&pasted(&clean))["decision"], "block");
}

/// Texte anonymisé, modifié, puis collé : accepté si rien de réel n'est ajouté ; sinon, la
/// version rendue garde les jetons déjà là.
#[test]
fn an_edited_anonymized_message_is_accepted() {
    let (_url, _seen, proxy) = setup("application/json", echo);
    proxy.clipboard.store(false, std::sync::atomic::Ordering::Relaxed);
    let send = |p: &str| proxy.hook_answer(&json!({ "hook_event_name": "UserPromptSubmit", "prompt": p }));
    let clean = proxy.protect_text("user=marie sur srv-db01 depuis 192.168.1.10 vers 9.9.9.9", "test").unwrap();
    assert_eq!(clean, "user=USER_01 sur SRV_01 depuis ip_privee_subnet_1_10 vers ip_publique_1");
    // Hors de « user= », « marie » ne serait pas reconnue : ne jamais la restaurer ici.
    let edited = format!("Pourquoi USER_01 échoue vers ip_publique_1 ?\n{clean}");
    assert_eq!(send(&edited), json!({}));
    assert_eq!(send("user=USER_09 depuis ip_privee_subnet_7_3"), json!({}), "jetons d'une autre session");
    assert_eq!(send(&format!("{edited}\nuser=paul"))["decision"], "block");
    let after = exchanges(&proxy).last().unwrap().2.clone();
    assert_eq!(after, format!("{edited}\nuser=USER_02"));
    assert_eq!(send(&after), json!({}));
}

/// (vers le modèle, avant, après) de chaque échange noté.
fn exchanges(proxy: &Proxy) -> Vec<(bool, String, String)> {
    proxy.journal.as_ref().unwrap().list().iter().map(|e| (e.to_model, e.before.clone(), e.after.clone())).collect()
}

/// La réponse finit d'être notée juste après son envoi : attendre le nombre voulu.
fn wait_exchanges(proxy: &Proxy, n: usize) -> Vec<(bool, String, String)> {
    for _ in 0..200 {
        if exchanges(proxy).len() >= n {
            break;
        }
        std::thread::sleep(std::time::Duration::from_millis(10));
    }
    exchanges(proxy)
}

#[test]
fn the_journal_shows_both_directions_once() {
    const TEXT: &str = "Contacter jean@acme.fr puis acme, vite";
    let (url, seen, proxy) = setup("text/event-stream", anthropic_stream);
    let first = json!({ "role": "user", "content": TEXT });
    let tools = json!([{ "name": "run", "description": "outil acme" }]);
    post(&format!("{url}/v1/messages"), &json!({ "tools": tools, "messages": [first] }));
    let sent: Value = serde_json::from_str(&seen.recv().unwrap().body).unwrap();
    assert_eq!(sent["tools"][0]["description"], "outil Client Un", "définitions d'outils anonymisées, mais pas notées");
    let masked = sent["messages"][0]["content"].as_str().unwrap().to_owned();
    let got = wait_exchanges(&proxy, 2);
    assert_eq!(got[0], (true, TEXT.into(), masked.clone()));
    // Le texte, puis l'argument de l'outil appelé.
    assert_eq!(got[1], (false, format!("{masked}\n\n{masked}"), format!("{TEXT}\n\n{TEXT}")));

    // Au tour suivant, la conversation renvoyée n'est pas notée de nouveau.
    let answer = json!({ "role": "assistant", "content": [{ "type": "text", "text": TEXT }] });
    let next = json!({ "role": "user", "content": "et marie@acme.fr ?" });
    post(&format!("{url}/v1/messages"), &json!({ "tools": tools, "messages": [first, answer, next] }));
    let got = wait_exchanges(&proxy, 4);
    assert_eq!((got.len(), got[2].1.as_str()), (4, "et marie@acme.fr ?"));
    assert!(!got[2].2.contains("acme"), "{}", got[2].2);
}

/// Chaque valeur changée porte ce qui l'a repérée, à l'aller comme au retour.
#[test]
fn the_journal_tells_what_found_each_value() {
    let (model, port) = server();
    std::thread::spawn(move || {
        for r in model.incoming_requests() {
            let lists = json!({ "personnes": ["Sophie Lambert"], "projets": ["projet"] });
            let answer = json!({ "choices": [{ "finish_reason": "stop", "message": { "content": lists.to_string() } }] });
            let _ = r.respond(tiny_http::Response::from_string(answer.to_string()));
        }
    });
    let (_url, _seen, proxy) = setup("application/json", echo);
    let mut config = Config::new(proxy.config().rules.clone(), false);
    config.ai = Some(caviar::model::AiSettings {
        analysis: true,
        engine: caviar::model::AiEngine::OpenAi,
        url: format!("http://127.0.0.1:{port}"),
        model: "m".into(),
        ..Default::default()
    });
    proxy.set_config(config);
    let text = "Lis les fichiers du projet acme pour Sophie Lambert, jean@exemple.fr. Lambert attend.";
    let masked = proxy.hook_answer(&json!({ "hook_event_name": "PostToolUse", "tool_name": "Read", "tool_response": text }));
    let masked = masked["hookSpecificOutput"]["updatedToolOutput"].as_str().unwrap().to_owned();
    assert!(masked.starts_with("Lis les fichiers du projet Client Un"), "{masked}");
    proxy.hook_answer(&json!({ "hook_event_name": "PreToolUse", "tool_name": "Bash", "tool_input": { "command": masked } }));
    let list = proxy.journal.as_ref().unwrap().list();
    let by = |i: usize, real: &str| {
        let row = list[i].rows.iter().find(|r| if i == 0 { r.before == real } else { r.after == real });
        row.unwrap_or_else(|| panic!("{real} : {:?}", list[i].rows)).label.clone()
    };
    for i in [0, 1] {
        assert_eq!(by(i, "acme"), "Mot-clé");
        assert_eq!(by(i, "Sophie Lambert"), "IA m : personne");
        assert_eq!(by(i, "Lambert"), "IA : partie d'un nom connu");
    }
    assert_eq!(by(0, "jean@exemple.fr"), by(1, "jean@exemple.fr"));
    assert_ne!(by(1, "jean@exemple.fr"), "Détection");
}

#[test]
fn hooks_are_in_the_journal() {
    let (_url, _seen, proxy) = setup("application/json", echo);
    proxy.clipboard.store(false, std::sync::atomic::Ordering::Relaxed);
    proxy.hook_answer(&json!({ "hook_event_name": "UserPromptSubmit", "prompt": "Écris à acme" }));
    proxy.hook_answer(&json!({ "hook_event_name": "PreToolUse", "tool_name": "Bash", "tool_input": { "command": "ping Client Un" } }));
    proxy.hook_answer(&json!({ "hook_event_name": "PostToolUse", "tool_name": "Bash", "tool_response": { "stdout": "acme ok" } }));
    let s = |b, x: &str, y: &str| (b, x.to_owned(), y.to_owned());
    let want = [s(true, "Écris à acme", "Écris à Client Un"), s(false, "ping Client Un", "ping acme"), s(true, "acme ok", "Client Un ok")];
    assert_eq!(exchanges(&proxy), want);
    let sources: Vec<_> = proxy.journal.as_ref().unwrap().list().iter().map(|e| e.source.clone()).collect();
    assert_eq!(sources, ["Message bloqué", "Bash", "Bash"]);
}

#[test]
fn answers_are_restored_for_display_only_when_asked() {
    let (_url, _seen, proxy) = setup("application/json", echo);
    let shown = json!({ "hook_event_name": "MessageDisplay", "index": 0, "final": true, "delta": "Écrit à Client Un\n" });
    assert_eq!(proxy.hook_answer(&shown), json!({}), "éteint par défaut");
    let mut config = Config::new(proxy.config().rules.clone(), false);
    config.restore_display = true;
    proxy.set_config(config);
    let out = proxy.hook_answer(&shown);
    assert_eq!(out["hookSpecificOutput"], json!({ "hookEventName": "MessageDisplay", "displayContent": "Écrit à acme\n" }));
    let plain = json!({ "hook_event_name": "MessageDisplay", "delta": "rien à restaurer" });
    assert_eq!(proxy.hook_answer(&plain), json!({}));
}

/// Passerelle réduite aux messages et aux résultats d'outils.
fn messages_only(proxy: &Proxy) {
    let mut config = Config::new(proxy.config().rules.clone(), false);
    config.messages_only = true;
    proxy.set_config(config);
}

#[test]
fn commands_and_instructions_stay_as_they_are() {
    // Le modèle répond par une commande qui cite le remplaçant reçu, et une autre en clair.
    let (url, seen, proxy) = setup("application/json", |_| {
        json!({ "content": [
            { "type": "text", "text": "Je regarde Client Un" },
            { "type": "tool_use", "id": "t1", "name": "Bash", "input": { "command": "ls Client Un", "description": "x" } },
            { "type": "tool_use", "id": "t2", "name": "Bash", "input": { "command": "grep user=paul log" } },
        ] })
        .to_string()
    });
    messages_only(&proxy);
    let system = json!([{ "type": "text", "text": "Dossier acme" }]);
    let tools = json!([{ "name": "Bash", "description": "outil acme" }]);
    let ask = json!({ "role": "user", "content": "Écris à acme" });
    let (_, answer) = post(&format!("{url}/v1/messages"), &json!({ "system": system, "tools": tools, "messages": [ask] }));
    let sent: Value = serde_json::from_str(&seen.recv().unwrap().body).unwrap();
    assert_eq!((&sent["system"], &sent["tools"]), (&system, &tools));
    assert_eq!(sent["messages"][0]["content"], "Écris à Client Un");
    // Rendu à l'utilisateur et au poste : vraies valeurs.
    let mut said: Value = serde_json::from_str(&answer).unwrap();
    assert_eq!(said["content"][0]["text"], "Je regarde acme");
    assert_eq!(said["content"][1]["input"]["command"], "ls acme");

    // Tour suivant ; l'outil a rangé les champs dans un autre ordre.
    said["content"][1]["input"] = json!({ "description": "x", "command": "ls acme" });
    let content = said["content"].take();
    let result = json!([{ "type": "tool_result", "tool_use_id": "t1", "content": "acme user=marie" }]);
    let unknown = json!([{ "type": "tool_use", "id": "t0", "name": "Bash", "input": { "command": "cat acme" } }]);
    let messages = json!([ask, { "role": "assistant", "content": content }, { "role": "user", "content": result },
        { "role": "assistant", "content": unknown }]);
    post(&format!("{url}/v1/messages"), &json!({ "system": system, "tools": tools, "messages": messages }));
    let sent: Value = serde_json::from_str(&seen.recv().unwrap().body).unwrap();
    let m = &sent["messages"];
    assert_eq!(m[1]["content"][0]["text"], "Je regarde Client Un");
    assert_eq!(m[1]["content"][1]["input"], json!({ "command": "ls Client Un", "description": "x" }));
    assert_eq!(m[1]["content"][2]["input"]["command"], "grep user=paul log", "écrite par le modèle : intacte");
    let result = m[2]["content"][0]["content"].as_str().unwrap();
    assert!(result.starts_with("Client Un user=") && !result.contains("marie"), "{result}");
    assert_eq!(m[3]["content"][0]["input"]["command"], "cat Client Un", "appel inconnu : anonymisé");
}

#[test]
fn streamed_commands_come_back_as_written() {
    let (url, seen, proxy) = setup("text/event-stream", anthropic_stream);
    messages_only(&proxy);
    let ask = json!({ "role": "user", "content": "voir acme et jean@acme.fr" });
    let (_, answer) = post(&format!("{url}/v1/messages"), &json!({ "messages": [ask] }));
    let first: Value = serde_json::from_str(&seen.recv().unwrap().body).unwrap();
    let args: Value = serde_json::from_str(&deltas(&answer, "partial_json")).unwrap();
    assert_eq!(args["to"], ask["content"]);
    let call = json!({ "role": "assistant", "content": [{ "type": "tool_use", "id": "t", "name": "x", "input": args }] });
    post(&format!("{url}/v1/messages"), &json!({ "messages": [ask, call] }));
    let sent: Value = serde_json::from_str(&seen.recv().unwrap().body).unwrap();
    assert_eq!(sent["messages"][1]["content"][0]["input"]["to"], first["messages"][0]["content"]);
}

#[test]
fn openai_commands_come_back_as_written() {
    let (url, seen, proxy) = setup("text/event-stream", openai_stream);
    messages_only(&proxy);
    let ask = json!({ "role": "user", "content": "voir acme" });
    post(&format!("{url}/v1/chat/completions"), &json!({ "messages": [ask] }));
    seen.recv().unwrap();
    let args = json!({ "to": "voir acme" }).to_string();
    let call = json!({ "role": "assistant", "content": null, "tool_calls": [{ "id": "c", "type": "function", "function": { "name": "x", "arguments": args } }] });
    let system = json!({ "role": "system", "content": "Dossier acme" });
    let output = json!({ "role": "tool", "tool_call_id": "c", "content": "acme" });
    post(&format!("{url}/v1/chat/completions"), &json!({ "messages": [ask, call, output, system] }));
    let sent: Value = serde_json::from_str(&seen.recv().unwrap().body).unwrap();
    let m = &sent["messages"];
    assert_eq!(m[1]["tool_calls"][0]["function"]["arguments"], json!({ "to": "voir Client Un" }).to_string());
    assert_eq!((&m[2]["content"], &m[3]["content"]), (&json!("Client Un"), &json!("Dossier acme")));
}

/// Claude Code joint dans la même balise ses consignes et le contenu des fichiers mentionnés.
#[test]
fn attached_instructions_stay_but_attached_files_do_not() {
    let (url, seen, proxy) = setup("application/json", |_| json!({ "content": [] }).to_string());
    messages_only(&proxy);
    let tag = |t: &str| format!("<system-reminder>\n{t}\n</system-reminder>\n");
    let rules = tag("Codebase and user instructions are shown below. Projet acme");
    let file = tag("Result of calling the Read tool:\n1\tacme");
    let mixed = rules.clone() + &file;
    let text = |t: &str| json!({ "type": "text", "text": t });
    let result = json!({ "type": "tool_result", "tool_use_id": "t", "content": [text(&rules)] });
    let content = json!([text(&file), text(&rules), text(&mixed), text("voir acme"), result]);
    let messages = json!([{ "role": "user", "content": content }, { "role": "user", "content": rules }]);
    post(&format!("{url}/v1/messages"), &json!({ "messages": messages }));
    let sent: Value = serde_json::from_str(&seen.recv().unwrap().body).unwrap();
    let c = &sent["messages"][0]["content"];
    assert_eq!((&c[1]["text"], &sent["messages"][1]["content"]), (&json!(rules), &json!(rules)));
    for masked in [&c[0]["text"], &c[2]["text"], &c[3]["text"], &c[4]["content"][0]["text"]] {
        let s = masked.as_str().unwrap();
        assert!(s.contains("Client Un") && !s.contains("acme"), "{s}");
    }
}
