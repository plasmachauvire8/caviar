fn main() {
    println!("cargo:rerun-if-changed=assets/caviar.ico");
    if std::env::var("CARGO_CFG_TARGET_OS").as_deref() == Ok("windows") {
        let mut r = winresource::WindowsResource::new();
        r.set_icon("assets/caviar.ico").set("FileDescription", "Caviar").set("ProductName", "Caviar");
        r.compile().expect("ressources Windows");
    }
}
