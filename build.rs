/// Intègre chaque `lang/<code>.json` : en déposer un suffit à ajouter une langue.
fn embed_languages() {
    println!("cargo:rerun-if-changed=lang");
    let dir = std::path::Path::new(&std::env::var("CARGO_MANIFEST_DIR").unwrap()).join("lang");
    let mut files: Vec<_> = std::fs::read_dir(&dir).unwrap().flatten().map(|f| f.path()).collect();
    files.retain(|p| p.extension().is_some_and(|e| e == "json"));
    files.sort();
    let items: String = files
        .iter()
        .map(|p| format!("({:?}, include_str!({:?})),", p.file_stem().unwrap().to_str().unwrap(), p.to_str().unwrap()))
        .collect();
    let code = format!("const EMBEDDED: &[(&str, &str)] = &[{items}];");
    std::fs::write(std::path::Path::new(&std::env::var("OUT_DIR").unwrap()).join("langs.rs"), code).unwrap();
}

fn main() {
    embed_languages();
    println!("cargo:rerun-if-changed=assets/caviar.ico");
    if std::env::var("CARGO_CFG_TARGET_OS").as_deref() == Ok("windows") {
        // DLL cherchées dans System32 seulement, pas à côté de l'exécutable (0x800).
        println!("cargo:rustc-link-arg-bins=/DEPENDENTLOADFLAG:0x800");
        let mut r = winresource::WindowsResource::new();
        r.set_icon("assets/caviar.ico").set("FileDescription", "Caviar").set("ProductName", "Caviar");
        r.compile().expect("ressources Windows");
    }
}
