//! Curseurs multiples : positions et modifications simultanées, sans dépendance à l'écran.
use std::ops::Range;

/// Sélection de `anchor` à `head`, en octets ; `head` porte le curseur.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Caret {
    pub anchor: usize,
    pub head: usize,
    /// Colonne visée par les déplacements verticaux, conservée sur les lignes courtes.
    goal: Option<usize>,
}

impl Caret {
    pub fn new(anchor: usize, head: usize) -> Self {
        Self { anchor, head, goal: None }
    }
    pub fn range(&self) -> Range<usize> {
        self.anchor.min(self.head)..self.anchor.max(self.head)
    }
    pub fn is_empty(&self) -> bool {
        self.anchor == self.head
    }
}

#[derive(Clone, Copy, PartialEq, Debug)]
pub enum Move {
    Left,
    Right,
    WordLeft,
    WordRight,
    Up,
    Down,
    Home,
    End,
}

/// Vide : l'éditeur fonctionne avec le curseur ordinaire. Le dernier ajouté est le principal.
#[derive(Default)]
pub struct Carets {
    list: Vec<Caret>,
}

fn is_word(c: char) -> bool {
    c.is_alphanumeric() || c == '_'
}

fn step(text: &str, at: usize, m: Move) -> usize {
    let (before, after) = (&text[..at], &text[at..]);
    // Un mot : ce qui n'en est pas un, puis la suite de même nature.
    let word = |it: &mut dyn Iterator<Item = char>| {
        let (mut n, mut inside) = (0, false);
        for c in it {
            if is_word(c) {
                inside = true;
            } else if inside {
                break;
            }
            n += c.len_utf8();
        }
        n
    };
    match m {
        Move::Left => at - before.chars().next_back().map_or(0, char::len_utf8),
        Move::Right => at + after.chars().next().map_or(0, char::len_utf8),
        Move::WordLeft => at - word(&mut before.chars().rev()),
        Move::WordRight => at + word(&mut after.chars()),
        Move::Home => before.rfind('\n').map_or(0, |i| i + 1),
        Move::End => at + after.find('\n').unwrap_or(after.len()),
        Move::Up | Move::Down => at,
    }
}

/// Position à la colonne `col` de la ligne qui commence à `start`, ou sa fin si elle est courte.
fn at_column(text: &str, start: usize, col: usize) -> usize {
    let line = text[start..].split('\n').next().unwrap_or("");
    start + line.char_indices().nth(col).map_or(line.len(), |(i, _)| i)
}

impl Carets {
    pub fn is_active(&self) -> bool {
        !self.list.is_empty()
    }
    pub fn all(&self) -> &[Caret] {
        &self.list
    }
    pub fn main(&self) -> Option<Caret> {
        self.list.last().copied()
    }
    pub fn clear(&mut self) {
        self.list.clear();
    }
    pub fn set(&mut self, list: Vec<Caret>) {
        self.list = list;
        self.merge();
    }

    /// Ajoute un curseur, ou retire celui qui se trouve déjà là.
    pub fn toggle(&mut self, at: usize) {
        let n = self.list.len();
        self.list.retain(|c| !(c.is_empty() && c.head == at));
        if self.list.len() == n || self.list.is_empty() {
            self.list.push(Caret::new(at, at));
        }
        self.merge();
    }

    pub fn is_valid(&self, text: &str) -> bool {
        self.list.iter().all(|c| text.is_char_boundary(c.anchor) && text.is_char_boundary(c.head))
    }

    /// Fusionne ce qui se chevauche ; le principal reste en dernier.
    fn merge(&mut self) {
        let Some(main) = self.main() else { return };
        self.list.sort_by_key(|c| (c.range().start, c.range().end));
        self.list.dedup_by(|b, a| {
            let (ra, rb) = (a.range(), b.range());
            let touch = rb.start < ra.end || (rb.start == ra.end && (a.is_empty() || b.is_empty()));
            if touch {
                let end = ra.end.max(rb.end);
                *a = if a.head < a.anchor { Caret::new(end, ra.start) } else { Caret::new(ra.start, end) };
            }
            touch
        });
        let m = main.head;
        if let Some(i) = self.list.iter().position(|c| c.range().start <= m && m <= c.range().end) {
            let c = self.list.remove(i);
            self.list.push(c);
        }
    }

    /// Remplace l'intervalle de chaque curseur par `piece(rang de haut en bas)`.
    fn replace<'a>(&mut self, text: &mut String, piece: impl Fn(usize) -> &'a str) -> bool {
        let main = self.main().map(|c| c.range().start);
        self.list.sort_by_key(|c| c.range().start);
        let main = self.list.iter().position(|c| Some(c.range().start) == main);
        let mut out = String::with_capacity(text.len() + 16);
        let mut pos = 0;
        for (i, c) in self.list.iter_mut().enumerate() {
            // Deux effacements voisins peuvent se toucher.
            let start = c.range().start.max(pos);
            let end = c.range().end.max(start);
            out.push_str(&text[pos..start]);
            out.push_str(piece(i));
            pos = end;
            *c = Caret::new(out.len(), out.len());
        }
        out.push_str(&text[pos..]);
        if let Some(i) = main {
            let c = self.list.remove(i);
            self.list.push(c);
        }
        self.merge();
        let changed = out != *text;
        *text = out;
        changed
    }

    pub fn insert(&mut self, text: &mut String, s: &str) -> bool {
        self.replace(text, |_| s)
    }

    /// Autant de lignes que de curseurs : une ligne chacun. Sinon, tout partout.
    pub fn paste(&mut self, text: &mut String, s: &str) -> bool {
        let lines: Vec<&str> = s.strip_suffix('\n').unwrap_or(s).split('\n').collect();
        if lines.len() == self.list.len() {
            self.replace(text, |i| lines[i])
        } else {
            self.insert(text, s)
        }
    }

    /// Efface les sélections ; un curseur sans sélection efface dans le sens `m`.
    pub fn delete(&mut self, text: &mut String, m: Move) -> bool {
        for c in self.list.iter_mut().filter(|c| c.is_empty()) {
            c.anchor = step(text, c.head, m);
        }
        self.replace(text, |_| "")
    }

    pub fn delete_selected(&mut self, text: &mut String) -> bool {
        self.replace(text, |_| "")
    }

    pub fn go(&mut self, text: &str, m: Move, select: bool) {
        for c in &mut self.list {
            let r = c.range();
            let mut goal = None;
            let head = match m {
                Move::Left if !select && !c.is_empty() => r.start,
                Move::Right if !select && !c.is_empty() => r.end,
                Move::Up | Move::Down => {
                    let home = step(text, c.head, Move::Home);
                    let col = c.goal.unwrap_or_else(|| text[home..c.head].chars().count());
                    goal = Some(col);
                    if m == Move::Up {
                        if home == 0 { 0 } else { at_column(text, step(text, home - 1, Move::Home), col) }
                    } else {
                        let end = step(text, c.head, Move::End);
                        if end == text.len() { end } else { at_column(text, end + 1, col) }
                    }
                }
                _ => step(text, c.head, m),
            };
            *c = Caret { anchor: if select { c.anchor } else { head }, head, goal };
        }
        self.merge();
    }

    /// Textes sélectionnés, de haut en bas, un par ligne.
    pub fn selected(&self, text: &str) -> String {
        let mut r: Vec<_> = self.list.iter().filter(|c| !c.is_empty()).map(Caret::range).collect();
        r.sort_by_key(|r| r.start);
        r.into_iter().map(|r| &text[r]).collect::<Vec<_>>().join("\n")
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn at(list: &[(usize, usize)]) -> Carets {
        let mut c = Carets::default();
        c.set(list.iter().map(|(a, h)| Caret::new(*a, *h)).collect());
        c
    }
    fn heads(c: &Carets) -> Vec<usize> {
        let mut v: Vec<_> = c.all().iter().map(|c| c.head).collect();
        v.sort();
        v
    }

    #[test]
    fn types_and_erases_everywhere() {
        let mut t = "é1\né2\né3".to_string();
        let mut c = at(&[(2, 2), (6, 6), (10, 10)]);
        assert!(c.insert(&mut t, "→x"));
        assert_eq!(t, "é→x1\né→x2\né→x3");
        assert!(c.delete(&mut t, Move::Left));
        assert!(c.delete(&mut t, Move::Left));
        assert_eq!((t.as_str(), heads(&c)), ("é1\né2\né3", vec![2, 6, 10]));
        assert!(c.delete(&mut t, Move::Right));
        assert_eq!(t, "é\né\né");
        for _ in 0..9 {
            c.delete(&mut t, Move::Left);
        }
        assert_eq!((t.as_str(), c.all().len()), ("", 1));
        assert!(!c.delete(&mut t, Move::Left));
    }

    #[test]
    fn selections_copy_cut_and_paste() {
        let mut t = "aa bb\ncc dd".to_string();
        let mut c = at(&[(6, 8), (0, 2)]);
        assert_eq!(c.selected(&t), "aa\ncc");
        assert!(c.paste(&mut t, "1\n2\n"));
        assert_eq!(t, "1 bb\n2 dd");
        assert_eq!(c.main().unwrap().head, 1, "le principal reste le même");
        assert!(c.paste(&mut t, "z"));
        assert_eq!(t, "1z bb\n2z dd");
    }

    #[test]
    fn vertical_moves_keep_the_column() {
        let t = "abcd\nx\nabcd";
        let mut c = at(&[(3, 3)]);
        c.go(t, Move::Down, false);
        assert_eq!(heads(&c), vec![6]);
        c.go(t, Move::Down, false);
        assert_eq!(heads(&c), vec![10]);
        c.go(t, Move::Up, true);
        assert_eq!(c.main().unwrap().range(), 6..10);
        c.go(t, Move::Home, false);
        c.go(t, Move::Down, false);
        assert_eq!(heads(&c), vec![7]);
        c.go("été ok", Move::WordRight, false);
        assert_eq!(step("été ok", 0, Move::WordRight), 5);
        assert_eq!(step("été ok", 8, Move::WordLeft), 6);
    }

    #[test]
    fn merges_and_toggles() {
        assert_eq!(at(&[(0, 3), (2, 5), (5, 5)]).all().len(), 1);
        assert_eq!(at(&[(0, 2), (2, 4)]).all().len(), 2);
        let mut c = at(&[(1, 1)]);
        c.toggle(4);
        assert_eq!(heads(&c), vec![1, 4]);
        c.toggle(4);
        assert_eq!(heads(&c), vec![1]);
        c.toggle(1);
        assert_eq!(heads(&c), vec![1], "il en reste toujours un");
    }
}
