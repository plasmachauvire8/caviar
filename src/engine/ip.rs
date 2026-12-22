//! IPv4 : remplacement cohérent, dans la même plage (privée reste privée).
use super::Options;
use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, HashMap, HashSet};
use std::net::Ipv4Addr;
use std::ops::Range;

/// (réseau, longueur du préfixe)
type Net = (u32, u32);
const fn net(a: u8, b: u8, c: u8, d: u8, len: u32) -> Net {
    (u32::from_be_bytes([a, b, c, d]), len)
}
const LOCAL: [Net; 5] =
    [net(10, 0, 0, 0, 8), net(172, 16, 0, 0, 12), net(192, 168, 0, 0, 16), net(100, 64, 0, 0, 10), net(169, 254, 0, 0, 16)];
const SPECIAL: [Net; 4] = [net(127, 0, 0, 0, 8), net(224, 0, 0, 0, 4), net(240, 0, 0, 0, 4), net(0, 0, 0, 0, 8)];

fn contains((base, len): Net, ip: u32) -> bool {
    (ip ^ base) >> (32 - len) == 0
}

/// Cherche les a.b.c.d, avec port éventuel accolé (a.b.c.d.PORT, hors de l'intervalle rendu).
/// Une suite plus longue de nombres pointés (numéro de version, OID) est ignorée.
pub fn find_all(text: &str) -> Vec<Range<usize>> {
    let b = text.as_bytes();
    let mut out = Vec::new();
    let mut i = 0;
    while i < b.len() {
        if !b[i].is_ascii_digit() {
            i += 1;
            continue;
        }
        // Suite maximale « nombre(.nombre)* »
        let start = i;
        let mut parts: Vec<Range<usize>> = Vec::with_capacity(5);
        loop {
            let s = i;
            while i < b.len() && b[i].is_ascii_digit() {
                i += 1;
            }
            parts.push(s..i);
            if i + 1 < b.len() && b[i] == b'.' && b[i + 1].is_ascii_digit() {
                i += 1;
            } else {
                break;
            }
        }
        if start > 0 && b[start - 1] == b'.' {
            continue;
        }
        let octet = |r: &Range<usize>| {
            r.len() <= 3 && !(r.len() > 1 && b[r.start] == b'0') && text[r.clone()].parse::<u16>().is_ok_and(|n| n < 256)
        };
        let port = |r: &Range<usize>| {
            r.len() <= 5 && b[r.start] != b'0' && text[r.clone()].parse::<u32>().is_ok_and(|n| n < 65536)
        };
        let ok = match parts.len() {
            4 => true,
            5 => port(&parts[4]),
            _ => false,
        };
        if ok && parts[..4].iter().all(octet) {
            out.push(start..parts[3].end);
        }
    }
    out
}

/// Table bijective : clé d'origine <-> clé de remplacement.
#[derive(Clone, Debug, Default, Serialize, Deserialize)]
#[serde(from = "BTreeMap<String, String>", into = "BTreeMap<String, String>")]
struct Bi {
    fwd: BTreeMap<String, String>,
    rev: HashMap<String, String>,
}
impl From<BTreeMap<String, String>> for Bi {
    fn from(fwd: BTreeMap<String, String>) -> Self {
        let rev = fwd.iter().map(|(k, v)| (v.clone(), k.clone())).collect();
        Self { fwd, rev }
    }
}
impl From<Bi> for BTreeMap<String, String> {
    fn from(b: Bi) -> Self {
        b.fwd
    }
}

#[derive(Clone, Debug, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct IpMap {
    /// a.b.c -> x.y.z (dernier octet conservé)
    prefixes: Bi,
    /// a.b.c.d -> w.x.y.z
    hosts: Bi,
}

fn random_u32() -> u32 {
    getrandom::u32().expect("générateur aléatoire du système indisponible")
}

fn random_in(range: Option<Net>) -> u32 {
    if let Some((base, len)) = range {
        return base | (random_u32() >> len);
    }
    loop {
        let n = random_u32();
        let ip = Ipv4Addr::from(n);
        let [a, b, c, _] = ip.octets();
        // Publique et routable : hors plages locales, spéciales, documentation et tests.
        let reserved = LOCAL.iter().chain(&SPECIAL).any(|r| contains(*r, n))
            || ip.is_documentation()
            || (a == 198 && b & 0xfe == 18)
            || (a == 192 && b == 0 && c == 0)
            || (a == 192 && b == 88 && c == 99);
        if !reserved {
            return n;
        }
    }
}

fn prefix_of(ip: &str) -> (&str, &str) {
    ip.rsplit_once('.').unwrap_or((ip, ""))
}

impl IpMap {
    pub fn is_empty(&self) -> bool {
        self.prefixes.fwd.is_empty() && self.hosts.fwd.is_empty()
    }

    /// (origine, remplaçant) ; les préfixes sont notés a.b.c.*
    pub fn entries(&self) -> Vec<(String, String)> {
        let p = self.prefixes.fwd.iter().map(|(a, b)| (format!("{a}.*"), format!("{b}.*")));
        p.chain(self.hosts.fwd.iter().map(|(a, b)| (a.clone(), b.clone()))).collect()
    }

    /// Remplaçant, ou None si les options demandent de conserver cette adresse.
    pub fn map(&mut self, addr: &str, o: &Options) -> Option<String> {
        let ip: Ipv4Addr = addr.parse().ok()?;
        let n = u32::from(ip);
        if ip.is_broadcast() {
            return None;
        }
        let special = SPECIAL.iter().copied().find(|r| contains(*r, n));
        let local = LOCAL.iter().copied().find(|r| contains(*r, n));
        let wanted = match (special, local) {
            (Some(_), _) => o.ip_special,
            (_, Some(_)) => o.ip_private,
            _ => o.ip_public,
        };
        if !wanted {
            return None;
        }
        let range = special.or(local);
        let (prefix, last) = prefix_of(addr);
        let (table, key) = if o.ip_keep_host { (&mut self.prefixes, prefix) } else { (&mut self.hosts, addr) };
        if !table.fwd.contains_key(key) {
            // Aucun réseau /24 d'origine connu, celui-ci compris : un remplaçant dans le même
            // réseau que l'original le laisserait deviner, ou serait l'original lui-même.
            let mut origins: HashSet<&str> = table.fwd.keys().map(|k| if o.ip_keep_host { k.as_str() } else { prefix_of(k).0 }).collect();
            origins.insert(prefix);
            let new = fresh(table, range, o.ip_keep_host, &origins)?;
            table.fwd.insert(key.to_owned(), new.clone());
            table.rev.insert(new, key.to_owned());
        }
        let v = &table.fwd[key];
        Some(if o.ip_keep_host { format!("{v}.{last}") } else { v.clone() })
    }

    pub fn original(&self, addr: &str) -> Option<String> {
        if let Some(o) = self.hosts.rev.get(addr) {
            return Some(o.clone());
        }
        let (prefix, last) = prefix_of(addr);
        self.prefixes.rev.get(prefix).map(|p| format!("{p}.{last}"))
    }
}

/// Valeur jamais utilisée, ni comme remplaçant ni comme adresse d'origine connue, et hors
/// des réseaux /24 d'origine (`origins`, notés a.b.c).
fn fresh(t: &Bi, range: Option<Net>, as_prefix: bool, origins: &HashSet<&str>) -> Option<String> {
    for _ in 0..20_000 {
        let ip = Ipv4Addr::from(random_in(range)).to_string();
        if origins.contains(prefix_of(&ip).0) {
            continue;
        }
        let v = if as_prefix { prefix_of(&ip).0.to_owned() } else { ip };
        if !t.rev.contains_key(&v) && !t.fwd.contains_key(&v) {
            return Some(v);
        }
    }
    // Plage pleine (192.168.0.0/16 n'a que 256 réseaux) : une autre plage plutôt qu'un
    // doublon, qui rendrait la restauration fausse.
    match range {
        Some(r) if r != LOCAL[0] => fresh(t, Some(LOCAL[0]), as_prefix, origins),
        Some(_) => fresh(t, None, as_prefix, origins),
        None => None,
    }
}

#[cfg(test)]
mod network_tests {
    use super::*;

    /// Le remplaçant d'une adresse n'est jamais dans un réseau /24 d'origine : ni le sien,
    /// ni celui d'une autre adresse déjà vue. 192.168.0.0/16 n'a que 256 réseaux : sans
    /// cette règle, un tirage sur 256 retombait dans 192.168.1.x.
    #[test]
    fn replacements_leave_the_original_networks() {
        for keep_host in [false, true] {
            let o = Options { ip_keep_host: keep_host, ..Default::default() };
            for _ in 0..3000 {
                let mut m = IpMap::default();
                let mut seen: Vec<&str> = vec![];
                for addr in ["192.168.1.10", "192.168.1.20", "192.168.2.5", "10.0.0.1"] {
                    seen.push(prefix_of(addr).0);
                    let new = m.map(addr, &o).unwrap();
                    for net in &seen {
                        assert!(!new.starts_with(&format!("{net}.")), "{addr} -> {new} (keep_host {keep_host})");
                    }
                    assert_eq!(m.original(&new).as_deref(), Some(addr));
                }
            }
        }
    }
}
