//! Comparaison de deux textes : blocs de lignes, puis mots modifiés dans chaque bloc.
use fancy_regex::Regex;
use serde::{Deserialize, Serialize};
use similar::{Algorithm, ChangeTag, DiffTag, TextDiff};
use std::ops::Range;
use std::sync::LazyLock;
use std::time::{Duration, Instant};

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Change {
    Added,
    Removed,
    Modified,
}

#[derive(Clone, Debug)]
pub struct Block {
    pub change: Change,
    /// Lignes concernées de chaque côté.
    pub left: Range<usize>,
    pub right: Range<usize>,
    /// Mots modifiés, en octets dans chaque texte.
    pub left_words: Vec<Range<usize>>,
    pub right_words: Vec<Range<usize>>,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Ignore {
    pub spaces: bool,
    pub case: bool,
    pub times: bool,
}

#[derive(Clone, Debug, Default)]
pub struct Diff {
    pub blocks: Vec<Block>,
    pub left_lines: Vec<Range<usize>>,
    pub right_lines: Vec<Range<usize>>,
}

static TIMES: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r"\d{4}-\d{2}-\d{2}(?:[T ]\d{2}:\d{2}(?::\d{2}(?:[.,]\d+)?)?(?:Z|[+-]\d{2}:?\d{2})?)?|\b(?:Jan|Feb|Mar|Apr|May|Jun|Jul|Aug|Sep|Oct|Nov|Dec) +\d{1,2} \d{2}:\d{2}:\d{2}|\b\d{2}:\d{2}:\d{2}(?:[.,]\d+)?\b").unwrap()
});

/// Lignes en octets, fin de ligne comprise.
pub fn lines(text: &str) -> Vec<Range<usize>> {
    let mut start = 0;
    text.split_inclusive('\n')
        .map(|l| {
            let r = start..start + l.len();
            start = r.end;
            r
        })
        .collect()
}

fn normalize(line: &str, ig: Ignore) -> String {
    let mut s = line.trim_end_matches(['\n', '\r']).to_owned();
    if ig.times {
        s = TIMES.replace_all(&s, "\u{0}").into_owned();
    }
    if ig.spaces {
        s.retain(|c| !c.is_whitespace());
    }
    if ig.case {
        s = s.to_lowercase();
    }
    s
}

pub fn compare(a: &str, b: &str, ig: Ignore) -> Diff {
    let (la, lb) = (lines(a), lines(b));
    let na: Vec<String> = la.iter().map(|r| normalize(&a[r.clone()], ig)).collect();
    let nb: Vec<String> = lb.iter().map(|r| normalize(&b[r.clone()], ig)).collect();
    // Passé le délai, le résultat reste juste mais moins fin.
    let until = Instant::now() + Duration::from_millis(600);
    let ops = similar::capture_diff_slices_deadline(Algorithm::Patience, &na, &nb, Some(until));
    let bytes = |ls: &[Range<usize>], r: &Range<usize>| if r.is_empty() { 0..0 } else { ls[r.start].start..ls[r.end - 1].end };
    let mut blocks: Vec<Block> = Vec::new();
    for op in ops {
        let change = match op.tag() {
            DiffTag::Equal => continue,
            DiffTag::Insert => Change::Added,
            DiffTag::Delete => Change::Removed,
            DiffTag::Replace => Change::Modified,
        };
        let (left, right) = (op.old_range(), op.new_range());
        // Suppression et ajout qui se touchent forment une seule modification.
        match blocks.last_mut() {
            Some(p) if p.left.end == left.start && p.right.end == right.start => {
                (p.left.end, p.right.end) = (left.end, right.end);
                p.change = Change::Modified;
            }
            _ => blocks.push(Block { change, left, right, left_words: vec![], right_words: vec![] }),
        }
    }
    for k in blocks.iter_mut().filter(|k| k.change == Change::Modified) {
        (k.left_words, k.right_words) = words(a, bytes(&la, &k.left), b, bytes(&lb, &k.right), ig, until);
    }
    Diff { blocks, left_lines: la, right_lines: lb }
}

type Words = (Vec<Range<usize>>, Vec<Range<usize>>);

fn words(a: &str, ra: Range<usize>, b: &str, rb: Range<usize>, ig: Ignore, until: Instant) -> Words {
    // Un bloc énorme n'est pas détaillé : illisible et lent.
    if ra.len() + rb.len() > 200_000 {
        return Default::default();
    }
    let d = TextDiff::configure().deadline(until).diff_unicode_words(&a[ra.clone()], &b[rb.clone()]);
    let (mut i, mut j) = (ra.start, rb.start);
    let (mut wa, mut wb): Words = Default::default();
    let push = |v: &mut Vec<Range<usize>>, r: Range<usize>, s: &str| {
        if s.trim().is_empty() && (ig.spaces || s.contains('\n')) {
            return;
        }
        match v.last_mut() {
            Some(l) if l.end == r.start => l.end = r.end,
            _ => v.push(r),
        }
    };
    for c in d.iter_all_changes() {
        let n = c.value().len();
        match c.tag() {
            ChangeTag::Equal => (i, j) = (i + n, j + n),
            ChangeTag::Delete => {
                push(&mut wa, i..i + n, c.value());
                i += n;
            }
            ChangeTag::Insert => {
                push(&mut wb, j..j + n, c.value());
                j += n;
            }
        }
    }
    (wa, wb)
}

impl Diff {
    /// Recopie un bloc d'un côté vers l'autre et rend le nouveau texte de la cible.
    pub fn apply(&self, block: usize, to_right: bool, left: &str, right: &str) -> String {
        let b = &self.blocks[block];
        let (src, sl, sr, dst, dl, dr) = if to_right {
            (left, &self.left_lines, &b.left, right, &self.right_lines, &b.right)
        } else {
            (right, &self.right_lines, &b.right, left, &self.left_lines, &b.left)
        };
        let at = |ls: &[Range<usize>], i: usize, len: usize| ls.get(i).map_or(len, |r| r.start);
        let piece = &src[at(sl, sr.start, src.len())..at(sl, sr.end, src.len())];
        let (s, e) = (at(dl, dr.start, dst.len()), at(dl, dr.end, dst.len()));
        let mut out = String::with_capacity(dst.len() + piece.len() + 1);
        out.push_str(&dst[..s]);
        // La dernière ligne d'un texte peut ne pas finir par « \n ».
        if !piece.is_empty() && !out.is_empty() && !out.ends_with('\n') {
            out.push('\n');
        }
        out.push_str(piece);
        if !piece.is_empty() && !piece.ends_with('\n') && e < dst.len() {
            out.push('\n');
        }
        out.push_str(&dst[e..]);
        out
    }

    /// Ligne équivalente de l'autre côté, avec sa fraction (défilement synchronisé).
    pub fn project(&self, line: f32, from_left: bool) -> f32 {
        let (mut s0, mut d0) = (0.0f32, 0.0f32);
        for b in &self.blocks {
            let (s, d) = if from_left { (&b.left, &b.right) } else { (&b.right, &b.left) };
            if line < s.start as f32 {
                break;
            }
            if line < s.end as f32 {
                let t = (line - s.start as f32) / s.len() as f32;
                return d.start as f32 + t * d.len() as f32;
            }
            (s0, d0) = (s.end as f32, d.end as f32);
        }
        d0 + (line - s0)
    }
}
