//! `caviar-ia` : repère les noms d'un texte avec un modèle local et rend un fichier de
//! listes, à importer dans Caviar ou à passer à `--lists`.
use caviar::lang::{self, tr};
use caviar::model::Workspace;
use caviar::{lists, trf};
use caviar_ia::{add_keywords, Finder, DEFAULT_MODEL, DEFAULT_URL};
use std::io::{IsTerminal, Read, Write};
use std::process::ExitCode;

fn help() -> &'static str {
    tr(r"Utilisation : caviar-ia [options] [fichier]

Repère les noms d'un texte (personnes, organisations, lieux, projets, machines, comptes)
avec un modèle local servi par Ollama, et écrit sur la sortie standard un fichier de
listes pour Caviar. Ce fichier contient les valeurs en clair. Sans fichier, lit
l'entrée standard.

      --model <nom>       modèle Ollama (qwen2.5:7b-instruct par défaut)
      --url <url>         adresse d'Ollama, sur cette machine seulement
      --lists <fichier>   listes existantes à compléter
      --lang <code>       langue des messages et des remplaçants
  -h, --help              cette aide")
}

fn read(path: &str) -> Result<String, String> {
    let bytes = std::fs::read(path).map_err(|e| trf!("{name} : ouverture impossible ({e})", name = path, e = e))?;
    Ok(caviar::ui::decode(&bytes))
}

fn run() -> Result<(), String> {
    let (mut model, mut url) = (DEFAULT_MODEL.to_owned(), DEFAULT_URL.to_owned());
    let (mut lists_file, mut file) = (None, None);
    let mut args = std::env::args().skip(1);
    while let Some(arg) = args.next() {
        let mut value = || args.next().ok_or_else(|| trf!("valeur manquante après {option}", option = arg));
        match arg.as_str() {
            "-h" | "--help" => {
                println!("{}", help());
                return Ok(());
            }
            "--model" => model = value()?,
            "--url" => url = value()?,
            "--lists" => lists_file = Some(value()?),
            "--lang" => drop(lang::set(&value()?)),
            _ if !arg.starts_with('-') && file.is_none() => file = Some(arg),
            _ => return Err(trf!("option inconnue : {option}", option = arg.split('=').next().unwrap_or(""))),
        }
    }
    let mut w = Workspace::new("ia");
    if let Some(p) = lists_file {
        lists::import(&read(&p)?, &mut w).map_err(|e| trf!("Importation impossible : {e}", e = e))?;
    }
    let text = match file {
        Some(p) => read(&p)?,
        None if std::io::stdin().is_terminal() => {
            eprintln!("{}", help());
            return Ok(());
        }
        None => {
            let mut bytes = vec![];
            std::io::stdin().read_to_end(&mut bytes).map_err(|e| e.to_string())?;
            caviar::ui::decode(&bytes)
        }
    };
    let found = Finder::new(&url, &model)?.find(&text)?;
    let n = add_keywords(&found, &text, &mut w.keywords);
    std::io::stdout().lock().write_all(lists::export(&w).as_bytes()).map_err(|e| e.to_string())?;
    eprintln!("{}", lang::count(n, "nom ajouté", "noms ajoutés"));
    Ok(())
}

fn main() -> ExitCode {
    lang::set("");
    match run() {
        Ok(()) => ExitCode::SUCCESS,
        Err(e) => {
            eprintln!("caviar-ia : {e}");
            ExitCode::FAILURE
        }
    }
}
