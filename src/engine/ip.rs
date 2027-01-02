//! IPv4 : jetons qui disent la sorte d'adresse (publique, privée) et, pour une adresse privée,
//! son réseau /24.
use super::Options;
use crate::lang::{tr, variants};
use regex::Regex;
use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, BTreeSet, HashMap};
use std::net::Ipv4Addr;
use std::ops::Range;
use std::sync::LazyLock;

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

impl Bi {
    fn insert(&mut self, key: &str, code: &str) {
        self.fwd.insert(key.to_owned(), code.to_owned());
        self.rev.insert(code.to_owned(), key.to_owned());
    }
}

/// Adresse <-> jeton : « ip_publique_1 », « ip_privee_subnet_1_20 », « ip_speciale_1 ».
///
/// Un jeton est retenu par son code, sans son nom, qui dépend de la langue : « p1 », « 1_20 »
/// et « s1 ».
#[derive(Clone, Debug, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct IpMap {
    /// Remplaçants des versions d'avant les jetons (a.b.c -> x.y.z), pour restaurer seulement.
    prefixes: Bi,
    /// De même, a.b.c.d -> w.x.y.z.
    hosts: Bi,
    /// Réseau /24 -> son numéro. « a.b.c » : dernier octet gardé ; « a.b.c/ » : hôtes
    /// numérotés. Deux numéros distincts, sinon « 1_5 » aurait deux sens.
    nets: Bi,
    /// Adresse -> code, sauf celles dont le dernier octet est gardé.
    addrs: Bi,
    /// Dernier numéro donné, par sorte.
    counters: BTreeMap<String, u32>,
    /// Codes lus dans un texte sans qu'on sache ce qu'ils remplacent : à ne pas attribuer.
    reserved: BTreeSet<String>,
}

fn prefix_of(ip: &str) -> (&str, &str) {
    ip.rsplit_once('.').unwrap_or((ip, ""))
}

fn name(code: &str) -> String {
    match (code.strip_prefix('p'), code.strip_prefix('s')) {
        (Some(n), _) => format!("{}_{n}", tr("ip_publique")),
        (_, Some(n)) => format!("{}_{n}", tr("ip_speciale")),
        _ => format!("{}_{code}", tr("ip_privee_subnet")),
    }
}

/// Jetons d'adresse présents dans le texte, connus ou non, et leur code. Pas besoin qu'ils
/// soient isolés : « sauvegarde_10.0.0.5_8080 » garde ses voisins.
pub fn find_tokens(text: &str) -> Vec<(Range<usize>, String)> {
    static RX: LazyLock<Regex> = LazyLock::new(|| {
        let any = |v: Vec<&str>| v.into_iter().map(regex::escape).collect::<Vec<_>>().join("|");
        let (public, private, special) =
            (variants("ip_publique").collect(), variants("ip_privee_subnet").collect(), variants("ip_speciale").collect());
        Regex::new(&format!(
            r"(?:{})_(?P<p>[1-9]\d{{0,6}})|(?:{})_(?P<l>[1-9]\d{{0,6}}_(?:0|[1-9]\d{{0,6}}))|(?:{})_(?P<s>[1-9]\d{{0,6}})",
            any(public), any(private), any(special)
        ))
        .expect("motif valide")
    });
    let one = |c: regex::Captures| {
        let r = c.get(0)?.range();
        if text[r.end..].starts_with(|c: char| c.is_ascii_digit()) {
            return None;
        }
        let code = ["p", "s"].iter().find_map(|k| c.name(k).map(|m| format!("{k}{}", m.as_str())));
        Some((r, code.or_else(|| c.name("l").map(|m| m.as_str().to_owned()))?))
    };
    RX.captures_iter(text).filter_map(one).collect()
}

impl IpMap {
    pub fn is_empty(&self) -> bool {
        [&self.prefixes, &self.hosts, &self.nets, &self.addrs].iter().all(|t| t.fwd.is_empty())
    }

    /// (origine, remplaçant) ; les réseaux sont notés a.b.c.*
    pub fn entries(&self) -> Vec<(String, String)> {
        let nets = self.nets.fwd.iter().filter(|(a, _)| !a.ends_with('/')).map(|(a, n)| (format!("{a}.*"), name(&format!("{n}_*"))));
        let addrs = self.addrs.fwd.iter().map(|(a, c)| (a.clone(), name(c)));
        let old = self.prefixes.fwd.iter().map(|(a, b)| (format!("{a}.*"), format!("{b}.*")));
        nets.chain(addrs).chain(old).chain(self.hosts.fwd.iter().map(|(a, b)| (a.clone(), b.clone()))).collect()
    }

    /// Remplaçant, ou None si les options demandent de conserver cette adresse.
    pub fn map(&mut self, addr: &str, o: &Options) -> Option<String> {
        let ip: Ipv4Addr = addr.parse().ok()?;
        let n = u32::from(ip);
        if ip.is_broadcast() {
            return None;
        }
        let special = SPECIAL.iter().any(|r| contains(*r, n));
        let local = LOCAL.iter().any(|r| contains(*r, n));
        let wanted = match (special, local) {
            (true, _) => o.ip_special,
            (_, true) => o.ip_private,
            _ => o.ip_public,
        };
        if !wanted {
            return None;
        }
        let (prefix, last) = prefix_of(addr);
        if local && !special && o.ip_keep_host {
            return Some(name(&format!("{}_{last}", self.net(prefix))));
        }
        if let Some(code) = self.addrs.fwd.get(addr) {
            return Some(name(code));
        }
        let kind = match (special, local) {
            (true, _) => "s".to_owned(),
            (_, true) => self.net(&format!("{prefix}/")) + "_",
            _ => "p".to_owned(),
        };
        let code = self.next(&kind);
        self.addrs.insert(addr, &code);
        Some(name(&code))
    }

    /// Numéro d'un réseau, attribué au besoin.
    fn net(&mut self, key: &str) -> String {
        if let Some(n) = self.nets.fwd.get(key) {
            return n.clone();
        }
        let n = self.next("");
        self.nets.insert(key, &n);
        n
    }

    /// Premier code libre de cette sorte.
    fn next(&mut self, kind: &str) -> String {
        let n = self.counters.entry(kind.to_owned()).or_default();
        loop {
            *n += 1;
            let code = format!("{kind}{n}");
            if !self.reserved.contains(&code) && !self.nets.rev.contains_key(&code) && !self.addrs.rev.contains_key(&code) {
                return code;
            }
        }
    }

    /// Adresse d'un jeton, d'après son code.
    pub fn original(&self, code: &str) -> Option<String> {
        if let Some(a) = self.addrs.rev.get(code) {
            return Some(a.clone());
        }
        let (net, last) = code.split_once('_')?;
        let prefix = self.nets.rev.get(net).filter(|p| !p.ends_with('/'))?;
        last.parse::<u8>().ok().map(|_| format!("{prefix}.{last}"))
    }

    /// Adresse remplacée par une version d'avant les jetons.
    pub fn old_original(&self, addr: &str) -> Option<String> {
        if let Some(o) = self.hosts.rev.get(addr) {
            return Some(o.clone());
        }
        let (prefix, last) = prefix_of(addr);
        self.prefixes.rev.get(prefix).map(|p| format!("{p}.{last}"))
    }

    /// Retient qu'un jeton inconnu est employé dans un texte. Réseau inconnu : tout entier.
    pub fn reserve(&mut self, code: &str) {
        if self.original(code).is_some() {
            return;
        }
        let code = match code.split_once('_') {
            Some((net, _)) if !self.nets.rev.contains_key(net) => net,
            _ => code,
        };
        self.reserved.insert(code.to_owned());
    }

    /// Reprend les correspondances d'une autre table dont l'adresse (ou le réseau) est voulue,
    /// et n'attribuera aucun jeton déjà pris là-bas.
    pub fn adopt(&mut self, other: &Self, wanted: &dyn Fn(&str) -> bool) {
        for (k, n) in &other.counters {
            let mine = self.counters.entry(k.clone()).or_default();
            *mine = (*mine).max(*n);
        }
        for (key, n) in other.nets.fwd.iter().filter(|(k, _)| wanted(k.trim_end_matches('/'))) {
            if !self.nets.fwd.contains_key(key) && !self.nets.rev.contains_key(n) {
                self.reserved.remove(n);
                self.nets.insert(key, n);
            }
        }
        for (addr, code) in other.addrs.fwd.iter().filter(|(a, _)| wanted(a)) {
            // Un code privé n'a de sens qu'avec le même numéro de réseau.
            let same_net = code.split_once('_').is_none_or(|(n, _)| self.nets.rev.get(n) == other.nets.rev.get(n));
            if same_net && !self.addrs.fwd.contains_key(addr) && !self.addrs.rev.contains_key(code) {
                self.reserved.remove(code);
                self.addrs.insert(addr, code);
            }
        }
        for code in &other.reserved {
            if !self.nets.rev.contains_key(code) && !self.addrs.rev.contains_key(code) {
                self.reserved.insert(code.clone());
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Les correspondances enregistrées par une version d'avant les jetons restaurent encore.
    #[test]
    fn old_mappings_still_restore() {
        let m: IpMap = serde_json::from_str(r#"{ "prefixes": { "10.1.2": "10.77.8" }, "hosts": { "8.8.8.8": "91.2.3.4" } }"#).unwrap();
        assert_eq!(m.old_original("10.77.8.9").as_deref(), Some("10.1.2.9"));
        assert_eq!(m.old_original("91.2.3.4").as_deref(), Some("8.8.8.8"));
        assert!(!m.is_empty());
    }
}
