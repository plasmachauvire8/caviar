fn main() {
    println!("cargo:rerun-if-changed=assets/caviar.ico");
    if std::env::var("CARGO_CFG_TARGET_OS").as_deref() == Ok("windows") {
        // DLL cherchées dans System32 seulement, pas à côté de l'exécutable (0x800).
        println!("cargo:rustc-link-arg-bins=/DEPENDENTLOADFLAG:0x800");
        let mut r = winresource::WindowsResource::new();
        r.set_icon("assets/caviar.ico").set("FileDescription", "Caviar").set("ProductName", "Caviar");
        r.compile().expect("ressources Windows");
    }
}
