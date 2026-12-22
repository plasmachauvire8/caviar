fn main() {
    println!("cargo:rerun-if-changed=../assets/caviar.ico");
    if std::env::var("CARGO_CFG_TARGET_OS").as_deref() == Ok("windows") {
        // DLL cherchées dans System32 seulement, comme pour les autres exécutables.
        // onnxruntime.dll est chargée à part, par son chemin complet.
        println!("cargo:rustc-link-arg-bins=/DEPENDENTLOADFLAG:0x800");
        // Nom de produit et version de Caviar, comme Caviar.exe et caviar-cli.exe.
        let mut r = winresource::WindowsResource::new();
        r.set_icon("../assets/caviar.ico").set("FileDescription", "Caviar IA").set("ProductName", "Caviar");
        r.compile().expect("ressources Windows");
    }
}
