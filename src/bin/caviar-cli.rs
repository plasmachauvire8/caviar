//! Ligne de commande : anonymiser ou restaurer des fichiers en lot, avec le moteur de Caviar.
//! Elle ne lit pas le coffre et ne demande jamais de PIN : les listes viennent d'un fichier
//! exporté, et les correspondances sont gardées chiffrées pour le compte Windows.
use caviar::engine::{self, Mapping, Options, Request};
use caviar::lang::{self, tr};
use caviar::model::{Settings, Workspace};
use caviar::{lists, trf, vault};
use std::collections::HashSet;
use std::ffi::OsString;
use std::io::{IsTerminal, Read, Write};
use std::path::{Path, PathBuf};
use std::process::ExitCode;

fn help() -> &'static str {
    tr(r"Utilisation : caviar-cli <anonymize|restore> [options] [fichiers…]

Sans fichier, lit l'entrée standard et écrit le résultat sur la sortie standard.

  -o, --output <dossier>  écrire chaque résultat dans ce dossier, sous le même nom
      --lists <fichier>   mots-clés et motifs exportés depuis Caviar
      --map <fichier>     correspondances, chiffrées pour ce compte Windows ;
                          créé ou complété par anonymize, exigé par restore
      --strict            remplacer aussi les éléments « à vérifier »
      --no-note           ne pas ajouter de note en fin de texte
      --force             remplacer les fichiers de sortie existants
      --lang <code>       langue des messages et de la note
  -h, --help              cette aide
  -V, --version           version")
}

#[derive(Default)]
struct Args {
    forward: bool,
    files: Vec<PathBuf>,
    output: Option<PathBuf>,
    lists: Option<PathBuf>,
    map: Option<PathBuf>,
    strict: bool,
    no_note: bool,
    force: bool,
}

/// `Ok(None)` : l'aide ou la version a été affichée.
fn parse(args: impl Iterator<Item = OsString>) -> Result<Option<Args>, String> {
    let mut args = args.peekable();
    let mut a = Args::default();
    let mut command = None;
    let mut plain = false; // après « -- », tout est un fichier
    while let Some(arg) = args.next() {
        let text = arg.to_str().unwrap_or("");
        if plain || !text.starts_with('-') || text == "-" {
            match command {
                None => command = Some(arg),
                Some(_) => a.files.push(arg.into()),
            }
            continue;
        }
        let mut value = || args.next().ok_or_else(|| trf!("valeur manquante après {option}", option = text));
        match text {
            "--" => plain = true,
            "-h" | "--help" => {
                println!("{}", help());
                return Ok(None);
            }
            "-V" | "--version" => {
                println!("caviar-cli {}", env!("CARGO_PKG_VERSION"));
                return Ok(None);
            }
            "-o" | "--output" => a.output = Some(value()?.into()),
            "--lists" => a.lists = Some(value()?.into()),
            "--map" => a.map = Some(value()?.into()),
            "--lang" => drop(lang::set(&value()?.to_string_lossy())),
            "--strict" => a.strict = true,
            "--no-note" => a.no_note = true,
            "--force" => a.force = true,
            // La valeur éventuelle n'est pas répétée : elle peut être un secret.
            _ => return Err(trf!("option inconnue : {option}", option = text.split('=').next().unwrap_or(""))),
        }
    }
    a.forward = match command.as_ref().and_then(|c| c.to_str()) {
        Some("anonymize") => true,
        Some("restore") => false,
        _ => return Err(tr("indiquer « anonymize » ou « restore »").into()),
    };
    if !a.forward && a.map.is_none() {
        return Err(tr("restore exige --map : sans correspondances, rien à restaurer").into());
    }
    if a.files.len() > 1 && a.output.is_none() {
        return Err(tr("plusieurs fichiers : indiquer un dossier avec --output").into());
    }
    Ok(Some(a))
}

fn read(path: &Path) -> Result<Vec<u8>, String> {
    std::fs::read(path).map_err(|e| trf!("{name} : ouverture impossible ({e})", name = path.display(), e = e))
}

fn write(path: &Path, data: &[u8]) -> Result<(), String> {
    std::fs::write(path, data).map_err(|e| trf!("{name} : écriture impossible ({e})", name = path.display(), e = e))
}

fn load_map(path: &Path) -> Result<Mapping, String> {
    let bad = |e: String| trf!("{name} : correspondances illisibles ({e})", name = path.display(), e = e);
    let plain = zeroize::Zeroizing::new(vault::unprotect(&read(path)?).map_err(bad)?);
    serde_json::from_slice(&plain).map_err(|e| bad(e.to_string()))
}

/// Écriture puis renommage : une coupure ne laisse pas un fichier tronqué.
fn save_map(path: &Path, map: &Mapping) -> Result<(), String> {
    let json = zeroize::Zeroizing::new(serde_json::to_vec(map).map_err(|e| e.to_string())?);
    let mut tmp = path.as_os_str().to_owned();
    tmp.push(".tmp");
    write(Path::new(&tmp), &vault::protect(&json)?)?;
    std::fs::rename(&tmp, path).map_err(|e| trf!("{name} : écriture impossible ({e})", name = path.display(), e = e))
}

/// Fichiers de sortie, tous contrôlés avant d'en écrire un seul.
fn targets(a: &Args, dir: &Path) -> Result<Vec<PathBuf>, String> {
    std::fs::create_dir_all(dir).map_err(|e| trf!("{name} : écriture impossible ({e})", name = dir.display(), e = e))?;
    let mut seen = HashSet::new();
    let one = |input: &PathBuf| {
        let name = input.file_name().ok_or_else(|| trf!("{name} : ce n'est pas un fichier", name = input.display()))?;
        let out = dir.join(name);
        if !seen.insert(name.to_string_lossy().to_lowercase()) {
            return Err(trf!("deux fichiers s'appellent {name}", name = name.to_string_lossy()));
        }
        if out.exists() {
            let same = |p: &Path| p.canonicalize().ok();
            if same(&out) == same(input) {
                return Err(trf!("{name} : la sortie écraserait l'original", name = out.display()));
            }
            if !a.force {
                return Err(trf!("{name} existe déjà : --force pour le remplacer", name = out.display()));
            }
        }
        Ok(out)
    };
    a.files.iter().map(one).collect()
}

fn run(a: Args) -> Result<(), String> {
    let mut w = Workspace::new("cli");
    if let Some(p) = &a.lists {
        let text = caviar::ui::decode(&read(p)?);
        lists::import(&text, &mut w).map_err(|e| trf!("Importation impossible : {e}", e = e))?;
    }
    let mut map = match &a.map {
        Some(p) if p.exists() || !a.forward => load_map(p)?,
        _ => Mapping::default(),
    };
    let options = Options { strict: a.strict, note: !a.no_note, ..w.options.clone() };
    let exclusions: HashSet<String> = Settings::default().exclusions.into_iter().map(|e| e.to_lowercase()).collect();
    let req = Request { keywords: &w.keywords, detectors: &w.detectors, exclusions: &exclusions, options: &options };
    let outputs = match &a.output {
        Some(d) if !a.files.is_empty() => targets(&a, d)?,
        Some(_) => return Err(tr("--output demande des fichiers d'entrée").into()),
        None => vec![],
    };

    let mut process = |bytes: &[u8]| -> Result<String, String> {
        let text = caviar::ui::decode(bytes);
        let out = if a.forward {
            engine::anonymize(&text, &req, &mut map)
        } else {
            engine::restore(&text, &req, &map)
        };
        // Avant le résultat : un texte anonymisé sans ses correspondances ne se restaure pas.
        if let (true, Some(p)) = (a.forward, &a.map) {
            save_map(p, &map)?;
        }
        // Les fins de ligne Windows sont rendues telles quelles.
        let windows = bytes.windows(2).any(|w| w == b"\r\n") || bytes.windows(4).any(|w| w == b"\r\0\n\0");
        Ok(if windows { out.text.replace('\n', "\r\n") } else { out.text })
    };
    let print = |text: String| {
        std::io::stdout().lock().write_all(text.as_bytes()).map_err(|e| e.to_string())
    };

    if a.files.is_empty() {
        let mut bytes = vec![];
        std::io::stdin().read_to_end(&mut bytes).map_err(|e| e.to_string())?;
        return print(process(&bytes)?);
    }
    if outputs.is_empty() {
        return print(process(&read(&a.files[0])?)?);
    }
    for (input, output) in a.files.iter().zip(&outputs) {
        let text = process(&read(input)?)?;
        write(output, text.as_bytes())?;
        eprintln!("{} -> {}", input.display(), output.display());
    }
    Ok(())
}

fn main() -> ExitCode {
    lang::set("");
    let args = match parse(std::env::args_os().skip(1)) {
        Ok(Some(a)) if a.files.is_empty() && std::io::stdin().is_terminal() => {
            eprintln!("{}", help());
            drop(a);
            return ExitCode::from(2);
        }
        Ok(Some(a)) => a,
        Ok(None) => return ExitCode::SUCCESS,
        Err(e) => {
            eprintln!("caviar-cli : {e}\n\n{}", help());
            return ExitCode::from(2);
        }
    };
    match run(args) {
        Ok(()) => ExitCode::SUCCESS,
        Err(e) => {
            eprintln!("caviar-cli : {e}");
            ExitCode::FAILURE
        }
    }
}
