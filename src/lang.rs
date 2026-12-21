//! Langues de l'interface. Le texte français du code sert de clé : `tr("Copier")`.
//! Chaque autre langue est un fichier `lang/<code>.json`, intégré à la compilation ; un
//! dossier `lang` à côté de l'exécutable peut en ajouter ou en corriger sans recompiler.
use std::collections::HashMap;
use std::fmt::Display;
use std::sync::{LazyLock, RwLock};
use windows_sys::Win32::Globalization::{GetUserDefaultUILanguage, LCIDToLocaleName};

include!(concat!(env!("OUT_DIR"), "/langs.rs"));

pub struct Lang {
    pub code: String,
    /// Nom dans la langue elle-même (clé `_name`).
    pub name: String,
    /// « 0 éléments » plutôt que « 0 élément » (clé `_zero` : `plural` ou `singular`).
    zero_is_plural: bool,
    texts: HashMap<String, String>,
}

impl Lang {
    pub fn parse(code: &str, json: &str) -> Result<Self, String> {
        let json = json.trim_start_matches('\u{feff}');
        let mut texts: HashMap<String, String> = serde_json::from_str(json).map_err(|e| format!("{code}.json : {e}"))?;
        let name = texts.remove("_name").unwrap_or_else(|| code.to_owned());
        let zero_is_plural = texts.remove("_zero").as_deref() != Some("singular");
        texts.retain(|_, v| !v.is_empty()); // pas encore traduit
        Ok(Self { code: code.to_owned(), name, zero_is_plural, texts })
    }
    pub fn get(&self, key: &str) -> Option<&str> {
        self.texts.get(key).map(String::as_str)
    }
    pub fn keys(&self) -> impl Iterator<Item = &String> {
        self.texts.keys()
    }
}

/// Langues intégrées, puis celles du dossier `lang` voisin de l'exécutable.
static ALL: LazyLock<(Vec<Lang>, Vec<String>)> = LazyLock::new(|| {
    let mut list: Vec<Lang> = EMBEDDED.iter().map(|(c, j)| Lang::parse(c, j).expect("langue intégrée valide")).collect();
    let mut errors = vec![];
    let dir = std::env::current_exe().ok().and_then(|e| e.parent().map(|d| d.join("lang")));
    for p in dir.and_then(|d| std::fs::read_dir(d).ok()).into_iter().flatten().flatten().map(|f| f.path()) {
        if p.extension().is_none_or(|e| !e.eq_ignore_ascii_case("json")) {
            continue;
        }
        let code = p.file_stem().unwrap_or_default().to_string_lossy().to_lowercase();
        match std::fs::read_to_string(&p).map_err(|e| format!("{code}.json : {e}")).and_then(|j| Lang::parse(&code, &j)) {
            Ok(l) => {
                list.retain(|x| x.code != code);
                list.push(l);
            }
            Err(e) => errors.push(e),
        }
    }
    list.sort_by(|a, b| a.name.cmp(&b.name));
    (list, errors)
});

static CURRENT: RwLock<Option<&'static Lang>> = RwLock::new(None);

pub fn all() -> &'static [Lang] {
    &ALL.0
}
/// Fichiers de langue refusés, à signaler.
pub fn errors() -> &'static [String] {
    &ALL.1
}

fn find(code: &str) -> Option<&'static Lang> {
    all().iter().find(|l| l.code == code)
}

/// Langue de Windows si elle existe ici, sinon anglais.
fn system() -> Option<&'static Lang> {
    let mut b = [0u16; 85];
    let n = unsafe { LCIDToLocaleName(GetUserDefaultUILanguage().into(), b.as_mut_ptr(), b.len() as i32, 0) };
    let tag = String::from_utf16_lossy(&b[..(n - 1).max(0) as usize]).to_lowercase();
    find(&tag).or_else(|| find(tag.split('-').next()?)).or_else(|| find("en"))
}

/// Applique une langue par son code ; vide : celle de Windows. Vrai si elle change.
pub fn set(code: &str) -> bool {
    let new = if code.is_empty() { None } else { find(code) }.or_else(system);
    let mut cur = CURRENT.write().unwrap();
    let changed = cur.map(|l| &l.code) != new.map(|l| &l.code);
    *cur = new;
    changed
}

/// Traduction, à défaut l'anglais, à défaut le français.
pub fn tr(fr: &str) -> &str {
    let Some(l) = *CURRENT.read().unwrap() else { return fr };
    if l.code == "fr" {
        return l.get(fr).unwrap_or(fr);
    }
    l.get(fr).or_else(|| find("en")?.get(fr)).unwrap_or(fr)
}

/// Toutes les formes connues d'un texte, quelle que soit la langue active.
pub fn variants(fr: &'static str) -> impl Iterator<Item = &'static str> {
    std::iter::once(fr).chain(all().iter().filter_map(move |l| l.get(fr)))
}

pub fn count(n: usize, one: &str, many: &str) -> String {
    let zero_is_plural = CURRENT.read().unwrap().is_some_and(|l| l.zero_is_plural);
    let single = n == 1 || n == 0 && !zero_is_plural;
    format!("{n} {}", tr(if single { one } else { many }))
}

/// Remplit les `{nom}` d'un texte ; l'ordre est libre d'une langue à l'autre.
pub fn fill(text: &str, args: &[(&str, &dyn Display)]) -> String {
    let mut out = String::with_capacity(text.len() + 32);
    let mut rest = text;
    while let Some(i) = rest.find('{') {
        out.push_str(&rest[..i]);
        rest = &rest[i..];
        let arg = rest.find('}').and_then(|e| Some((e, args.iter().find(|a| a.0 == &rest[1..e])?.1)));
        match arg {
            Some((e, v)) => {
                out.push_str(&v.to_string());
                rest = &rest[e + 1..];
            }
            None => {
                out.push('{');
                rest = &rest[1..];
            }
        }
    }
    out + rest
}

/// `trf!("Enregistré : {path}", path = p.display())`
#[macro_export]
macro_rules! trf {
    ($fr:literal $(, $name:ident = $v:expr)* $(,)?) => {
        $crate::lang::fill($crate::lang::tr($fr), &[$((stringify!($name), &$v as &dyn std::fmt::Display)),*])
    };
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn fills_named_parts_once() {
        assert_eq!(fill("{b} puis {a}, {inconnu} {", &[("a", &"{b}"), ("b", &2)]), "2 puis {b}, {inconnu} {");
    }

    #[test]
    fn partial_file_falls_back() {
        let l = Lang::parse("xx", "\u{feff}{\"_name\":\"Test\",\"Copier\":\"Kopi\",\"Ouvrir\":\"\"}").unwrap();
        assert_eq!((l.name.as_str(), l.get("Copier"), l.get("Ouvrir")), ("Test", Some("Kopi"), None));
        assert!(Lang::parse("xx", "{").is_err());
    }
}
