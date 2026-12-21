//! Crée un espace de test aux données fictives, PIN « caviar » :
//! `cargo run --example espace_test -- <dossier>`
//!
//! Le coffre est lié au compte Windows qui le crée : il se génère, il ne se distribue pas.
use caviar::engine::{self, detectors::Detector, validate::Check, Keyword, Request};
use caviar::model::{Remember, Store, Workspace};
use std::collections::HashSet;
use std::path::PathBuf;

const PIN: &str = "caviar";
const FILES: [(&str, &str); 4] = [
    ("donnees-sensibles.txt", include_str!("../exemples/donnees-sensibles.txt")),
    ("journal-ssh.txt", include_str!("../exemples/journal-ssh.txt")),
    ("config-avant.txt", include_str!("../exemples/config-avant.txt")),
    ("config-apres.txt", include_str!("../exemples/config-apres.txt")),
];

fn main() {
    let dir = PathBuf::from(std::env::args().nth(1).expect("dossier de destination"));
    let vault = dir.join("caviar.json");
    assert!(!vault.exists(), "{} existe déjà : rien n'est écrasé", vault.display());
    std::fs::create_dir_all(dir.join("exemples")).unwrap();
    for (name, text) in FILES {
        std::fs::write(dir.join("exemples").join(name), text.replace("\r\n", "\n")).unwrap();
    }

    let mut w = Workspace::new("Test");
    w.remember = Remember { keywords: true, history: true, mapping: true };
    for (find, replace, on) in
        [("acme", "CLIENT_01", true), ("srv-prod", "HOST1", true), ("projet-atlas", "PROJET_A", true), ("tunnel", "LIEN", false)]
    {
        w.keywords.push(Keyword { find: find.into(), replace: replace.into(), on });
    }
    w.detectors.push(Detector {
        id: "perso-test".into(),
        name: "Numéro de contrat".into(),
        pattern: r"\bCTR-(?P<v>\d+)\b".into(),
        token: "CONTRAT_{n}".into(),
        check: Check::None,
        on: true,
        builtin: false,
    });

    // Historique : deux textes d'origine, puis une réponse à restaurer.
    let exclusions = HashSet::from(["localhost".to_owned()]);
    let mut masked = String::new();
    for (_, text) in &FILES[..2] {
        let text = text.replace("\r\n", "\n");
        let req = Request { keywords: &w.keywords, detectors: &w.detectors, exclusions: &exclusions, options: &w.options };
        masked = engine::anonymize(&text, &req, &mut w.mapping).text;
        w.push_history(&text, true);
    }
    let first = masked.lines().next().unwrap();
    let user = w.mapping.tokens.entries().find(|(v, _)| *v == "jdupont").map(|(_, t)| t.clone()).unwrap();
    let answer = format!("Analyse de la réponse :\n- {first}\n- Vérifier la clé de {user} sur HOST1, puis prévenir CLIENT_01.\n");
    w.push_history(&answer, false);

    let mut l = Store::load_from(vault.clone());
    l.store.set_pin("", PIN).unwrap();
    l.store.save(&l.settings, &[w], 0).unwrap();
    drop(l);
    let mut l = Store::load_from(vault);
    let u = l.store.unlock(PIN, &mut l.settings).unwrap();
    let w = &u.workspaces[0];
    println!("Espace « {} » : {} mots-clés, {} textes, PIN « {PIN} »", w.name, w.keywords.len(), w.history.len());
}
