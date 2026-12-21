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
/// Mélange de lettres et de chiffres.
static MIXED: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r"(?<![\w.@/\\:-])(?=[\w.-]*[A-Za-z])(?=[\w.-]*\d)[A-Za-z0-9][\w.-]{2,62}[A-Za-z0-9](?![\w@:-])").unwrap()
});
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

/// Positions des éléments suspects, triées, hors intervalles déjà traités.
pub fn ranges(text: &str, taken: &[Range<usize>], skip: &HashSet<String>) -> Vec<Range<usize>> {
    let mut taken = taken.to_vec();
    taken.sort_by_key(|r| r.start);
    let after = AFTER_LABEL.captures_iter(text).flatten().filter_map(|c| c.name("v").map(|m| m.range()));
    let mixed = MIXED.find_iter(text).flatten().map(|m| m.range());
    let mut out: Vec<Range<usize>> = Vec::new();
    for r in after.chain(mixed) {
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
