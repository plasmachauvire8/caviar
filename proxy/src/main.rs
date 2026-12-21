//! `caviar-proxy` : lance le proxy local d'anonymisation.
use caviar::lang::{self, tr};
use caviar::model::{Settings, Workspace};
use caviar::{lists, trf, vault};
use caviar_proxy::{body::Rules, check_upstream, serve, Proxy};
use std::process::ExitCode;
use std::sync::{Arc, Mutex};

fn help() -> &'static str {
    tr(r"Utilisation : caviar-proxy [options]

Proxy local pour API d'IA (Anthropic et OpenAI) : les requêtes sont anonymisées avant
de partir, les réponses restaurées au retour.

      --port <n>          port d'écoute sur 127.0.0.1 (8484 par défaut)
      --upstream <url>    fournisseur, à la place de celui déduit de la requête
      --lists <fichier>   mots-clés et motifs exportés depuis Caviar
      --map <fichier>     garder les correspondances, chiffrées pour ce compte Windows
      --strict            remplacer aussi les éléments « à vérifier »
      --allow-binary      laisser passer images et fichiers, sans les examiner
      --lang <code>       langue des messages
  -h, --help              cette aide")
}

fn start() -> Result<Option<(u16, Proxy)>, String> {
    let mut port = 8484;
    let (mut upstream, mut lists_file, mut map_file) = (None, None, None);
    let (mut strict, mut allow_binary) = (false, false);
    let mut args = std::env::args().skip(1);
    while let Some(arg) = args.next() {
        let mut value = || args.next().ok_or_else(|| trf!("valeur manquante après {option}", option = arg));
        match arg.as_str() {
            "-h" | "--help" => {
                println!("{}", help());
                return Ok(None);
            }
            "--port" => port = value()?.parse().map_err(|_| tr("port invalide").to_owned())?,
            "--upstream" => upstream = Some(check_upstream(&value()?)?),
            "--lists" => lists_file = Some(value()?),
            "--map" => map_file = Some(std::path::PathBuf::from(value()?)),
            "--lang" => drop(lang::set(&value()?)),
            "--strict" => strict = true,
            "--allow-binary" => allow_binary = true,
            _ => return Err(trf!("option inconnue : {option}", option = arg.split('=').next().unwrap_or(""))),
        }
    }
    let mut w = Workspace::new("proxy");
    if let Some(p) = lists_file {
        let bytes = std::fs::read(&p).map_err(|e| trf!("{name} : ouverture impossible ({e})", name = p, e = e))?;
        lists::import(&caviar::ui::decode(&bytes), &mut w).map_err(|e| trf!("Importation impossible : {e}", e = e))?;
    }
    let mapping = match &map_file {
        Some(p) if p.exists() => vault::load_mapping(p)?,
        _ => Default::default(),
    };
    let rules = Rules {
        keywords: w.keywords,
        detectors: w.detectors,
        exclusions: Settings::default().exclusions.into_iter().map(|e| e.to_lowercase()).collect(),
        options: caviar::engine::Options { strict, note: false, ..w.options },
    };
    Ok(Some((port, Proxy { rules, mapping: Mutex::new(mapping), mapping_file: map_file, upstream, allow_binary })))
}

fn main() -> ExitCode {
    lang::set("");
    let (port, proxy) = match start() {
        Ok(Some(x)) => x,
        Ok(None) => return ExitCode::SUCCESS,
        Err(e) => {
            eprintln!("caviar-proxy : {e}");
            return ExitCode::from(2);
        }
    };
    let server = match tiny_http::Server::http(("127.0.0.1", port)) {
        Ok(s) => s,
        Err(e) => {
            eprintln!("caviar-proxy : {}", trf!("port {port} indisponible : {e}", port = port, e = e));
            return ExitCode::FAILURE;
        }
    };
    let url = format!("http://127.0.0.1:{port}");
    eprintln!("{}", trf!("À l'écoute sur {url}", url = url));
    eprintln!("  ANTHROPIC_BASE_URL={url}\n  OPENAI_BASE_URL={url}/v1");
    serve(server, Arc::new(proxy));
    ExitCode::SUCCESS
}
