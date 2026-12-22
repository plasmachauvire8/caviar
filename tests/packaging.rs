//! Politique de signature et manifeste winget : cohérents entre eux et avec le projet.
use std::path::Path;

fn read(path: &str) -> String {
    std::fs::read_to_string(path).unwrap().replace("\r\n", "\n")
}

#[test]
fn signing_policy_is_complete_and_linked() {
    let policy = read("CODE_SIGNING.md");
    for needed in [
        "# Code signing policy",
        "Free code signing provided by [SignPath.io](https://about.signpath.io), certificate by [SignPath Foundation](https://signpath.org)",
        "Authors",
        "Reviewers",
        "Approvers",
        "multi-factor authentication",
        "will not transfer any information to other networked systems",
    ] {
        assert!(policy.contains(needed), "{needed}");
    }
    for readme in ["README.md", "README.fr.md"] {
        assert!(read(readme).contains("[Code signing policy](CODE_SIGNING.md)"), "{readme}");
    }
}

#[test]
fn winget_manifests_agree() {
    let root = Path::new("winget/manifests/r/RomainChauvire/Caviar");
    let versions: Vec<_> = std::fs::read_dir(root).unwrap().flatten().collect();
    assert!(!versions.is_empty());
    for dir in versions {
        let version = dir.file_name().into_string().unwrap();
        for file in ["yaml", "installer.yaml", "locale.en-US.yaml"] {
            let text = read(&format!("{}/RomainChauvire.Caviar.{file}", dir.path().display()));
            for line in ["PackageIdentifier: RomainChauvire.Caviar".to_owned(), format!("PackageVersion: {version}")] {
                assert!(text.lines().any(|l| l == line), "{version} {file} : {line}");
            }
        }
        let installer = read(&format!("{}/RomainChauvire.Caviar.installer.yaml", dir.path().display()));
        assert!(installer.contains(&format!("/releases/download/v{version}/Caviar.exe")));
        let hash = installer.split("InstallerSha256: ").nth(1).and_then(|s| s.lines().next()).unwrap();
        assert!(hash.len() == 64 && hash.chars().all(|c| c.is_ascii_hexdigit()), "{hash}");
    }
}

/// caviar-ia.exe est publié avec Caviar : même version, et bien dans la version.
#[test]
fn caviar_ia_ships_with_the_release() {
    let version = |path: &str| read(path).lines().find_map(|l| l.strip_prefix("version = ").map(str::to_owned)).unwrap();
    assert_eq!(version("ia/Cargo.toml"), version("Cargo.toml"));
    let workflow = read(".github/workflows/build.yml");
    for needed in ["dist\\caviar-ia.exe dist\\caviar-ia.exe.sha256", "Copy-Item target\\release\\caviar-ia.exe"] {
        assert!(workflow.contains(needed), "{needed}");
    }
    assert!(read("CODE_SIGNING.md").contains("`caviar-ia.exe`"));
}
