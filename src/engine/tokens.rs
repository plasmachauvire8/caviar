//! Valeur détectée <-> jeton numéroté (SRV_01, USER_02…).
use super::{detectors, is_word};
use crate::lang::variants;
use regex::Regex;
use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, BTreeSet, HashMap};
use std::ops::Range;
use std::sync::LazyLock;

#[derive(Clone, Debug, Default, Serialize, Deserialize)]
#[serde(from = "Stored", into = "Stored")]
pub struct TokenMap {
    fwd: BTreeMap<String, String>,
    rev: HashMap<String, String>,
    counters: BTreeMap<String, u32>,
    /// Jetons indexés par leurs trois premiers octets, les plus longs d'abord.
    index: HashMap<[u8; 3], Vec<String>>,
    /// Jetons lus dans un texte sans qu'on sache ce qu'ils remplacent : à ne pas attribuer.
    reserved: BTreeSet<String>,
}

#[derive(Serialize, Deserialize, Default)]
#[serde(default)]
struct Stored {
    values: BTreeMap<String, String>,
    counters: BTreeMap<String, u32>,
    reserved: BTreeSet<String>,
}
impl From<Stored> for TokenMap {
    fn from(s: Stored) -> Self {
        let mut t = TokenMap { counters: s.counters, reserved: s.reserved, ..Default::default() };
        for (v, tok) in s.values {
            t.insert(v, tok);
        }
        t
    }
}
impl From<TokenMap> for Stored {
    fn from(t: TokenMap) -> Self {
        Stored { values: t.fwd, counters: t.counters, reserved: t.reserved }
    }
}

/// `{n}` : numéro ; `{mac}` : numéro écrit en deux octets hexadécimaux.
/// Trois octets au moins, exigés par l'index.
fn render(template: &str, n: u32) -> String {
    let t = if template.contains("{mac}") {
        template.replace("{mac}", &format!("{:02x}:{:02x}", (n >> 8) & 0xff, n & 0xff))
    } else if template.contains("{n}") {
        template.replace("{n}", &format!("{n:02}"))
    } else {
        format!("{template}_{n:02}")
    };
    if t.len() < 3 { format!("JETON_{n:02}") } else { t }
}

fn key(s: &[u8]) -> Option<[u8; 3]> {
    s.get(..3)?.try_into().ok()
}

impl TokenMap {
    pub fn is_empty(&self) -> bool {
        self.fwd.is_empty()
    }
    pub fn entries(&self) -> impl Iterator<Item = (&String, &String)> {
        self.fwd.iter()
    }
    pub fn original(&self, token: &str) -> Option<&str> {
        self.rev.get(token).map(String::as_str)
    }

    fn insert(&mut self, value: String, token: String) {
        if let Some(k) = key(token.as_bytes()) {
            let v = self.index.entry(k).or_default();
            let at = v.partition_point(|t| t.len() >= token.len());
            v.insert(at, token.clone());
        }
        self.rev.insert(token.clone(), value.clone());
        self.fwd.insert(value, token);
    }

    pub fn assign(&mut self, template: &str, value: &str) -> String {
        if let Some(t) = self.fwd.get(value) {
            return t.clone();
        }
        let n = self.counters.entry(template.to_owned()).or_default();
        let token = loop {
            *n += 1;
            let t = render(template, *n);
            // Une valeur d'origine peut elle-même ressembler à un jeton.
            if !self.rev.contains_key(&t) && !self.reserved.contains(&t) && !self.fwd.contains_key(&t) && t != value {
                break t;
            }
        };
        self.insert(value.to_owned(), token.clone());
        token
    }

    /// Retient qu'un jeton inconnu est employé dans un texte.
    pub fn reserve(&mut self, token: &str) {
        if !self.rev.contains_key(token) {
            self.reserved.insert(token.to_owned());
        }
    }

    pub fn is_reserved(&self, token: &str) -> bool {
        self.reserved.contains(token)
    }

    /// Reprend les correspondances d'une autre table dont la valeur est voulue, et
    /// n'attribuera aucun jeton déjà pris là-bas.
    pub fn adopt(&mut self, other: &Self, wanted: &dyn Fn(&str) -> bool) {
        for (k, n) in &other.counters {
            let mine = self.counters.entry(k.clone()).or_default();
            *mine = (*mine).max(*n);
        }
        for (value, token) in other.fwd.iter().filter(|(v, _)| wanted(v)) {
            if !self.fwd.contains_key(value) && !self.rev.contains_key(token) {
                self.reserved.remove(token);
                self.insert(value.clone(), token.clone());
            }
        }
        other.reserved.iter().for_each(|t| self.reserve(t));
    }

    /// Jetons connus présents dans le texte, isolés (SRV_1 n'est pas trouvé dans SRV_10).
    pub fn find_all(&self, text: &str) -> Vec<Range<usize>> {
        let mut out = Vec::new();
        if self.index.is_empty() {
            return out;
        }
        let b = text.as_bytes();
        let mut i = 0;
        while i + 3 <= b.len() {
            let hit = key(&b[i..]).and_then(|k| self.index.get(&k)).and_then(|c| {
                c.iter().find(|t| {
                    b[i..].starts_with(t.as_bytes())
                        && !text[..i].chars().next_back().is_some_and(is_word)
                        && !text[i + t.len()..].chars().next().is_some_and(is_word)
                })
            });
            match hit {
                Some(t) => {
                    out.push(i..i + t.len());
                    i += t.len();
                }
                None => i += 1,
            }
        }
        out
    }
}

/// Ce qui a la forme d'un jeton de Caviar, même s'il vient d'une autre session. Seulement les
/// modèles d'origine : un modèle choisi par l'utilisateur (« EMP{n} ») peut ressembler à ses
/// vraies valeurs.
pub fn find_shapes(text: &str) -> Vec<Range<usize>> {
    static RX: LazyLock<Regex> = LazyLock::new(|| {
        let ai = crate::ia::TOKENS.iter().flat_map(|t| variants(t)).map(str::to_owned);
        let all: BTreeSet<String> =
            detectors::builtin().into_iter().map(|d| d.token).chain(ai).chain(variants("NOM_{n}").map(str::to_owned)).collect();
        let one = |t: &String| {
            regex::escape(t)
                .replace(r"\{n\}", r"(?:[1-9]\d{2,5}|\d{2})")
                .replace(r"\{mac\}", "[0-9a-f]{2}:[0-9a-f]{2}")
        };
        Regex::new(&all.iter().map(one).collect::<Vec<_>>().join("|")).expect("motif valide")
    });
    let isolated = |r: &Range<usize>| {
        let after = &text[r.end..];
        // « domain01.example.com » est un vrai nom de domaine possible.
        let longer = text[r.clone()].ends_with(".example") && after.strip_prefix('.').is_some_and(|a| a.starts_with(is_word));
        !longer && !text[..r.start].ends_with(is_word) && !after.starts_with(is_word)
    };
    RX.find_iter(text).map(|m| m.range()).filter(isolated).collect()
}

/// Trie et fusionne les intervalles qui se chevauchent.
pub fn merged(mut ranges: Vec<Range<usize>>) -> Vec<Range<usize>> {
    ranges.sort_by_key(|r| r.start);
    let mut out: Vec<Range<usize>> = Vec::with_capacity(ranges.len());
    for r in ranges {
        match out.last_mut() {
            Some(l) if r.start < l.end => l.end = l.end.max(r.end),
            _ => out.push(r),
        }
    }
    out
}

/// Intervalle de `sorted` qui contient `r`.
pub fn around<'a>(sorted: &'a [Range<usize>], r: &Range<usize>) -> Option<&'a Range<usize>> {
    sorted.get(sorted.partition_point(|s| s.end <= r.start)).filter(|s| s.start <= r.start && s.end >= r.end)
}

/// Une détection ne trouve-t-elle que des jetons ? Oui aussi avec ce qu'on ajoute autour d'un
/// hôte : « https:// » devant, un port ou un chemin derrière. Mais « jean@domain01.example » ou
/// « SRV_01.acme.local » portent une vraie valeur à côté du jeton.
pub fn only_tokens(text: &str, sorted: &[Range<usize>], r: &Range<usize>) -> bool {
    let i = sorted.partition_point(|s| s.end <= r.start);
    let n = sorted[i..].iter().take_while(|s| s.start < r.end).count();
    let [first, ..] = &sorted[i..i + n] else { return false };
    let plain = |s: &str| !s.contains(char::is_alphanumeric);
    let before = &text[r.start..first.start.max(r.start)];
    let after = &text[sorted[i + n - 1].end.min(r.end)..r.end];
    let scheme = before.strip_suffix("://").is_some_and(|s| s.chars().all(char::is_alphanumeric));
    (scheme || plain(before)) && (plain(after) || after.starts_with(['/', ':', '?', '#']))
}

/// `sorted` : intervalles disjoints triés.
pub fn overlaps(sorted: &[Range<usize>], r: &Range<usize>) -> bool {
    let i = sorted.partition_point(|s| s.end <= r.start);
    sorted.get(i).is_some_and(|s| s.start < r.end)
}
