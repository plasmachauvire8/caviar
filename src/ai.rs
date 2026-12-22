//! Analyse complémentaire par IA locale : appel de caviar-ia, programme à part placé à côté
//! de Caviar. Caviar n'en contient ni le modèle ni le code réseau ; le texte passe par un
//! tube et le résultat revient de même, rien n'est écrit sur le disque.
use crate::engine::Keyword;
use crate::lang::tr;
use crate::model::Workspace;
use crate::trf;
use std::io::Write;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};

/// caviar-ia.exe à côté du programme, seul emplacement accepté : jamais le PATH.
pub fn program() -> Option<PathBuf> {
    let exe = std::env::current_exe().ok()?.parent()?.join("caviar-ia.exe");
    exe.is_file().then_some(exe)
}

/// Lance l'analyse et rend les mots-clés proposés (valeur, remplaçant suggéré).
/// `lang` vide : celle de Windows, comme Caviar. `args` : moteur et modèle choisis.
pub fn run(program: &Path, text: &str, lang: &str, args: &[String]) -> Result<Vec<Keyword>, String> {
    let mut cmd = Command::new(program);
    cmd.args(args);
    if !lang.is_empty() {
        cmd.args(["--lang", lang]);
    }
    cmd.stdin(Stdio::piped()).stdout(Stdio::piped()).stderr(Stdio::piped());
    {
        use std::os::windows::process::CommandExt;
        cmd.creation_flags(0x0800_0000); // CREATE_NO_WINDOW : pas de console qui clignote
    }
    let failed = |e: String| trf!("analyse par IA impossible : {e}", e = e);
    let mut child = cmd.spawn().map_err(|e| failed(e.to_string()))?;
    // Écrire depuis un autre fil : le programme peut écrire avant d'avoir tout lu.
    let mut stdin = child.stdin.take().expect("entrée en tube");
    let bytes = text.as_bytes().to_vec();
    let writer = std::thread::spawn(move || stdin.write_all(&bytes));
    let out = child.wait_with_output().map_err(|e| failed(e.to_string()))?;
    let _ = writer.join();
    if !out.status.success() {
        let err = String::from_utf8_lossy(&out.stderr);
        let last = err.lines().rev().find(|l| !l.trim().is_empty()).unwrap_or_default();
        return Err(failed(last.trim_start_matches("caviar-ia : ").trim().to_owned()));
    }
    let mut w = Workspace::new("ia");
    crate::lists::import(&String::from_utf8_lossy(&out.stdout), &mut w).map_err(failed)?;
    Ok(w.keywords)
}

/// Remplaçant libre sur le modèle du suggéré : « PERSONNE_03 » devient le premier
/// « PERSONNE_nn » que ni `taken` ni les mots-clés n'utilisent.
pub fn free_replacement(suggested: &str, keywords: &[Keyword], taken: impl Fn(&str) -> bool) -> String {
    let prefix = suggested.trim_end_matches(|c: char| c.is_ascii_digit());
    let prefix = if prefix.is_empty() { tr("NOM_") } else { prefix };
    (1..)
        .map(|n| format!("{prefix}{n:02}"))
        .find(|t| !taken(t) && !keywords.iter().any(|k| k.replace.eq_ignore_ascii_case(t) || k.find.eq_ignore_ascii_case(t)))
        .expect("un numéro libre")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn replacements_skip_what_is_used() {
        let k = |f: &str, r: &str| Keyword { find: f.into(), replace: r.into(), on: true };
        let keywords = [k("Paul", "PERSONNE_01"), k("Ana", "personne_02")];
        assert_eq!(free_replacement("PERSONNE_01", &keywords, |t| t == "PERSONNE_03"), "PERSONNE_04");
        assert_eq!(free_replacement("LIEU_07", &keywords, |_| false), "LIEU_01");
        assert_eq!(free_replacement("12", &[], |_| false), "NOM_01");
    }
}
