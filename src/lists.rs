//! Échange des listes d'un espace (mots-clés et motifs personnalisés) dans un fichier JSON.
//! Ce fichier est en clair : l'interface le dit avant de l'écrire.
use crate::engine::detectors::{self, Detector};
use crate::engine::validate::Check;
use crate::engine::Keyword;
use crate::lang::tr;
use crate::model::{now, Workspace};
use crate::trf;
use serde::{Deserialize, Serialize};

const VERSION: u32 = 1;
/// Un fichier de listes tient en quelques kilo-octets ; au-delà, c'est autre chose.
pub const SIZE_LIMIT: u64 = 5 * 1024 * 1024;

#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct Lists {
    caviar_lists: u32,
    #[serde(default)]
    keywords: Vec<Word>,
    #[serde(default)]
    patterns: Vec<Pattern>,
}

#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct Word {
    find: String,
    #[serde(default)]
    replace: String,
    #[serde(default = "yes")]
    on: bool,
}

#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct Pattern {
    name: String,
    pattern: String,
    #[serde(default)]
    token: String,
    #[serde(default = "yes")]
    on: bool,
}

fn yes() -> bool {
    true
}

pub fn export(w: &Workspace) -> String {
    let lists = Lists {
        caviar_lists: VERSION,
        keywords: w.keywords.iter().map(|k| Word { find: k.find.clone(), replace: k.replace.clone(), on: k.on }).collect(),
        patterns: w
            .detectors
            .iter()
            .filter(|d| !d.builtin)
            .map(|d| Pattern { name: d.name.clone(), pattern: d.pattern.clone(), token: d.token.clone(), on: d.on })
            .collect(),
    };
    serde_json::to_string_pretty(&lists).expect("listes sérialisables") + "\n"
}

fn read(json: &str) -> Result<Lists, String> {
    let lists: Lists = serde_json::from_str(json.trim_start_matches('\u{feff}'))
        .map_err(|e| trf!("ce n'est pas un fichier de listes Caviar ({e})", e = e))?;
    if lists.caviar_lists != VERSION {
        return Err(tr("version de fichier non reconnue").into());
    }
    if lists.keywords.iter().any(|k| k.find.trim().is_empty()) {
        return Err(tr("mot-clé vide").into());
    }
    for p in &lists.patterns {
        if p.name.trim().is_empty() {
            return Err(tr("motif sans nom").into());
        }
        let rx = detectors::compile(&p.pattern).map_err(|e| trf!("motif « {name} » invalide : {e}", name = p.name, e = e))?;
        if rx.is_match("").unwrap_or(true) {
            return Err(trf!("motif « {name} » invalide : il accepte un texte vide", name = p.name));
        }
    }
    Ok(lists)
}

/// Fusionne le fichier dans l'espace : ce qui y est déjà n'est ni doublé ni modifié.
/// Tout le fichier est contrôlé d'abord ; rend le nombre de mots-clés et de motifs ajoutés.
pub fn import(json: &str, w: &mut Workspace) -> Result<(usize, usize), String> {
    let lists = read(json)?;
    let (words, patterns) = (w.keywords.len(), w.detectors.len());
    for k in lists.keywords {
        let find = k.find.trim();
        if !w.keywords.iter().any(|x| x.find == find) {
            w.keywords.push(Keyword { find: find.into(), replace: k.replace, on: k.on });
        }
    }
    for p in lists.patterns {
        if !w.detectors.iter().any(|d| d.pattern == p.pattern) {
            w.detectors.push(Detector {
                id: format!("perso-{}-{}", now(), w.detectors.len()),
                name: p.name,
                pattern: p.pattern,
                token: p.token,
                check: Check::None,
                on: p.on,
                builtin: false,
            });
        }
    }
    Ok((w.keywords.len() - words, w.detectors.len() - patterns))
}
