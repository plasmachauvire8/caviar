//! Proxy local : reçoit les requêtes d'un outil d'IA, les anonymise, les transmet au
//! fournisseur et restaure la réponse. N'écoute que sur la boucle locale ; les clés
//! d'API passent dans les en-têtes, sans être lues ni enregistrées.
pub mod body;
mod stream;

use body::Rules;
use caviar::engine::Mapping;
use caviar::lang::tr;
use caviar::{trf, vault};
use serde_json::{json, Value};
use std::io::{BufRead, BufReader, Read, Write};
use std::path::PathBuf;
use std::sync::{Arc, Mutex, PoisonError};
use tiny_http::{Header, Method, Request, Response, Server};
use ureq::tls::{RootCerts, TlsConfig};
use ureq::Agent;

const BODY_LIMIT: u64 = 50 * 1024 * 1024;
const ANTHROPIC: &str = "https://api.anthropic.com";
const OPENAI: &str = "https://api.openai.com";

/// En-têtes propres à une connexion, recalculés de chaque côté.
const HOP: &[&str] =
    &["accept-encoding", "connection", "content-encoding", "content-length", "expect", "host", "keep-alive", "transfer-encoding"];

pub struct Proxy {
    pub rules: Rules,
    pub mapping: Mutex<Mapping>,
    /// Correspondances gardées d'un lancement à l'autre, chiffrées pour le compte Windows.
    pub mapping_file: Option<PathBuf>,
    /// Remplace le fournisseur déduit de la requête (autre service, modèle local…).
    pub upstream: Option<String>,
    pub allow_binary: bool,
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

fn header<'a>(r: &'a Request, name: &'static str) -> Option<&'a str> {
    r.headers().iter().find(|h| h.field.equiv(name)).map(|h| h.value.as_str())
}

fn refuse(request: Request, status: u16, message: &str) {
    eprintln!("caviar-proxy : {status} {message}");
    let body = json!({ "type": "error", "error": { "type": "caviar_proxy", "message": message } });
    let kind = Header::from_bytes("Content-Type", "application/json").expect("en-tête valide");
    let _ = request.respond(Response::from_string(body.to_string()).with_status_code(status).with_header(kind));
}

pub fn serve(server: Server, proxy: Arc<Proxy>) {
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
            return refuse(request, 403, tr("requête refusée : réservé aux programmes de cette machine"));
        }
        let url = request.url().to_owned();
        let path = url.split('?').next().unwrap_or("");
        let method = request.method().clone();
        let default = match (&method, path) {
            (Method::Post, "/v1/messages" | "/v1/messages/count_tokens") => ANTHROPIC,
            (Method::Post, "/v1/chat/completions") => OPENAI,
            (Method::Get, "/v1/models") if header(&request, "anthropic-version").is_some() => ANTHROPIC,
            (Method::Get, "/v1/models") => OPENAI,
            // Ce qui n'est pas compris n'est pas transmis : rien ne part en clair par mégarde.
            _ => return refuse(request, 404, &trf!("adresse non prise en charge : {path}", path = path)),
        };
        let target = format!("{}{url}", self.upstream.as_deref().unwrap_or(default));

        let mut raw = vec![];
        if let Err(e) = request.as_reader().take(BODY_LIMIT + 1).read_to_end(&mut raw) {
            return refuse(request, 400, &e.to_string());
        }
        if raw.len() as u64 > BODY_LIMIT {
            return refuse(request, 413, tr("plus de 50 Mo"));
        }
        if method == Method::Post {
            raw = match self.anonymize(&raw, path) {
                Ok(b) => b,
                Err((status, e)) => return refuse(request, status, &e),
            };
        }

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
            Ok(Err(e)) => return refuse(request, 502, &trf!("fournisseur injoignable : {e}", e = e)),
            Err(e) => return refuse(request, 400, &e.to_string()),
        };
        self.answer(request, response);
    }

    fn anonymize(&self, raw: &[u8], path: &str) -> Result<Vec<u8>, (u16, String)> {
        let mut body: Value = serde_json::from_slice(raw)
            .ok()
            .filter(Value::is_object)
            .ok_or_else(|| (400, tr("requête illisible : rien n'est transmis").to_owned()))?;
        let mut map = self.mapping.lock().unwrap_or_else(PoisonError::into_inner);
        let n = self.rules.anonymize(&mut body, &mut map, self.allow_binary).map_err(|e| (400, e))?;
        if let Some(p) = &self.mapping_file {
            vault::save_mapping(p, &map).map_err(|e| (500, e))?;
        }
        // Ni contenu ni valeurs dans le journal.
        eprintln!("{path} : {}", caviar::lang::count(n, "remplacement", "remplacements"));
        Ok(body.to_string().into_bytes())
    }

    fn answer(&self, request: Request, response: ureq::http::Response<ureq::Body>) {
        let status = response.status().as_u16();
        let headers: Vec<(String, String)> = response
            .headers()
            .iter()
            .filter(|(n, _)| !HOP.contains(&n.as_str()))
            .filter_map(|(n, v)| Some((n.as_str().to_owned(), v.to_str().ok()?.to_owned())))
            .collect();
        let streamed = headers.iter().any(|(n, v)| n == "content-type" && v.starts_with("text/event-stream"));
        let body = response.into_body();
        // Une copie : le verrou ne doit pas retenir les autres requêtes pendant le flux.
        let map = self.mapping.lock().unwrap_or_else(PoisonError::into_inner).clone();

        if streamed {
            let reader = BufReader::new(body.into_with_config().limit(u64::MAX).reader());
            if let Err(e) = self.stream(request.into_writer(), status, &headers, reader, &map) {
                eprintln!("caviar-proxy : {}", trf!("flux interrompu : {e}", e = e));
            }
            return;
        }
        let mut raw = vec![];
        if let Err(e) = body.into_with_config().limit(BODY_LIMIT).reader().read_to_end(&mut raw) {
            return refuse(request, 502, &trf!("fournisseur injoignable : {e}", e = e));
        }
        let raw = match serde_json::from_slice::<Value>(&raw) {
            Ok(mut v) => {
                self.rules.restore(&mut v, &map);
                v.to_string().into_bytes()
            }
            Err(_) => self.rules.restore_text(&String::from_utf8_lossy(&raw), &map).into_bytes(),
        };
        let mut out = Response::from_data(raw).with_status_code(status);
        for (n, v) in headers {
            if let Ok(h) = Header::from_bytes(n.as_bytes(), v.as_bytes()) {
                out.add_header(h);
            }
        }
        let _ = request.respond(out);
    }

    /// Écrit la réponse par morceaux, envoyés dès qu'ils sont prêts.
    fn stream(
        &self,
        mut w: Box<dyn Write + Send>,
        status: u16,
        headers: &[(String, String)],
        reader: impl BufRead,
        map: &Mapping,
    ) -> std::io::Result<()> {
        write!(w, "HTTP/1.1 {status} OK\r\nTransfer-Encoding: chunked\r\n")?;
        for (n, v) in headers {
            write!(w, "{n}: {v}\r\n")?;
        }
        w.write_all(b"\r\n")?;
        w.flush()?;
        let mut restorer = stream::Restorer::new(&self.rules, map);
        let (mut name, mut data) = (None::<String>, String::new());
        let send = |w: &mut Box<dyn Write + Send>, out: String| -> std::io::Result<()> {
            if out.is_empty() {
                return Ok(()); // un morceau vide terminerait la réponse
            }
            write!(w, "{:x}\r\n{out}\r\n", out.len())?;
            w.flush()
        };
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
                send(&mut w, restorer.event(name.take().as_deref(), &data))?;
                data.clear();
            }
        }
        send(&mut w, restorer.finish())?;
        w.write_all(b"0\r\n\r\n")?;
        w.flush()
    }
}
