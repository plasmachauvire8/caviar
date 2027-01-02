//! `caviar-cli ia` : repère les noms d'un texte avec un modèle local et rend un fichier de
//! listes, à importer dans Caviar ou à passer à `--lists`. GLiNER par défaut, sur le
//! processeur ; Ollama sur demande.
use crate::lang::{self, tr};
use crate::model::Workspace;
use crate::{lists, trf};
use crate::ia::gliner::{Gliner, DEFAULT_THRESHOLD};
use crate::ia::{add_keywords, default_gliner, model_dir, Api, Finder, DEFAULT_OLLAMA_MODEL, DEFAULT_URL};
use std::path::PathBuf;
use std::io::{IsTerminal, Read, Write};
use std::process::ExitCode;

fn help() -> &'static str {
    tr(r"Utilisation : caviar-cli ia [options] [fichier]

Repère les noms d'un texte (personnes, organisations, lieux, projets, machines, comptes)
avec un modèle local, et écrit sur la sortie standard un fichier de listes pour Caviar.
Ce fichier contient les valeurs en clair. Sans fichier, lit l'entrée standard.

Par défaut, le modèle GLiNER tourne sur le processeur, sans carte graphique ni serveur.

      --gliner <dossier>  dossier du modèle GLiNER (model.onnx, tokenizer.json,
                          onnxruntime.dll) ; par défaut « gliner » à côté du programme, sinon
                          %LOCALAPPDATA%\Caviar\gliner
      --threshold <n>     confiance minimale, de 0 à 1 (0.25 par défaut)
      --threads <n>       cœurs du processeur utilisés (tous par défaut)
      --ollama [modèle]   passer plutôt par Ollama (qwen2.5:7b-instruct par défaut),
                          plus lent, utile avec une carte graphique
      --openai            passer par un serveur au format OpenAI (LM Studio, vLLM…)
      --model <nom>       modèle du serveur
      --url <url>         adresse du serveur, sur cette machine sauf avec --remote
      --remote            admettre un serveur sur une autre machine : le texte y part
                          en clair
      --lists <fichier>   listes existantes à compléter
      --lang <code>       langue des messages et des remplaçants
  -v, --verbose           afficher chaque valeur trouvée et sa confiance
  -h, --help              cette aide")
}

fn read(path: &str) -> Result<String, String> {
    let bytes = std::fs::read(path).map_err(|e| trf!("{name} : ouverture impossible ({e})", name = path, e = e))?;
    Ok(crate::ui::decode(&bytes))
}

fn run(args: Vec<String>) -> Result<(), String> {
    let (mut ollama, mut url) = (None::<String>, DEFAULT_URL.to_owned());
    let (mut api, mut remote) = (Api::Ollama, false);
    let (mut gliner, mut threshold, mut threads, mut verbose) = (None, DEFAULT_THRESHOLD, 0, false);
    let (mut lists_file, mut file) = (None, None);
    let mut args = args.into_iter().peekable();
    while let Some(arg) = args.next() {
        // Le nom de modèle après --ollama est facultatif.
        if arg == "--ollama" {
            let name = args.next_if(|a| !a.starts_with('-') && a.contains(':'));
            ollama = Some(name.unwrap_or_else(|| DEFAULT_OLLAMA_MODEL.into()));
            continue;
        }
        let mut value = || args.next().ok_or_else(|| trf!("valeur manquante après {option}", option = arg));
        match arg.as_str() {
            "-h" | "--help" => {
                println!("{}", help());
                return Ok(());
            }
            "--gliner" => gliner = Some(model_dir(PathBuf::from(value()?))),
            "--threshold" => {
                threshold = value()?.parse().ok().filter(|t| (0.0..=1.0).contains(t)).ok_or_else(|| tr("seuil invalide : de 0 à 1").to_owned())?
            }
            "--threads" => threads = value()?.parse().map_err(|_| tr("nombre de cœurs invalide").to_owned())?,
            "-v" | "--verbose" => verbose = true,
            "--openai" => {
                api = Api::OpenAi;
                ollama.get_or_insert_with(String::new);
            }
            "--model" => ollama = Some(value()?),
            "--remote" => remote = true,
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
            crate::ui::decode(&bytes)
        }
    };
    let found = match ollama {
        Some(model) => Finder::new(&url, &model, api, remote)?.find(&text)?,
        None => Gliner::new(&gliner.unwrap_or_else(default_gliner), threshold, threads)?.find(&text)?,
    };
    if verbose {
        for f in &found {
            eprintln!("{:.2}  {}", f.score, f.value);
        }
    }
    let n = add_keywords(&found, &text, &mut w.keywords, |_| false);
    std::io::stdout().lock().write_all(lists::export(&w).as_bytes()).map_err(|e| e.to_string())?;
    eprintln!("{}", lang::count(n, "nom ajouté", "noms ajoutés"));
    Ok(())
}

/// `caviar-cli ia …` : `args` sans le nom de la commande.
pub fn main(args: Vec<String>) -> ExitCode {
    match run(args) {
        Ok(()) => ExitCode::SUCCESS,
        Err(e) => {
            eprintln!("caviar-cli ia : {e}");
            ExitCode::FAILURE
        }
    }
}
