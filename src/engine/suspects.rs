//! Éléments restés en clair qui ressemblent à un nom (hôte, compte, machine).
use super::validate::SYSTEM_ACCOUNTS;
use super::{ip, tokens};
use fancy_regex::Regex;
use std::collections::{HashMap, HashSet};
use std::ops::Range;
use std::sync::LazyLock;

pub struct Suspect {
    pub value: String,
    pub count: usize,
    /// Première ligne où l'élément apparaît.
    pub context: String,
    pub first: usize,
}

/// Nom annoncé par un mot : host=…, peer …, by …
static AFTER_LABEL: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r#"(?i)\b(?:peer|host(?:name)?|computer(?:name)?|machine(?:name)?|workstation(?:name)?|node|device(?:name)?|client(?:name)?|account(?:name)?|user(?:name)?|owner|src_?user|dst_?user|src_?host|dst_?host|target(?:user|host)?|login|sender|recipient|by)\b["']?\s*[=:]?\s*["']?(?P<v>[A-Za-z_][\w.$-]{2,63})"#).unwrap()
});
/// Suites de lettres, chiffres, points et tirets.
static RUN: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"[\w.-]+").unwrap());
static DIGIT: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"\d").unwrap());
/// Termes techniques courants, dates, tailles, empreintes.
static TECHNICAL: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(concat!(
        r"(?i)^(?:eth|ens|enp|eno|wlan|wlp|lo\d|br\d|bond|vlan|veth|docker|virbr|tun|tap|pts|tty|sd[a-z]\d|nvme|",
        r"x86|amd64|arm64|aarch64|i[3-6]86|utf|sha\d|md5|tls|ssl|http|ipv[46]|tcp|udp|icmp|v\d|kb\d|cve-|rfc\d|",
        r"iso\d|win\d|w32|w64|0x|ntlmv|smbv|dot1|ieee|aes\d|rsa\d|ecdsa|ed25519|h\d{3}|mp\d|pid\d)",
        r"|^\d{4}-\d{2}-\d{2}|^\d+(?:[.-]\d+)*[a-z]{0,3}$|^\d+[a-z]{1,2}$|^[0-9a-f]{12,}$"
    ))
    .unwrap()
});
const COMMON: &[&str] = &[
    "the", "and", "for", "from", "with", "not", "none", "null", "unknown", "true", "false", "yes", "any", "all", "name",
    "localhost", "is", "was", "has", "had", "are", "invalid", "user", "host", "client", "server", "device", "account",
    "login", "failed", "accepted", "password", "publickey", "session", "port", "process", "service", "system", "local",
];

/// Mélanges de lettres et de chiffres, de 4 à 64 caractères. Équivaut au motif
/// `(?<![\w.@/\\:-])(?=[\w.-]*[A-Za-z])(?=[\w.-]*\d)[A-Za-z0-9][\w.-]{2,62}[A-Za-z0-9](?![\w@:-])`,
/// dont les regards en avant et en arrière coûtaient un essai à chaque caractère.
fn mixed(text: &str) -> impl Iterator<Item = Range<usize>> + '_ {
    RUN.find_iter(text).flatten().filter_map(move |m| {
        let run = m.as_str();
        // Seul le début d'une suite convient : ailleurs, le caractère précédent en fait partie.
        if text[..m.start()].ends_with(['@', '/', '\\', ':'])
            || !run.starts_with(|c: char| c.is_ascii_alphanumeric())
            || !run.bytes().any(|b| b.is_ascii_alphabetic())
            || !(run.bytes().any(|b| b.is_ascii_digit()) || DIGIT.is_match(run).unwrap_or(false))
        {
            return None;
        }
        // Fin la plus lointaine : sur une lettre ou un chiffre, suivie d'un point ou de la
        // fin de la suite (hors « @ » et « : »).
        let closed = !text[m.end()..].starts_with(['@', ':']);
        let mut chars = run.char_indices().peekable();
        let (mut n, mut end) = (0, None);
        while let Some((i, c)) = chars.next() {
            n += 1;
            if n > 64 {
                break;
            }
            let next_ok = chars.peek().map_or(closed, |(_, d)| *d == '.');
            if n >= 4 && c.is_ascii_alphanumeric() && next_ok {
                end = Some(i + 1);
            }
        }
        end.map(|e| m.start()..m.start() + e)
    })
}

/// Taille d'un bloc cherché dans son propre fil.
const BLOCK: usize = 64 * 1024;

/// Fin du premier bloc d'au moins `size` octets qu'on peut détacher : après une ligne
/// qu'aucune annonce (« host = ») ne peut enjamber, car elle ne finit ni par une lettre,
/// ni par un guillemet, ni par « = » ou « : ».
fn cut(text: &str, size: usize) -> usize {
    let mut at = size;
    while let Some(i) = text.as_bytes().get(at..).and_then(|b| b.iter().position(|c| *c == b'\n')) {
        let end = at + i + 1;
        let last = text[..end].trim_end().chars().next_back();
        if !last.is_none_or(|c| c.is_alphabetic() || "\"'=:".contains(c)) {
            return end;
        }
        at = end;
    }
    text.len()
}

/// Noms annoncés par un mot, cherchés de front bloc par bloc dans un grand texte.
fn labelled(text: &str, size: usize) -> Vec<Range<usize>> {
    let search = |from: usize, part: &str| {
        let found = AFTER_LABEL.captures_iter(part).flatten().filter_map(|c| c.name("v").map(|m| from + m.start()..from + m.end()));
        found.collect::<Vec<_>>()
    };
    if text.len() <= size {
        return search(0, text);
    }
    // Pas plus de blocs que de processeurs.
    let size = size.max(text.len() / std::thread::available_parallelism().map_or(4, usize::from));
    std::thread::scope(|s| {
        let mut from = 0;
        let mut threads = vec![];
        while from < text.len() {
            let part = &text[from..from + cut(&text[from..], size)];
            threads.push(s.spawn(move || search(from, part)));
            from += part.len();
        }
        threads.into_iter().flat_map(|t| t.join().expect("recherche")).collect()
    })
}

/// Positions des éléments suspects, triées, hors intervalles déjà traités.
pub fn ranges(text: &str, taken: &[Range<usize>], skip: &HashSet<String>) -> Vec<Range<usize>> {
    let mut taken = taken.to_vec();
    taken.sort_by_key(|r| r.start);
    let after = labelled(text, BLOCK).into_iter();
    let mut out: Vec<Range<usize>> = Vec::new();
    for r in after.chain(mixed(text)) {
        // Ponctuation finale d'une phrase ; le premier caractère n'est jamais un point.
        let v = text[r.clone()].trim_end_matches(['.', '-']);
        let r = r.start..r.start + v.len();
        let low = v.to_lowercase();
        if v.len() < 3
            || tokens::overlaps(&taken, &r)
            || skip.contains(&low)
            || COMMON.contains(&low.as_str())
            || SYSTEM_ACCOUNTS.contains(&low.as_str())
            || TECHNICAL.is_match(v).unwrap_or(true)
            || ip::find_all(v).first().is_some_and(|m| m.start == 0)
        {
            continue;
        }
        out.push(r);
    }
    out.sort_by_key(|r| (r.start, std::cmp::Reverse(r.end)));
    out.dedup_by(|b, a| b.start < a.end);
    out
}

pub fn find(text: &str, taken: &[Range<usize>], skip: &HashSet<String>) -> Vec<Suspect> {
    let mut by_value: HashMap<&str, (usize, usize)> = HashMap::new();
    for r in ranges(text, taken, skip) {
        by_value.entry(&text[r.clone()]).or_insert((0, r.start)).0 += 1;
    }
    let mut out: Vec<Suspect> = by_value
        .into_iter()
        .map(|(v, (count, first))| {
            let ls = text[..first].rfind('\n').map_or(0, |i| i + 1);
            let line = text[ls..].lines().next().unwrap_or("");
            let context = line.split_whitespace().collect::<Vec<_>>().join(" ").chars().take(160).collect();
            Suspect { value: v.into(), count, context, first }
        })
        .collect();
    out.sort_by(|a, b| b.count.cmp(&a.count).then_with(|| a.first.cmp(&b.first)));
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn blocks_find_the_same_names_as_one_pass() {
        let lines = ["peer zeus up 1", "host =", "  box42x", "user:", "marie", "by", "\"node\": \"fw01\"", "device", "12.", "", "owner='", "bob) "];
        let text: String = (0..4000).map(|i| format!("{}\n", lines[(i * 7 + i / 13) % lines.len()])).collect();
        let whole = labelled(&text, text.len());
        assert!(whole.len() > 500);
        for size in [1, 17, 200, 5000] {
            assert_eq!(labelled(&text, size), whole, "{size}");
        }
    }

    /// Le parcours à la main doit rendre exactement ce que rendait le motif qu'il remplace.
    #[test]
    fn mixed_matches_like_the_pattern_it_replaces() {
        let old = Regex::new(r"(?<![\w.@/\\:-])(?=[\w.-]*[A-Za-z])(?=[\w.-]*\d)[A-Za-z0-9][\w.-]{2,62}[A-Za-z0-9](?![\w@:-])").unwrap();
        let parts = ["a", "B", "x", "1", "7", ".", ".", "-", "_", " ", " ", "@", "/", "\\", ":", "é", "٣", "²", "\u{301}", "‿", ",", "\n", "abcdefghijklmnopqrstuvwxyz0123456789"];
        let mut seed = 7u64;
        let mut rnd = |n: usize| {
            seed ^= seed << 13;
            seed ^= seed >> 7;
            seed ^= seed << 17;
            (seed % n as u64) as usize
        };
        let mut found = 0;
        for _ in 0..20_000 {
            let text: String = (0..1 + rnd(30)).map(|_| parts[rnd(parts.len())]).collect();
            let expected: Vec<_> = old.find_iter(&text).flatten().map(|m| m.range()).collect();
            assert_eq!(mixed(&text).collect::<Vec<_>>(), expected, "{text:?}");
            found += expected.len();
        }
        assert!(found > 1000, "{found}");
    }
}
