//! Moteur : toutes les détections travaillent sur le texte d'origine et produisent des
//! intervalles. Un seul passage de réécriture suit, ce qui donne des positions exactes
//! des deux côtés (surlignage, survol lié).
pub mod detectors;
pub mod ip;
pub mod suspects;
pub mod tokens;
pub mod validate;

use detectors::Detector;
use crate::lang::{self, tr};
use crate::trf;
use fancy_regex::Regex;
use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, BTreeSet, HashMap, HashSet};
use std::ops::Range;
use std::sync::LazyLock;

#[derive(Clone, Copy, PartialEq, Eq, Debug, Hash, PartialOrd, Ord)]
pub enum Kind {
    Ip,
    Keyword,
    Detection,
}

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq)]
pub struct Keyword {
    pub find: String,
    pub replace: String,
    pub on: bool,
}

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq)]
#[serde(default)]
pub struct Options {
    pub ip: bool,
    pub ip_private: bool,
    pub ip_public: bool,
    pub ip_special: bool,
    pub ip_keep_host: bool,
    pub keywords: bool,
    pub ignore_case: bool,
    pub whole_word: bool,
    pub detections: bool,
    pub strict: bool,
    pub note: bool,
}

impl Default for Options {
    fn default() -> Self {
        Self {
            ip: true,
            ip_private: true,
            ip_public: true,
            ip_special: false,
            ip_keep_host: true,
            keywords: true,
            ignore_case: true,
            whole_word: false,
            detections: true,
            strict: false,
            note: true,
        }
    }
}

/// Correspondances accumulées : la même valeur garde toujours le même remplaçant.
#[derive(Clone, Debug, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct Mapping {
    pub ips: ip::IpMap,
    pub tokens: tokens::TokenMap,
}

impl Mapping {
    pub fn is_empty(&self) -> bool {
        self.ips.is_empty() && self.tokens.is_empty()
    }
    pub fn clear(&mut self) {
        *self = Self::default();
    }

    /// Valeurs déjà anonymisées dans ce texte : jetons attribués ici, et ce qui en a la forme.
    fn done(&self, text: &str) -> Vec<Range<usize>> {
        let ips = ip::find_tokens(text).into_iter().map(|(r, _)| r);
        tokens::merged(self.tokens.find_all(text).into_iter().chain(tokens::find_shapes(text)).chain(ips).collect())
    }

    /// Les jetons inconnus du texte ne seront pas attribués à d'autres valeurs.
    fn reserve(&mut self, text: &str) {
        for r in tokens::find_shapes(text) {
            self.tokens.reserve(&text[r]);
        }
        for (_, code) in ip::find_tokens(text) {
            self.ips.reserve(&code);
        }
    }

    /// Reprend d'une autre table les valeurs voulues, avec leurs jetons, et évite les jetons
    /// qu'elle a déjà donnés. En cas de désaccord, rien ne change ici.
    pub fn adopt(&mut self, other: &Self, wanted: impl Fn(&str) -> bool) {
        self.tokens.adopt(&other.tokens, &wanted);
        self.ips.adopt(&other.ips, &wanted);
    }

    /// Valeur dont les jetons connus sont remplacés par ce qu'ils cachent.
    fn expand(&self, value: &str) -> String {
        let tokens = self.tokens.find_all(value).into_iter().filter_map(|r| Some((r.clone(), self.tokens.original(&value[r])?.to_owned())));
        let ips = ip::find_tokens(value).into_iter().filter_map(|(r, code)| Some((r, self.ips.original(&code)?)));
        let mut all: Vec<_> = tokens.chain(ips).collect();
        all.sort_by_key(|(r, _)| std::cmp::Reverse(r.start));
        let (mut out, mut limit) = (value.to_owned(), value.len());
        for (r, new) in all {
            if r.end <= limit {
                limit = r.start;
                out.replace_range(r, &new);
            }
        }
        out
    }
}

/// Un remplacement. `src` et `dst` sont des positions en octets.
#[derive(Clone, Debug, PartialEq)]
pub struct Span {
    pub src: Range<usize>,
    pub dst: Range<usize>,
    pub kind: Kind,
    pub label: String,
}

#[derive(Clone, Debug, Default)]
pub struct Output {
    pub text: String,
    pub spans: Vec<Span>,
}

impl Output {
    pub fn count(&self, kind: Kind) -> usize {
        self.spans.iter().filter(|s| s.kind == kind).count()
    }
}

/// Remplacement prévu, avant réécriture.
struct Pending {
    range: Range<usize>,
    kind: Kind,
    label: String,
    action: Action,
}

enum Action {
    Text(String),
    /// Jeton attribué à la réécriture, pour numéroter dans l'ordre de lecture.
    Token(String),
}

/// Intervalles disjoints, indexés par leur début.
#[derive(Default)]
struct Plan(BTreeMap<usize, Pending>);

impl Plan {
    fn overlapping(&self, r: &Range<usize>) -> Vec<usize> {
        let before = self.0.range(..r.end).rev();
        before.take_while(|(_, p)| p.range.end > r.start).map(|(k, _)| *k).collect()
    }

    fn is_free(&self, r: &Range<usize>) -> bool {
        self.overlapping(r).is_empty()
    }

    fn covers(&self, r: &Range<usize>) -> bool {
        self.overlapping(r).iter().any(|k| {
            let q = &self.0[k].range;
            q.start <= r.start && q.end >= r.end
        })
    }

    /// Ajoute une détection. Contenue dans une autre : ignorée. Sinon elle absorbe ce
    /// qu'elle chevauche, pour ne jamais laisser un morceau de valeur en clair.
    fn add(&mut self, mut p: Pending) {
        let hits = self.overlapping(&p.range);
        if self.covers(&p.range) {
            return;
        }
        for k in hits {
            let q = self.0.remove(&k).unwrap();
            p.range = p.range.start.min(q.range.start)..p.range.end.max(q.range.end);
        }
        self.0.insert(p.range.start, p);
    }
}

pub struct Request<'a> {
    pub keywords: &'a [Keyword],
    pub detectors: &'a [Detector],
    /// Valeurs à ne jamais remplacer, en minuscules.
    pub exclusions: &'a HashSet<String>,
    pub options: &'a Options,
}

/// Taille de texte à partir de laquelle les détecteurs tournent chacun dans un fil.
const PARALLEL_FROM: usize = 16 * 1024;

static VERSION_BEFORE: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(
        r"(?i)(?:\bv|\bversion|\bver|\brelease|\brel|\brev|\bbuild|\bfirmware|\bkb|\bpatch|\bupdate|\bsp|\bfile ?version|\bproduct ?version)\s*[:=#]?\s*$",
    )
    .unwrap()
});

/// Logiciel suivi de sa version, sans le mot « version » : « nginx 2.14.3.1 », « nginx/1.2.3.4 ».
/// Admis seulement si le premier nombre a un chiffre (`is_version`) : « nginx 91.170.44.203 »
/// reste une adresse.
static PRODUCT_BEFORE: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(
        r"(?i)(?<![\w.-])(?:nginx|apache2?|httpd|tomcat|iis|haproxy|varnish|squid|traefik|openssl|openssh|openvpn|php|python|perl|ruby|java|node(?:js)?|mysql|mariadb|postgres(?:ql)?|redis|mongodb|elasticsearch|docker|kubernetes|splunk|grafana|jenkins|gitlab|wordpress|curl|wget)[ /_-]$",
    )
    .unwrap()
});

/// Numéro de version à quatre nombres, d'après ce qui le précède.
fn is_version(text: &str, r: &Range<usize>) -> bool {
    let before = tail(text, r.start, 24);
    let small = text[r.clone()].find('.') == Some(1);
    VERSION_BEFORE.is_match(before).unwrap_or(false) || small && PRODUCT_BEFORE.is_match(before).unwrap_or(false)
}

/// Fin du texte précédant `pos`, limitée à `n` octets environ.
fn tail(text: &str, pos: usize, n: usize) -> &str {
    let mut s = pos.saturating_sub(n);
    while !text.is_char_boundary(s) {
        s += 1;
    }
    &text[s..pos]
}

pub(crate) fn is_word(c: char) -> bool {
    c.is_alphanumeric() || c == '_'
}

fn keyword_regex(k: &Keyword, o: &Options) -> Option<Regex> {
    let mut p = fancy_regex::escape(&k.find).into_owned();
    if o.whole_word {
        p = format!(r"(?<!\w){p}(?!\w)");
    }
    if o.ignore_case {
        p = format!("(?i){p}");
    }
    Regex::new(&p).ok()
}

pub fn anonymize(text: &str, req: &Request, map: &mut Mapping) -> Output {
    let o = req.options;
    let mut plan = Plan::default();
    let active = || req.keywords.iter().filter(|k| o.keywords && k.on && !k.find.is_empty());
    // Valeurs déjà anonymisées : un texte repassé dans l'outil reste stable.
    let done: HashSet<&str> = active().map(|k| k.replace.as_str()).filter(|r| !r.is_empty()).collect();

    map.reserve(text);
    let known = map.done(text);
    let replaced = active().filter(|k| !k.replace.is_empty()).flat_map(|k| text.match_indices(&k.replace).map(|(i, m)| i..i + m.len()));
    let replaced = tokens::merged(replaced.filter(|r| is_isolated(text, r)).collect());
    // Morceau d'un remplaçant (« user » dans « USER_01 »), ou jeton attribué ici.
    let part = |r: &Range<usize>| {
        [&known, &replaced].iter().any(|l| tokens::around(l, r).is_some_and(|a| a != r)) || map.tokens.original(&text[r.clone()]).is_some()
    };

    for k in active() {
        let Some(rx) = keyword_regex(k, o) else { continue };
        for m in rx.find_iter(text).flatten() {
            if !part(&m.range()) && plan.is_free(&m.range()) {
                plan.add(Pending {
                    range: m.range(),
                    kind: Kind::Keyword,
                    label: tr("Mot-clé").into(),
                    action: Action::Text(k.replace.clone()),
                });
            }
        }
    }

    if o.detections {
        let accepted = |d: &Detector| {
            let Ok(rx) = detectors::compile(&d.pattern) else { return vec![] };
            let keep = |r: &Range<usize>| {
                let val = &text[r.clone()];
                !(val.is_empty()
                    || done.contains(val)
                    || req.exclusions.contains(&val.to_lowercase())
                    || tokens::around(&replaced, r).is_some()
                    || tokens::only_tokens(text, &known, r)
                    || !d.check.accepts(val))
            };
            rx.captures_iter(text).flatten().map(|c| detectors::value_range(&rx, &c)).filter(keep).collect::<Vec<_>>()
        };
        let on: Vec<&Detector> = req.detectors.iter().filter(|d| d.on).collect();
        // Les recherches sont indépendantes et peuvent se faire de front ; l'ajout au plan
        // reste dans l'ordre de priorité, donc le résultat ne change pas.
        let found: Vec<Vec<Range<usize>>> = if text.len() < PARALLEL_FROM {
            on.iter().map(|d| accepted(d)).collect()
        } else {
            std::thread::scope(|s| {
                let threads: Vec<_> = on.iter().map(|d| s.spawn(|| accepted(d))).collect();
                threads.into_iter().map(|t| t.join().expect("détecteur")).collect()
            })
        };
        for (d, ranges) in on.iter().zip(found) {
            for r in ranges {
                plan.add(Pending {
                    range: r,
                    kind: Kind::Detection,
                    label: d.label().to_owned(),
                    action: Action::Token(d.token_or_default()),
                });
            }
        }
    }

    if o.ip {
        for r in ip::find_all(text) {
            let addr = &text[r.clone()];
            if req.exclusions.contains(addr)
                || tokens::overlaps(&known, &r)
                || is_version(text, &r)
                || plan.covers(&r)
            {
                continue;
            }
            if let Some(new) = map.ips.map(addr, o) {
                plan.add(Pending { range: r, kind: Kind::Ip, label: "IP".into(), action: Action::Text(new) });
            }
        }
    }

    if o.strict && o.detections {
        let taken: Vec<_> = plan.0.values().map(|p| p.range.clone()).chain(known.iter().cloned()).collect();
        for r in suspects::ranges(text, &taken, &skip_set(req)) {
            plan.add(Pending {
                range: r,
                kind: Kind::Detection,
                label: tr("Mode strict").into(),
                action: Action::Token(tr("NOM_{n}").into()),
            });
        }
    }

    let mut out = rewrite(text, plan, |tpl, val| {
        let real = map.expand(val);
        map.tokens.assign(tpl, &real)
    });
    if o.note {
        out.text.push_str(&build_note(&out));
    }
    out
}

/// Passage unique de réécriture ; `token` attribue un jeton à une valeur.
fn rewrite(text: &str, plan: Plan, mut token: impl FnMut(&str, &str) -> String) -> Output {
    let mut out = Output { text: String::with_capacity(text.len() + 64), spans: Vec::with_capacity(plan.0.len()) };
    let mut pos = 0;
    for p in plan.0.into_values() {
        let val = &text[p.range.clone()];
        let new = match p.action {
            Action::Text(t) => t,
            Action::Token(tpl) => token(&tpl, val),
        };
        out.text.push_str(&text[pos..p.range.start]);
        let start = out.text.len();
        out.text.push_str(&new);
        pos = p.range.end;
        if new != val {
            out.spans.push(Span { src: p.range, dst: start..out.text.len(), kind: p.kind, label: p.label });
        }
    }
    out.text.push_str(&text[pos..]);
    out
}

/// Valeur faite seulement de jetons de Caviar.
pub fn is_done(value: &str) -> bool {
    tokens::only_tokens(value, &Mapping::default().done(value), &(0..value.len()))
}

fn skip_set(req: &Request) -> HashSet<String> {
    let kw = req.keywords.iter().filter(|k| k.on).map(|k| k.replace.to_lowercase());
    req.exclusions.iter().cloned().chain(kw).collect()
}

/// Éléments restés en clair dans le texte de sortie et qui ressemblent à des noms.
pub fn leftovers(out: &Output, req: &Request, map: &Mapping) -> Vec<suspects::Suspect> {
    let body = strip_note(&out.text);
    let taken: Vec<_> = out.spans.iter().map(|s| s.dst.clone()).chain(map.done(body)).collect();
    suspects::find(body, &taken, &skip_set(req))
}

pub fn restore(text: &str, req: &Request, map: &Mapping) -> Output {
    restore_exact(strip_note(text), req, map)
}

/// Restaure sans chercher de note de fin : pour un texte qui n'en a pas reçu.
pub fn restore_exact(text: &str, req: &Request, map: &Mapping) -> Output {
    let o = req.options;
    let mut plan = Plan::default();
    let mut put = |range: Range<usize>, kind, label: &str, new: String| {
        if plan.is_free(&range) {
            plan.add(Pending { range, kind, label: label.into(), action: Action::Text(new) });
        }
    };
    // Les jetons d'abord : un remplaçant de mot-clé peut être contenu dans l'un d'eux.
    if o.detections {
        for r in map.tokens.find_all(text) {
            if let Some(v) = map.tokens.original(&text[r.clone()]) {
                put(r, Kind::Detection, tr("Détection"), v.to_owned());
            }
        }
    }
    if o.ip {
        for (r, code) in ip::find_tokens(text) {
            if let Some(orig) = map.ips.original(&code) {
                put(r, Kind::Ip, "IP", orig);
            }
        }
    }
    if o.keywords {
        let mut kws: Vec<&Keyword> = req.keywords.iter().filter(|k| k.on && !k.replace.is_empty()).collect();
        // Le plus long d'abord : CLIENT_10 avant CLIENT_1.
        kws.sort_by_key(|k| std::cmp::Reverse(k.replace.len()));
        for k in kws {
            for (i, m) in text.match_indices(&k.replace) {
                let r = i..i + m.len();
                if !o.whole_word || is_isolated(text, &r) {
                    put(r, Kind::Keyword, tr("Mot-clé"), k.find.clone());
                }
            }
        }
    }
    if o.ip {
        for r in ip::find_all(text) {
            if let Some(orig) = map.ips.old_original(&text[r.clone()]) {
                put(r, Kind::Ip, "IP", orig);
            }
        }
    }
    rewrite(text, plan, |_, v| v.to_owned())
}

fn is_isolated(text: &str, r: &Range<usize>) -> bool {
    !text[..r.start].chars().next_back().is_some_and(is_word) && !text[r.end..].chars().next().is_some_and(is_word)
}

const NOTE: &str = "NOTE : ce texte est passé par un outil d'anonymisation.";

fn build_note(out: &Output) -> String {
    let vals: BTreeSet<&str> = out.spans.iter().map(|s| &out.text[s.dst.clone()]).filter(|v| !v.is_empty()).collect();
    if vals.is_empty() {
        return String::new();
    }
    let list = vals.into_iter().collect::<Vec<_>>().join(", ");
    let list = trf!("Valeurs de remplacement : {list}.", list = list);
    let keep = tr("Conserver ces valeurs telles quelles dans la réponse : elles permettent la restauration.");
    format!("\n\n---\n{} {list}\n{keep}", tr(NOTE))
}

/// Retire la note de fin de texte, quelle que soit sa langue.
pub fn strip_note(text: &str) -> &str {
    match lang::variants(NOTE).filter_map(|n| text.rfind(n)).max() {
        Some(i) => {
            let t = &text[..i];
            let t = t.strip_suffix("---\n").unwrap_or(t);
            t.strip_suffix("\n\n").unwrap_or(t)
        }
        None => text,
    }
}

/// Remplacements identiques regroupés.
#[derive(Clone, Debug, PartialEq)]
pub struct Row {
    pub kind: Kind,
    pub label: String,
    pub before: String,
    pub after: String,
    pub count: usize,
}

pub fn summary(src: &str, out: &Output) -> Vec<Row> {
    let mut m: HashMap<(Kind, &str, &str, &str), usize> = HashMap::new();
    for s in &out.spans {
        *m.entry((s.kind, &s.label, &src[s.src.clone()], &out.text[s.dst.clone()])).or_default() += 1;
    }
    let mut v: Vec<Row> = m
        .into_iter()
        .map(|((kind, l, a, b), count)| Row { kind, label: l.into(), before: a.into(), after: b.into(), count })
        .collect();
    v.sort_by(|a, b| b.count.cmp(&a.count).then_with(|| a.before.cmp(&b.before)));
    v
}
