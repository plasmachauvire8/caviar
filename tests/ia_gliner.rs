//! Avec le vrai modèle, s'il est là : CAVIAR_GLINER=<dossier> cargo test -p caviar-ia -- --ignored
use caviar::ia::gliner::{Gliner, DEFAULT_THRESHOLD};

#[test]
#[ignore = "demande le modèle GLiNER (CAVIAR_GLINER)"]
fn the_model_finds_names_and_skips_system_accounts() {
    let dir = std::env::var_os("CAVIAR_GLINER").expect("CAVIAR_GLINER : dossier du modèle");
    let mut g = Gliner::new(dir.as_ref(), DEFAULT_THRESHOLD, 2).unwrap();
    let text = "Compte rendu : Sophie Lambert (Transports Morel) signale une panne à Montauban.\n\
                2026-03-12 08:14:02 zeus sshd[2211]: Failed password for mlefevre from 10.20.4.7 port 51122\n\
                2026-03-12 08:15:40 zeus CRON[981]: session opened for user root\n\
                2026-03-12 08:15:41 zeus CRON[982]: session opened for user root\n";
    let found: Vec<String> = g.find(text).unwrap().into_iter().map(|f| f.value).collect();
    for name in ["Sophie Lambert", "Transports Morel", "Montauban"] {
        assert!(found.iter().any(|f| f == name), "{name} manque : {found:?}");
    }
    // Machines et comptes, moins sûrs : l'un des deux au moins.
    assert!(found.iter().any(|f| f == "zeus" || f == "mlefevre"), "{found:?}");
    assert!(!found.iter().any(|f| f.contains("root")), "{found:?}");
    assert!(found.iter().all(|f| text.contains(f.as_str())), "{found:?}");
}

#[test]
fn a_missing_model_is_explained() {
    let err = Gliner::new("dossier-absent".as_ref(), DEFAULT_THRESHOLD, 0).err().unwrap();
    assert!(err.contains("model.onnx"), "{err}");
}
