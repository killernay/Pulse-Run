fn main() {
    // The target this crate is compiled for: the host when it is a build-dependency, the
    // test target when it is a dev-dependency.
    println!(
        "cargo:rustc-env=ASSETS_COMPILED_FOR={}",
        std::env::var("TARGET").unwrap_or_default()
    );
}
