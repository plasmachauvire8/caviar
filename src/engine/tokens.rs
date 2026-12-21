//! Valeur détectée <-> jeton numéroté (SRV_01, USER_02…).
use super::is_word;
use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, HashMap};
use std::ops::Range;

#[derive(Clone, Debug, Default, Serialize, Deserialize)]
#[serde(from = "Stored", into = "Stored")]
pub struct TokenMap {
    fwd: BTreeMap<String, String>,
    rev: HashMap<String, String>,
    counters: BTreeMap<String, u32>,
    /// Jetons indexés par leurs trois premiers octets, les plus longs d'abord.
    index: HashMap<[u8; 3], Vec<String>>,
}

#[derive(Serialize, Deserialize, Default)]
#[serde(default)]
struct Stored {
    values: BTreeMap<String, String>,
    counters: BTreeMap<String, u32>,
}
impl From<Stored> for TokenMap {
    fn from(s: Stored) -> Self {
        let mut t = TokenMap { counters: s.counters, ..Default::default() };
        for (v, tok) in s.values {
            t.insert(v, tok);
        }
        t
    }
}
impl From<TokenMap> for Stored {
    fn from(t: TokenMap) -> Self {
        Stored { values: t.fwd, counters: t.counters }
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
            if !self.rev.contains_key(&t) && !self.fwd.contains_key(&t) && t != value {
                break t;
            }
        };
        self.insert(value.to_owned(), token.clone());
        token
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

/// `sorted` : intervalles disjoints triés.
pub fn overlaps(sorted: &[Range<usize>], r: &Range<usize>) -> bool {
    let i = sorted.partition_point(|s| s.end <= r.start);
    sorted.get(i).is_some_and(|s| s.start < r.end)
}
