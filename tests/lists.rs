//! Export et import des listes d'un espace.
use caviar::engine::detectors::Detector;
use caviar::engine::validate::Check;
use caviar::engine::Keyword;
use caviar::lists;
use caviar::model::Workspace;

fn filled() -> Workspace {
    let mut w = Workspace::new("A");
    w.keywords.push(Keyword { find: "acme".into(), replace: "CLIENT_01".into(), on: true });
    w.keywords.push(Keyword { find: "atlas".into(), replace: String::new(), on: false });
    w.detectors.push(Detector {
        id: "perso-1".into(),
        name: "Contrat".into(),
        pattern: r"CTR-\d+".into(),
        token: "CONTRAT_{n}".into(),
        check: Check::None,
        on: true,
        builtin: false,
    });
    w
}

#[test]
fn round_trip_merges_without_duplicates() {
    let json = lists::export(&filled());
    assert!(!json.contains("Email"), "les détections intégrées ne sont pas exportées");

    let mut w = Workspace::new("B");
    let builtin = w.detectors.len();
    w.keywords.push(Keyword { find: "acme".into(), replace: "MOI".into(), on: true });
    assert_eq!(lists::import(&json, &mut w), Ok((1, 1)));
    assert_eq!(w.keywords[0].replace, "MOI", "l'existant reste tel quel");
    assert_eq!((w.keywords[1].find.as_str(), w.keywords[1].on), ("atlas", false));
    assert_eq!((w.detectors.len(), w.detectors[builtin].token.as_str()), (builtin + 1, "CONTRAT_{n}"));
    assert_eq!(lists::import(&format!("\u{feff}{json}"), &mut w), Ok((0, 0)));
}

#[test]
fn invalid_file_changes_nothing() {
    let good = r#"{"find":"nouveau"}"#;
    for bad in [
        "pas du json".to_owned(),
        "{}".to_owned(),
        r#"{"version":1,"workspaces":[]}"#.to_owned(),
        r#"{"caviar_lists":2}"#.to_owned(),
        format!(r#"{{"caviar_lists":1,"keywords":[{good},{{"find":" "}}]}}"#),
        format!(r#"{{"caviar_lists":1,"keywords":[{good}],"patterns":[{{"name":"x","pattern":"("}}]}}"#),
        format!(r#"{{"caviar_lists":1,"keywords":[{good}],"patterns":[{{"name":"x","pattern":"a*"}}]}}"#),
        format!(r#"{{"caviar_lists":1,"keywords":[{good}],"patterns":[{{"name":"","pattern":"a"}}]}}"#),
    ] {
        let mut w = filled();
        let before = (w.keywords.clone(), w.detectors.clone());
        assert!(lists::import(&bad, &mut w).is_err(), "{bad}");
        assert_eq!((w.keywords, w.detectors), before, "{bad}");
    }
}
