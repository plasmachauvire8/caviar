//! Journal des échanges : ce que la passerelle, les hooks et les raccourcis ont reçu, et ce
//! qu'ils ont rendu, dans les deux sens. En mémoire seulement : il contient les vraies valeurs.
use crate::engine::Row;
use crate::model::now;
use std::collections::{HashMap, VecDeque};
use std::hash::{DefaultHasher, Hash, Hasher};
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};
use zeroize::Zeroize;

/// Échanges gardés, et place maximale de leurs textes : les plus anciens partent d'abord.
const MAX: usize = 200;
const MAX_BYTES: usize = 32 * 1024 * 1024;

/// Un texte traité : avant, après, le nombre de valeurs changées, et lesquelles.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Part {
    pub before: String,
    pub after: String,
    pub count: usize,
    /// Valeurs changées ; `label` dit ce qui les a repérées.
    pub rows: Vec<Row>,
}

impl Part {
    /// Le même texte, vu dans l'autre sens.
    pub fn reversed(self) -> Self {
        let rows = self.rows.into_iter().map(|r| Row { before: r.after, after: r.before, ..r }).collect();
        Self { before: self.after, after: self.before, count: self.count, rows }
    }
}

/// Regroupe les lignes identiques, dans l'ordre d'arrivée.
fn merge(rows: impl Iterator<Item = Row>) -> Vec<Row> {
    let mut out: Vec<Row> = vec![];
    let mut at: HashMap<(String, String, String), usize> = HashMap::new();
    for r in rows {
        let i = *at.entry((r.label.clone(), r.before.clone(), r.after.clone())).or_insert(out.len());
        match out.get_mut(i) {
            Some(known) => known.count += r.count,
            None => out.push(r),
        }
    }
    out
}

pub struct Exchange {
    pub id: u64,
    pub at: u64,
    /// D'où il vient : adresse de la requête, outil, raccourci.
    pub source: String,
    /// Vrai : vers le modèle, anonymisé. Faux : venu du modèle, restauré.
    pub to_model: bool,
    pub before: String,
    pub after: String,
    pub count: usize,
    pub rows: Vec<Row>,
}

impl Exchange {
    /// Première ligne changée du texte reçu ; à défaut, la première non vide.
    pub fn preview(&self) -> &str {
        let changed = self.before.lines().zip(self.after.lines()).find(|(a, b)| a != b).map(|(a, _)| a);
        changed.or_else(|| self.before.lines().find(|l| !l.trim().is_empty())).unwrap_or("")
    }

    fn size(&self) -> usize {
        self.before.len() + self.after.len() + self.rows.iter().map(|r| r.before.len() + r.after.len()).sum::<usize>()
    }
}

impl Drop for Exchange {
    fn drop(&mut self) {
        self.before.zeroize();
        self.after.zeroize();
        for r in &mut self.rows {
            r.before.zeroize();
            r.after.zeroize();
        }
    }
}

#[derive(Default)]
struct State {
    next: u64,
    list: VecDeque<Arc<Exchange>>,
    /// Textes déjà notés, et combien de fois une même requête les a contenus.
    seen: HashMap<u64, usize>,
}

pub struct Journal {
    state: Mutex<State>,
    /// Appelé après chaque ajout, pour rafraîchir l'affichage.
    changed: Box<dyn Fn() + Send + Sync>,
}

/// (vrai texte, texte vu par le modèle)
fn fingerprint(real: &str, masked: &str) -> u64 {
    let mut h = DefaultHasher::new();
    (real, masked).hash(&mut h);
    h.finish()
}

impl Journal {
    pub fn new(changed: impl Fn() + Send + Sync + 'static) -> Self {
        Self { state: Mutex::default(), changed: Box::new(changed) }
    }

    fn state(&self) -> MutexGuard<'_, State> {
        self.state.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// Du plus ancien au plus récent.
    pub fn list(&self) -> Vec<Arc<Exchange>> {
        self.state().list.iter().cloned().collect()
    }

    /// Ce qui est déjà passé reste connu : la requête suivante ne le note pas de nouveau.
    pub fn clear(&self) {
        self.state().list.clear();
    }

    pub fn remove(&self, id: u64) {
        self.state().list.retain(|e| e.id != id);
    }

    /// Requête de la passerelle. Un outil renvoie toute la conversation à chaque tour :
    /// seuls sont notés les textes nouveaux, ou présents plus de fois qu'avant.
    pub fn request(&self, source: &str, mut parts: Vec<Part>) {
        let mut here: HashMap<u64, usize> = HashMap::new();
        let mut state = self.state();
        parts.retain(|p| {
            let h = fingerprint(&p.before, &p.after);
            let n = here.entry(h).or_default();
            *n += 1;
            let known = state.seen.entry(h).or_default();
            let new = *n > *known;
            *known = (*known).max(*n);
            new
        });
        drop(state);
        self.add(source, true, parts);
    }

    /// Réponse du modèle : l'outil la renverra au tour suivant, elle est donc déjà connue.
    pub fn response(&self, source: &str, parts: Vec<Part>) {
        let mut state = self.state();
        for p in &parts {
            *state.seen.entry(fingerprint(&p.after, &p.before)).or_default() += 1;
        }
        drop(state);
        self.add(source, false, parts);
    }

    pub fn add(&self, source: &str, to_model: bool, mut parts: Vec<Part>) {
        parts.retain(|p| !p.before.trim().is_empty());
        if parts.is_empty() {
            return;
        }
        let join = |f: fn(&Part) -> &str| parts.iter().map(f).collect::<Vec<_>>().join("\n\n");
        let (before, after) = (join(|p| &p.before), join(|p| &p.after));
        let count = parts.iter().map(|p| p.count).sum();
        let rows = merge(parts.into_iter().flat_map(|p| p.rows));
        let mut state = self.state();
        state.next += 1;
        let e = Exchange { id: state.next, at: now(), source: source.into(), to_model, before, after, count, rows };
        state.list.push_back(Arc::new(e));
        let mut size: usize = state.list.iter().map(|e| e.size()).sum();
        while state.list.len() > MAX || size > MAX_BYTES && state.list.len() > 1 {
            size -= state.list.pop_front().map_or(0, |e| e.size());
        }
        drop(state);
        (self.changed)();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn part(before: &str, after: &str) -> Part {
        Part { before: before.into(), after: after.into(), count: usize::from(before != after), ..Default::default() }
    }

    #[test]
    fn a_resent_conversation_only_adds_what_is_new() {
        let j = Journal::new(|| {});
        let (a, oui) = (part("marie", "USER_01"), part("oui", "oui"));
        j.request("r", vec![a.clone(), oui.clone()]);
        j.response("r", vec![part("salut USER_01", "salut marie")]);
        let answer = part("salut marie", "salut USER_01");
        j.request("r", vec![a.clone(), oui.clone(), answer.clone()]);
        assert_eq!(j.list().len(), 2, "rien de nouveau");
        j.request("r", vec![a, oui.clone(), answer, oui]);
        let list = j.list();
        assert_eq!((list.len(), list[2].before.as_str()), (3, "oui"), "même texte, écrit une seconde fois");
        assert_eq!((list[0].before.as_str(), list[0].after.as_str(), list[0].count), ("marie\n\noui", "USER_01\n\noui", 1));
    }

    #[test]
    fn identical_changes_are_grouped() {
        let j = Journal::new(|| {});
        let row = |label: &str| Row { kind: crate::engine::Kind::Keyword, label: label.into(), before: "a".into(), after: "b".into(), count: 1 };
        let p = |rows| Part { rows, ..part("a", "b") };
        j.add("x", true, vec![p(vec![row("m")]), p(vec![row("m"), row("n")])]);
        let got: Vec<_> = j.list()[0].rows.iter().map(|r| (r.label.clone(), r.count)).collect();
        assert_eq!(got, [("m".to_owned(), 2), ("n".to_owned(), 1)]);
    }

    #[test]
    fn the_oldest_leave_first() {
        let j = Journal::new(|| {});
        for i in 0..MAX + 5 {
            j.add("x", true, vec![part(&i.to_string(), "y")]);
        }
        assert_eq!((j.list().len(), j.list()[0].before.as_str()), (MAX, "5"));
        j.add("x", true, vec![part(&"a".repeat(MAX_BYTES + 1), "y")]);
        assert_eq!(j.list().len(), 1);
    }
}
