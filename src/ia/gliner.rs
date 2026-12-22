//! Repérage de noms par GLiNER (modèle de reconnaissance d'entités, ~300 M paramètres),
//! exécuté sur le processeur par ONNX Runtime : pas de carte graphique, pas de serveur.
//! Mise en forme des entrées et décodage repris de GLiNER (Python) et de gline-rs.
use crate::ia::{dedup, usable, Found};
use crate::engine::validate::SYSTEM_ACCOUNTS;
use crate::trf;
use ort::session::Session;
use ort::value::Tensor;
use std::collections::HashSet;
use std::path::Path;
use std::sync::LazyLock;
use tokenizers::Tokenizer;

/// Catégories posées au modèle, dans l'ordre des catégories de `Found`. Le modèle est
/// multilingue : des libellés français conviennent aussi à un texte anglais.
const LABELS: [&str; 6] = ["personne", "organisation", "lieu", "projet", "nom de machine", "nom d'utilisateur"];
/// Longueur maximale d'une entité, en mots (configuration du modèle).
const MAX_WIDTH: usize = 12;
/// Mots par passage (384 au plus pour le modèle). Les deux réglages vont ensemble, mesurés
/// sur trois textes inventés (compte rendu court, journal de 100 Ko, texte mêlant anglais,
/// journal et français) : à 128 mots et 0,25, 9 noms sur 9, 27 sur 28 et 11 sur 12, sans
/// faux positif. À 64 mots, un passage trop court perd son contexte (« Apache » signalé,
/// « zeus » oublié) ; à 256, les noms de machines d'un journal passent sous le seuil.
const WORDS: usize = 128;
/// Confiance minimale.
pub const DEFAULT_THRESHOLD: f32 = 0.25;

/// Nombres isolés : heures, PID, ports, morceaux d'adresse IP.
static NUMBER: LazyLock<regex::Regex> = LazyLock::new(|| regex::Regex::new(r"\b\d+\b").unwrap());
static WORD: LazyLock<regex::Regex> = LazyLock::new(|| regex::Regex::new(r"\w+(?:[-_]\w+)*|\S").unwrap());

pub struct Gliner {
    session: Session,
    tokenizer: Tokenizer,
    threshold: f32,
    /// Jetons de la consigne : <<ENT>> libellé … <<SEP>>.
    prompt: Vec<i64>,
}

fn encode(t: &Tokenizer, word: &str) -> Result<Vec<i64>, String> {
    let e = t.encode(word, false).map_err(|e| e.to_string())?;
    Ok(e.get_ids().iter().map(|&i| i64::from(i)).collect())
}

impl Gliner {
    /// `dir` contient model.onnx, tokenizer.json et onnxruntime.dll. Une seule fois par
    /// processus : ONNX Runtime ne se charge qu'une fois.
    pub fn new(dir: &Path, threshold: f32, threads: usize) -> Result<Self, String> {
        let missing = |f: &str| trf!("{name} absent : modèle GLiNER introuvable", name = dir.join(f).display());
        let (model, tok, runtime) = (dir.join("model.onnx"), dir.join("tokenizer.json"), dir.join("onnxruntime.dll"));
        for f in [&model, &runtime] {
            if !f.exists() {
                return Err(missing(&f.file_name().unwrap_or_default().to_string_lossy()));
            }
        }
        let tokenizer = Tokenizer::from_file(&tok).map_err(|_| missing("tokenizer.json"))?;
        // Chemin complet : aucune recherche de DLL ailleurs que dans ce dossier.
        let env = ort::init_from(&runtime)
            .map_err(|e| trf!("ONNX Runtime illisible : {e}", e = e))?
            .build()
            .map_err(|e| trf!("ONNX Runtime illisible : {e}", e = e))?;
        let illegible = |e: String| trf!("modèle GLiNER illisible : {e}", e = e);
        let mut builder = Session::builder(&env).map_err(|e| illegible(e.to_string()))?;
        // 0 : autant de fils que de cœurs.
        if threads > 0 {
            builder = builder.with_intra_threads(threads).map_err(|e| illegible(e.to_string()))?;
        }
        let session = builder.commit_from_file(&model).map_err(|e| illegible(e.to_string()))?;
        let mut prompt = vec![];
        for l in LABELS {
            prompt.extend(encode(&tokenizer, "<<ENT>>")?);
            prompt.extend(encode(&tokenizer, l)?);
        }
        prompt.extend(encode(&tokenizer, "<<SEP>>")?);
        Ok(Self { session, tokenizer, threshold, prompt })
    }

    /// Valeurs repérées. Une seule ligne est lue par forme : deux lignes qui ne diffèrent
    /// que par des nombres isolés (heure, PID, port, adresse IP), fréquentes dans un journal,
    /// ne contiennent pas d'autre nom. Les valeurs trouvées sont remplacées partout.
    pub fn find(&mut self, text: &str) -> Result<Vec<Found>, String> {
        let mut seen = HashSet::new();
        let mut out = vec![];
        // Mots d'un passage, en positions dans `text` : le modèle ne voit que les mots,
        // des lignes non contiguës peuvent donc se suivre.
        let mut words: Vec<(usize, usize)> = vec![];
        let new = |l: &&str| !l.trim().is_empty() && seen.insert(NUMBER.replace_all(l, "0").into_owned());
        for line in text.lines().filter(new) {
            let base = line.as_ptr() as usize - text.as_ptr() as usize;
            let found: Vec<_> = WORD.find_iter(line).map(|m| (base + m.start(), base + m.end())).collect();
            // Une ligne ne se coupe que si elle dépasse à elle seule un passage.
            if words.len() + found.len() > WORDS && !words.is_empty() {
                self.find_in(text, &std::mem::take(&mut words), &mut out)?;
            }
            for w in found {
                if words.len() == WORDS {
                    self.find_in(text, &std::mem::take(&mut words), &mut out)?;
                }
                words.push(w);
            }
        }
        if !words.is_empty() {
            self.find_in(text, &words, &mut out)?;
        }
        Ok(dedup(out))
    }

    fn find_in(&mut self, text: &str, words: &[(usize, usize)], out: &mut Vec<Found>) -> Result<(), String> {
        let n = words.len();
        // [CLS] consigne mots… [SEP] ; words_mask porte le rang (1…) du premier jeton de chaque mot.
        let mut ids = vec![1i64];
        ids.extend(&self.prompt);
        let mut mask_words = vec![0i64; ids.len()];
        for (i, &(s, e)) in words.iter().enumerate() {
            let t = encode(&self.tokenizer, &text[s..e])?;
            mask_words.push(i as i64 + 1);
            mask_words.extend(std::iter::repeat_n(0, t.len().saturating_sub(1)));
            if t.is_empty() {
                mask_words.pop();
            }
            ids.extend(t);
        }
        ids.push(2);
        mask_words.push(0);
        let len = ids.len();
        let mut span_idx = vec![0i64; n * MAX_WIDTH * 2];
        let mut span_mask = vec![false; n * MAX_WIDTH];
        for start in 0..n {
            for w in 0..MAX_WIDTH.min(n - start) {
                let k = start * MAX_WIDTH + w;
                (span_idx[2 * k], span_idx[2 * k + 1], span_mask[k]) = (start as i64, (start + w) as i64, true);
            }
        }
        let t = |shape: Vec<usize>, v: Vec<i64>| Tensor::from_array((shape, v)).map_err(|e| e.to_string());
        let inputs = ort::inputs![
            "input_ids" => t(vec![1, len], ids)?,
            "attention_mask" => t(vec![1, len], vec![1; len])?,
            "words_mask" => t(vec![1, len], mask_words)?,
            "text_lengths" => t(vec![1, 1], vec![n as i64])?,
            "span_idx" => t(vec![1, n * MAX_WIDTH, 2], span_idx)?,
            "span_mask" => Tensor::from_array((vec![1, n * MAX_WIDTH], span_mask)).map_err(|e| e.to_string())?,
        ];
        let run = self.session.run(inputs).map_err(|e| trf!("analyse GLiNER impossible : {e}", e = e))?;
        let (_, logits) = run["logits"].try_extract_tensor::<f32>().map_err(|e| e.to_string())?;
        // Portées au-dessus du seuil, puis les meilleures sans chevauchement (« flat NER »).
        let mut spans = vec![];
        for start in 0..n {
            for w in 0..MAX_WIDTH.min(n - start) {
                for (c, _) in LABELS.iter().enumerate() {
                    let score = 1.0 / (1.0 + (-logits[(start * MAX_WIDTH + w) * LABELS.len() + c]).exp());
                    if score >= self.threshold {
                        spans.push((start, start + w, c, score));
                    }
                }
            }
        }
        spans.sort_by(|a, b| b.3.total_cmp(&a.3));
        let mut kept: Vec<(usize, usize, usize, f32)> = vec![];
        for s in spans {
            if kept.iter().all(|k| s.1 < k.0 || s.0 > k.1) {
                kept.push(s);
            }
        }
        for (s, e, kind, score) in kept {
            let value = &text[words[s].0..words[e].1];
            // Deux mots consécutifs pour le modèle peuvent venir de deux lignes. Un compte
            // système (« root », « user root ») n'identifie personne.
            let system = value.split_whitespace().all(|w| {
                let w = w.to_lowercase();
                SYSTEM_ACCOUNTS.contains(&w.as_str()) || ["user", "utilisateur", "compte", "account"].contains(&w.as_str())
            });
            if !usable(value) || value.contains('\n') || system {
                continue;
            }
            out.push(Found { value: value.to_owned(), kind, score });
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    #[test]
    fn labels_follow_the_kinds() {
        assert_eq!(super::LABELS.len(), crate::ia::KINDS.len());
    }
}
