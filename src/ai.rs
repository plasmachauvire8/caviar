//! Analyse complémentaire par IA : le modèle choisi dans les réglages repère des noms,
//! proposés comme mots-clés à relire.
use crate::engine::Keyword;
use crate::lang::tr;
use crate::model::AiSettings;
use crate::trf;

/// Lance l'analyse et rend les mots-clés proposés (valeur, remplaçant suggéré).
pub fn run(models: &crate::ia::Shared, text: &str, settings: &AiSettings) -> Result<Vec<Keyword>, String> {
    let found = models.find(settings, text).map_err(|e| trf!("analyse par IA impossible : {e}", e = e))?;
    let mut keywords = vec![];
    crate::ia::add_keywords(&found, text, &mut keywords, |_| false);
    Ok(keywords)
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
