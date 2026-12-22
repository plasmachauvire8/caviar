//! `caviar-proxy` : lance le proxy local d'anonymisation.
use caviar::lang::{self, tr};
use caviar::gateway::Control;
use caviar::model::{AiSettings, Settings, Workspace};
use caviar::{lists, trf, vault};
use caviar_proxy::{body::Rules, check_upstream, serve, Config, Proxy};
use std::io::BufRead;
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
      --ai                analyser aussi chaque requête avec le modèle GLiNER local
      --control           réglages lus sur l'entrée standard (usage par Caviar) ;
                          s'arrête quand elle se ferme
      --lang <code>       langue des messages
  -h, --help              cette aide")
}

fn start() -> Result<Option<(u16, Proxy, bool)>, String> {
    let mut port = 8484;
    let (mut ai, mut control) = (false, false);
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
            "--ai" => ai = true,
            "--control" => control = true,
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
    let mut config = Config::new(rules, allow_binary);
    config.ai = ai.then(|| AiSettings { analysis: true, ..Default::default() });
    // Piloté par Caviar : rien ne passe avant ses réglages.
    config.ready = !control;
    let mut proxy = Proxy::new(config, upstream);
    proxy.mapping = Mutex::new(mapping);
    proxy.mapping_file = map_file;
    Ok(Some((port, proxy, control)))
}

/// Une ligne JSON par changement de réglages ; l'entrée fermée, Caviar l'est aussi.
fn follow_control(proxy: Arc<Proxy>) {
    for line in std::io::stdin().lock().lines().map_while(Result::ok) {
        match serde_json::from_str::<Control>(&line) {
            Ok(c) => proxy.set_config(Config::from_control(c)),
            Err(e) => eprintln!("caviar-proxy : {}", trf!("réglages illisibles : {e}", e = e)),
        }
    }
    std::process::exit(0);
}

fn main() -> ExitCode {
    lang::set("");
    let (port, proxy, control) = match start() {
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
    let proxy = Arc::new(proxy);
    if control {
        let p = proxy.clone();
        std::thread::spawn(move || follow_control(p));
    }
    serve(server, proxy);
    ExitCode::SUCCESS
}
