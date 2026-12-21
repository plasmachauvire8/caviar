//! Fichiers de langue : complets, sans clé morte, et utilisables dans l'interface.
use caviar::engine::detectors;
use caviar::lang;
use caviar::model::Store;
use caviar::ui::{App, Side};
use eframe::egui;
use fancy_regex::Regex;
use std::collections::BTreeSet;

/// Textes français passés à `tr`, `trf!` et `count` dans le code.
fn keys_in_code() -> BTreeSet<String> {
    let rx = [
        r#"\btr\(\s*(r?)"((?:[^"\\]|\\.)*)"\s*\)"#,
        r#"\btrf!\(\s*(r?)"((?:[^"\\]|\\.)*)""#,
        r#"(?<!\.)\bcount\([^"\n]*, ()"([^"]*)", "[^"]*"\)"#,
        r#"(?<!\.)\bcount\([^"\n]*, "[^"]*", ()"([^"]*)"\)"#,
        r#"\{ \(()"([^"]*)", "[^"]*"\) \}"#,
        r#"\{ \("[^"]*", ()"([^"]*)"\) \}"#,
        r#"const NOTE: &str = ()"([^"]*)""#,
    ];
    let mut keys: BTreeSet<String> = detectors::builtin().into_iter().map(|d| d.name).collect();
    let mut dirs = vec![std::path::PathBuf::from("src"), "proxy/src".into(), "ia/src".into()];
    while let Some(d) = dirs.pop() {
        for p in std::fs::read_dir(d).unwrap().flatten().map(|f| f.path()) {
            if p.is_dir() {
                dirs.push(p);
                continue;
            }
            let code = std::fs::read_to_string(&p).unwrap().replace("\r\n", "\n");
            let code: String = code.lines().filter(|l| !l.trim_start().starts_with("//")).collect::<Vec<_>>().join("\n");
            for r in rx.iter().filter_map(|r| Regex::new(r).ok()) {
                for c in r.captures_iter(&code).flatten() {
                    let raw = c.get(1).is_some_and(|m| m.as_str() == "r");
                    keys.insert(if raw { c[2].to_owned() } else { c[2].replace("\\\"", "\"").replace("\\\\", "\\") });
                }
            }
        }
    }
    keys
}

fn holes(s: &str) -> BTreeSet<String> {
    Regex::new(r"\{[a-z]+\}").unwrap().find_iter(s).flatten().map(|m| m.as_str().to_owned()).collect()
}

#[test]
fn language_files_match_the_code() {
    let keys = keys_in_code();
    assert!(keys.len() > 150, "{}", keys.len());
    let en = lang::all().iter().find(|l| l.code == "en").unwrap();
    let missing: Vec<_> = keys.iter().filter(|k| en.get(k).is_none()).collect();
    assert!(missing.is_empty(), "absents de en.json : {missing:#?}");
    for l in lang::all() {
        let unknown: Vec<_> = l.keys().filter(|k| !keys.contains(*k)).collect();
        assert!(unknown.is_empty(), "{}.json, clés inconnues du code : {unknown:#?}", l.code);
        for k in l.keys() {
            assert_eq!(holes(k), holes(l.get(k).unwrap()), "{}.json, {k}", l.code);
        }
    }
}

/// Seul test à changer la langue, qui est commune à tout le processus.
#[test]
fn switching_language_keeps_texts_reversible() {
    let ctx = egui::Context::default();
    let path = std::env::temp_dir().join(format!("caviar-lang-{}", std::process::id())).join("caviar.json");
    let mut app = App::new(&ctx, Store::load_from(path));
    let run = |app: &mut App| {
        for _ in 0..4 {
            let _ = ctx.run(egui::RawInput::default(), |c| app.frame(c));
        }
    };
    app.settings_mut().language = "fr".into();
    app.set_text(Side::Left, "user=marie".into(), None);
    run(&mut app);
    let french = app.workspace().right.clone();
    assert!(french.contains("NOTE : ce texte"), "{french}");
    assert_eq!(lang::count(0, "détection", "détections"), "0 détection");

    app.settings_mut().language = "en".into();
    run(&mut app);
    let english = app.workspace().right.clone();
    assert!(english.contains("NOTE: this text") && english.contains("Replacement values: USER_01."), "{english}");
    assert_eq!(lang::count(0, "détection", "détections"), "0 detections");
    // Une note française reste reconnue en anglais.
    app.set_text(Side::Right, french, None);
    run(&mut app);
    assert_eq!(app.workspace().left, "user=marie");
}
