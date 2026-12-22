//! Contrôles complémentaires, pour écarter les faux positifs des motifs.
use std::net::Ipv6Addr;

#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub enum Check {
    #[default]
    None,
    Card,
    Iban,
    Rib,
    Nir,
    Account,
    Ipv6,
    Mac,
}

pub const SYSTEM_ACCOUNTS: &[&str] = &[
    "root", "nobody", "daemon", "bin", "sys", "system", "localsystem", "www-data", "sshd", "syslog", "mail", "news",
    "uucp", "operator", "games", "ftp", "postfix", "systemd", "public", "default", "all users", "default user",
    "defaultuser0",
];

impl Check {
    pub fn accepts(self, s: &str) -> bool {
        match self {
            Check::None => true,
            Check::Card => card(s),
            Check::Iban => iban(s),
            Check::Rib => rib(s),
            Check::Nir => nir(s),
            Check::Account => !SYSTEM_ACCOUNTS.contains(&s.to_lowercase().as_str()),
            Check::Ipv6 => s
                .split('%')
                .next()
                .and_then(|a| a.parse::<Ipv6Addr>().ok())
                .is_some_and(|a| !a.is_loopback() && !a.is_unspecified()),
            Check::Mac => {
                let h: String = s.chars().filter(char::is_ascii_hexdigit).map(|c| c.to_ascii_lowercase()).collect();
                h.len() == 12 && h != "000000000000" && h != "ffffffffffff"
            }
        }
    }
}

/// Algorithme de Luhn.
fn card(s: &str) -> bool {
    let d: Vec<u32> = s.chars().filter_map(|c| c.to_digit(10)).collect();
    if !(13..=19).contains(&d.len()) || d.iter().all(|x| *x == d[0]) {
        return false;
    }
    let sum: u32 = d
        .iter()
        .rev()
        .enumerate()
        .map(|(i, &n)| if i % 2 == 0 { n } else if n > 4 { n * 2 - 9 } else { n * 2 })
        .sum();
    sum.is_multiple_of(10)
}

fn compact(s: &str) -> Vec<u8> {
    s.bytes().filter(|b| *b != b' ').map(|b| b.to_ascii_uppercase()).collect()
}

fn iban(s: &str) -> bool {
    let c = compact(s);
    if !(15..=34).contains(&c.len()) || !c.iter().all(u8::is_ascii_alphanumeric) {
        return false;
    }
    let rem = c[4..].iter().chain(&c[..4]).fold(0u32, |r, b| match b {
        b'0'..=b'9' => (r * 10 + u32::from(b - b'0')) % 97,
        _ => (r * 100 + u32::from(b - b'A') + 10) % 97,
    });
    rem == 1
}

/// Numéro de sécurité sociale français : clé = 97 - (13 premiers chiffres) mod 97. Les
/// départements corses 2A et 2B y comptent pour 19 et 18.
fn nir(s: &str) -> bool {
    let c = String::from_utf8(compact(s)).unwrap_or_default().replacen("2A", "19", 1).replacen("2B", "18", 1);
    match (c.len() == 15).then(|| c.parse::<u64>()) {
        Some(Ok(n)) => 97 - (n / 100) % 97 == n % 100,
        _ => false,
    }
}

/// RIB français : clé = 97 - (89 banque + 15 guichet + 3 compte) mod 97.
fn rib(s: &str) -> bool {
    let c = compact(s);
    if c.len() != 23 || !c.iter().all(u8::is_ascii_alphanumeric) {
        return false;
    }
    let num = |r: &[u8]| {
        r.iter().fold(0u64, |n, b| {
            let d = match b {
                b'0'..=b'9' => b - b'0',
                b'A'..=b'I' => b - b'A' + 1,
                b'J'..=b'R' => b - b'J' + 1,
                _ => b - b'S' + 2,
            };
            n * 10 + u64::from(d)
        })
    };
    97 - (89 * num(&c[..5]) + 15 * num(&c[5..10]) + 3 * num(&c[10..21])) % 97 == num(&c[21..])
}
