//! La ligne de commande, lancée comme le ferait un script.
use std::io::Write;
use std::path::{Path, PathBuf};
use std::process::{Command, Output, Stdio};

fn folder(name: &str) -> PathBuf {
    let d = std::env::temp_dir().join(format!("caviar-cli-{name}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&d);
    std::fs::create_dir_all(&d).unwrap();
    d
}

fn cli(dir: &Path, args: &[&str], input: &str) -> Output {
    let mut c = Command::new(env!("CARGO_BIN_EXE_caviar-cli"));
    c.current_dir(dir).args(args).stdin(Stdio::piped()).stdout(Stdio::piped()).stderr(Stdio::piped());
    let mut child = c.spawn().unwrap();
    // Un refus peut fermer l'entrée avant la fin de l'écriture.
    let _ = child.stdin.take().unwrap().write_all(input.as_bytes());
    child.wait_with_output().unwrap()
}

fn text(dir: &Path, name: &str) -> String {
    std::fs::read_to_string(dir.join(name)).unwrap()
}

#[test]
fn batch_shares_one_mapping_and_restores() {
    let d = folder("batch");
    let a = "Dec 21 10:02:11 srv-prod app: user=marie from 10.1.2.3 for acme\r\n";
    let b = "user=marie again\n";
    std::fs::write(d.join("a.log"), a).unwrap();
    std::fs::write(d.join("b.log"), b).unwrap();
    std::fs::write(d.join("lists.json"), r#"{"caviar_lists":1,"keywords":[{"find":"acme","replace":"CLIENT_01"}]}"#).unwrap();

    let r = cli(&d, &["anonymize", "--lists", "lists.json", "--map", "m.bin", "--no-note", "-o", "out", "a.log", "b.log"], "");
    assert!(r.status.success(), "{}", String::from_utf8_lossy(&r.stderr));
    let (ra, rb) = (text(&d, "out/a.log"), text(&d, "out/b.log"));
    assert!(ra.contains("user=USER_01") && ra.contains("CLIENT_01") && ra.ends_with("\r\n"), "{ra}");
    assert!(!ra.contains("10.1.2.3") && rb == "user=USER_01 again\n", "{rb}");
    let map = std::fs::read(d.join("m.bin")).unwrap();
    assert!(!map.windows(5).any(|w| w == b"marie"), "correspondances en clair");

    let r = cli(&d, &["restore", "--lists", "lists.json", "--map", "m.bin", "-o", "back", "out/a.log", "out/b.log"], "");
    assert!(r.status.success(), "{}", String::from_utf8_lossy(&r.stderr));
    assert_eq!((text(&d, "back/a.log").as_str(), text(&d, "back/b.log").as_str()), (a, b));

    // Rien n'est écrasé sans --force, et jamais l'original.
    std::fs::write(d.join("out/b.log"), "précieux").unwrap();
    let r = cli(&d, &["anonymize", "-o", "out", "a.log", "b.log"], "");
    assert_eq!((r.status.code(), text(&d, "out/b.log").as_str()), (Some(1), "précieux"));
    let r = cli(&d, &["anonymize", "--force", "-o", ".", "a.log"], "");
    assert_eq!((r.status.code(), text(&d, "a.log").as_str()), (Some(1), a));
    std::fs::remove_dir_all(d).unwrap();
}

#[test]
fn pipes_and_refusals() {
    let d = folder("pipe");
    let r = cli(&d, &["anonymize", "--no-note"], "mail jean@acme.fr\n");
    assert_eq!(String::from_utf8_lossy(&r.stdout), "mail user01@mail.example\n");

    for args in [&["anonymize", "--pin=1234"][..], &["anonymize", "--pin", "1234"], &["restore"], &["anonymize", "a", "b"], &[]] {
        let r = cli(&d, args, "");
        let err = String::from_utf8_lossy(&r.stderr);
        assert_eq!(r.status.code(), Some(2), "{args:?} {err}");
        assert!(!err.contains("1234"), "{err}");
    }
    let r = cli(&d, &["anonymize", "--lists", "absent.json"], "x");
    assert_eq!(r.status.code(), Some(1));
    assert!(r.stdout.is_empty());
    std::fs::remove_dir_all(d).unwrap();
}
