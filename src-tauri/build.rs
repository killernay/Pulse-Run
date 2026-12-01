fn main() {
    // The OCR models and this target's native libraries (PDFium; ONNX Runtime on Intel Macs)
    // are downloaded once, checked against pinned SHA-256 digests, and staged in
    // `resources/` for `bundle.resources` (see crates/assets).
    let target = std::env::var("TARGET").expect("TARGET");
    let dir = std::path::Path::new(&std::env::var("CARGO_MANIFEST_DIR").expect("manifest dir"))
        .join("resources");
    match assets::stage(&target, &dir) {
        Ok(files) => {
            for f in files {
                println!("cargo:rerun-if-changed={}", f.display());
            }
        }
        Err(e) => panic!("staging the bundled OCR and PDF engines failed: {e}"),
    }
    tauri_build::build()
}
