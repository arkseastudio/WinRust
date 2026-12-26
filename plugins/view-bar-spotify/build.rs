// O manifesto libera janelas filhas transparentes (o mouse do fundo 3D) e a escala certa em cada monitor.
fn main() {
    let dir = std::env::var("CARGO_MANIFEST_DIR").unwrap();
    println!("cargo:rerun-if-changed=app.manifest");
    println!("cargo:rustc-link-arg-bins=/MANIFEST:EMBED");
    // forward slash: lld-link accepts it on Windows, and a backslash breaks cross builds from Linux
    println!("cargo:rustc-link-arg-bins=/MANIFESTINPUT:{dir}/app.manifest");
}
