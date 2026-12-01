//! Files bundled with Pulse Run for reading check-up reports on the device, downloaded once
//! from pinned URLs and checked against pinned SHA-256 digests:
//!
//! - the OpenThai2.2-OCR-Text ONNX models (iApp, Apache-2.0; Hugging Face revision
//!   [`MODEL_REVISION`]) with their `NOTICE`, for every target;
//! - PDFium (`bblanchon/pdfium-binaries` release [`PDFIUM_RELEASE`]) as a shared library for
//!   the target;
//! - on Intel Macs only, the ONNX Runtime shared library from Microsoft's PyPI wheel. The
//!   other targets link ONNX Runtime statically through `ort`'s prebuilt binaries, which do
//!   not exist for `x86_64-apple-darwin`.
//!
//! Files land in `<workspace>/target/pulse-assets/` (see [`ensure`]). `src-tauri/build.rs`
//! copies them into `src-tauri/resources/` for bundling ([`stage`]); `labscan`'s tests read
//! them from the cache. Nothing here runs in the app.

use std::fs::{self, File};
use std::io::{self, Read, Write};
use std::path::{Path, PathBuf};

use sha2::{Digest, Sha256};

/// Directory (inside the resources and the cache) holding the OCR models.
pub const MODELS_DIR: &str = "ocr";
/// Directory (inside the resources) holding the target's native libraries.
pub const NATIVE_DIR: &str = "native";
/// The target triple this crate was compiled for (the host when used from a build script or
/// a test).
pub const COMPILED_FOR: &str = env!("ASSETS_COMPILED_FOR");

/// Hugging Face commit of `iapp/OpenThai2.2-OCR-Text-20261127`.
pub const MODEL_REVISION: &str = "81237a7e44cee9588ca31bea0f0abdf0653adcb1";
const MODEL_REPO: &str = "https://huggingface.co/iapp/OpenThai2.2-OCR-Text-20261127/resolve";
/// `(file, sha256)`, digests from the repository's `SHA256SUMS`.
const MODEL_FILES: &[(&str, &str)] = &[
    ("det.onnx", "193bab7a04fca699a6c82e6abb5b81bdb28177f0abd4062552b04908dafb19f8"),
    ("rec.onnx", "82ec89533346faadcb30df96703dad2dd7521de65709e60d83fd9745b8968124"),
    ("rec2.onnx", "6ec0f96f5ade665fc7eb33a9800ed055bc220870cbf963cf97c4750e64cd27ce"),
    ("judge9.onnx", "8e421711f75ecdfa974677f0b76e0771af6cd64170bde0b299c7fe02343e242a"),
    ("rec_dict.txt", "259ef2636cec0eeae225ae9fd9a63fa9305285650c22d7ec34fe8a82b24c2f1a"),
    ("NOTICE", "bf146b77496b7893d28a5900dc7286631c767429240b61ba04aa1d495a86168d"),
];

/// PDFium build matching `pdfium-render`'s `pdfium_latest` (= `pdfium_8125`) API.
pub const PDFIUM_RELEASE: &str = "chromium/8125";
const PDFIUM_URL: &str = "https://github.com/bblanchon/pdfium-binaries/releases/download";

/// ONNX Runtime 1.23.2, the last release Microsoft published for Intel Macs.
const ORT_X64_MAC_WHEEL: &str = "https://files.pythonhosted.org/packages/fe/f9/2d49ca491c6a986acce9f1d1d5fc2099108958cc1710c28e89a032c9cfe9/onnxruntime-1.23.2-cp313-cp313-macosx_13_0_x86_64.whl";
const ORT_X64_MAC_WHEEL_SHA: &str =
    "162f4ca894ec3de1a6fd53589e511e06ecdc3ff646849b62a9da7489dee9ce95";
/// File name of the ONNX Runtime library in [`NATIVE_DIR`] (Intel Macs only).
pub const ORT_DYLIB: &str = "libonnxruntime.dylib";

enum Archive {
    TarGz,
    Zip,
}

/// One file extracted from a pinned archive.
struct NativeFile {
    url: String,
    sha256: &'static str,
    archive: Archive,
    member: &'static str,
    /// Name in [`NATIVE_DIR`].
    name: &'static str,
}

fn pdfium(asset: &str, sha256: &'static str, member: &'static str, name: &'static str) -> NativeFile {
    NativeFile {
        url: format!("{PDFIUM_URL}/{PDFIUM_RELEASE}/{asset}"),
        sha256,
        archive: Archive::TarGz,
        member,
        name,
    }
}

/// The native libraries bundled for `target`; empty for targets without prebuilt PDFium.
fn native_files(target: &str) -> Vec<NativeFile> {
    match target {
        "aarch64-apple-darwin" => vec![pdfium(
            "pdfium-mac-arm64.tgz",
            "4939bd935ac83ddc09a3a4f038bc43a19cea1660316a3667f26cb07a070e139d",
            "lib/libpdfium.dylib",
            "libpdfium.dylib",
        )],
        "x86_64-apple-darwin" => vec![
            pdfium(
                "pdfium-mac-x64.tgz",
                "8a5193535b80c7215d8932f6647ae5097465b6dba2811602c21e120c2af112b0",
                "lib/libpdfium.dylib",
                "libpdfium.dylib",
            ),
            NativeFile {
                url: ORT_X64_MAC_WHEEL.into(),
                sha256: ORT_X64_MAC_WHEEL_SHA,
                archive: Archive::Zip,
                member: "onnxruntime/capi/libonnxruntime.1.23.2.dylib",
                name: ORT_DYLIB,
            },
        ],
        "x86_64-pc-windows-msvc" => vec![pdfium(
            "pdfium-win-x64.tgz",
            "9a964261760cff52570aabf038ab346d3a5034dd8b30d0d5fe8861235d356b8b",
            "bin/pdfium.dll",
            "pdfium.dll",
        )],
        "x86_64-unknown-linux-gnu" => vec![pdfium(
            "pdfium-linux-x64.tgz",
            "e1c3ce6e270cb5e0c20816b379ad9f2c1309972697c505f508de92bf5e7d6659",
            "lib/libpdfium.so",
            "libpdfium.so",
        )],
        _ => Vec::new(),
    }
}

/// Where the downloaded files live.
#[derive(Debug, Clone)]
pub struct Layout {
    /// The OCR models (`det.onnx`, `rec.onnx`, …).
    pub models: PathBuf,
    /// The target's native libraries (may be empty).
    pub native: PathBuf,
}

/// `<workspace>/target/pulse-assets`.
pub fn cache_root() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("../../target/pulse-assets")
}

/// Downloads (once) and verifies the models and `target`'s native libraries.
pub fn ensure(target: &str) -> Result<Layout, String> {
    let root = cache_root();
    let layout = Layout {
        models: root.join(MODELS_DIR),
        native: root.join(target).join(NATIVE_DIR),
    };
    fs::create_dir_all(&layout.models).map_err(|e| io_err(&layout.models, e))?;
    fs::create_dir_all(&layout.native).map_err(|e| io_err(&layout.native, e))?;
    for (file, sha) in MODEL_FILES {
        let dest = layout.models.join(file);
        if !dest.exists() {
            let url = format!("{MODEL_REPO}/{MODEL_REVISION}/{file}");
            download(&url, sha, &dest)?;
        }
    }
    for f in native_files(target) {
        let dest = layout.native.join(f.name);
        if dest.exists() {
            continue;
        }
        let archive = root.join("downloads").join(f.sha256);
        if !archive.exists() {
            download(&f.url, f.sha256, &archive)?;
        }
        extract(&archive, &f, &dest)?;
    }
    Ok(layout)
}

/// [`ensure`], then replaces `dest/ocr` and `dest/native` with copies of the files and
/// returns the copies' paths.
///
/// Each copy's modification time is set a little in the past, so a build script that
/// watches the copies (`cargo:rerun-if-changed`) does not see its own writes as changes,
/// while a build for another target that restaged them in between still does.
pub fn stage(target: &str, dest: &Path) -> Result<Vec<PathBuf>, String> {
    let layout = ensure(target)?;
    let stamp = std::time::SystemTime::now() - std::time::Duration::from_secs(10);
    let mut staged = Vec::new();
    for (from, to) in [
        (&layout.models, dest.join(MODELS_DIR)),
        (&layout.native, dest.join(NATIVE_DIR)),
    ] {
        if to.exists() {
            fs::remove_dir_all(&to).map_err(|e| io_err(&to, e))?;
        }
        fs::create_dir_all(&to).map_err(|e| io_err(&to, e))?;
        for entry in fs::read_dir(from).map_err(|e| io_err(from, e))? {
            let path = entry.map_err(|e| io_err(from, e))?.path();
            if !path.is_file() || path.extension().is_some_and(|e| e == "part") {
                continue;
            }
            let copy = to.join(path.file_name().unwrap_or_default());
            fs::copy(&path, &copy).map_err(|e| io_err(&copy, e))?;
            File::options()
                .write(true)
                .open(&copy)
                .and_then(|f| f.set_modified(stamp))
                .map_err(|e| io_err(&copy, e))?;
            staged.push(copy);
        }
    }
    Ok(staged)
}

fn io_err(path: &Path, e: io::Error) -> String {
    format!("{}: {e}", path.display())
}

fn sha256_hex(bytes: &[u8]) -> String {
    Sha256::digest(bytes)
        .iter()
        .map(|b| format!("{b:02x}"))
        .collect()
}

/// Writes `bytes` to `dest` through a temporary file, so concurrent builds and tests never
/// see a partial file. `prepare` runs on the temporary file before the rename.
fn write_atomic(
    dest: &Path,
    bytes: &[u8],
    prepare: impl FnOnce(&Path) -> Result<(), String>,
) -> Result<(), String> {
    if let Some(dir) = dest.parent() {
        fs::create_dir_all(dir).map_err(|e| io_err(dir, e))?;
    }
    static NEXT: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);
    let n = NEXT.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
    let tmp = dest.with_extension(format!("{}-{n}.part", std::process::id()));
    let mut f = File::create(&tmp).map_err(|e| io_err(&tmp, e))?;
    f.write_all(bytes).map_err(|e| io_err(&tmp, e))?;
    drop(f);
    prepare(&tmp)?;
    fs::rename(&tmp, dest).map_err(|e| io_err(dest, e))
}

fn download(url: &str, sha256: &str, dest: &Path) -> Result<(), String> {
    let mut bytes = Vec::new();
    ureq::get(url)
        .call()
        .map_err(|e| format!("download {url}: {e}"))?
        .into_body()
        .into_reader()
        .read_to_end(&mut bytes)
        .map_err(|e| format!("download {url}: {e}"))?;
    let got = sha256_hex(&bytes);
    if got != sha256 {
        return Err(format!(
            "download {url}: SHA-256 {got} does not match the pinned {sha256}"
        ));
    }
    write_atomic(dest, &bytes, |_| Ok(()))
}

fn extract(archive: &Path, f: &NativeFile, dest: &Path) -> Result<(), String> {
    let file = File::open(archive).map_err(|e| io_err(archive, e))?;
    let mut bytes = Vec::new();
    match f.archive {
        Archive::TarGz => {
            let mut tar = tar::Archive::new(flate2::read::GzDecoder::new(file));
            let mut found = false;
            for entry in tar.entries().map_err(|e| io_err(archive, e))? {
                let mut entry = entry.map_err(|e| io_err(archive, e))?;
                let path = entry.path().map_err(|e| io_err(archive, e))?;
                if path.to_string_lossy().trim_start_matches("./") == f.member {
                    entry
                        .read_to_end(&mut bytes)
                        .map_err(|e| io_err(archive, e))?;
                    found = true;
                    break;
                }
            }
            if !found {
                return Err(format!("{} not found in {}", f.member, f.url));
            }
        }
        Archive::Zip => {
            let mut zip = zip::ZipArchive::new(file).map_err(|e| format!("{}: {e}", f.url))?;
            zip.by_name(f.member)
                .map_err(|e| format!("{} in {}: {e}", f.member, f.url))?
                .read_to_end(&mut bytes)
                .map_err(|e| io_err(archive, e))?;
        }
    }
    let identifier = dest
        .file_stem()
        .map(|s| s.to_string_lossy().into_owned())
        .filter(|_| dest.extension().is_some_and(|e| e == "dylib"));
    write_atomic(dest, &bytes, |tmp| match &identifier {
        Some(id) => sign_for_macos(tmp, id),
        None => Ok(()),
    })
}

/// Ad-hoc signs a Mach-O library so the signed app bundle may load it (no-op off macOS
/// hosts, which cannot build macOS bundles anyway).
fn sign_for_macos(path: &Path, identifier: &str) -> Result<(), String> {
    if !cfg!(target_os = "macos") {
        return Ok(());
    }
    let status = std::process::Command::new("codesign")
        .args(["--force", "--sign", "-", "--identifier", identifier])
        .arg(path)
        .stderr(std::process::Stdio::null())
        .status()
        .map_err(|e| format!("codesign {}: {e}", path.display()))?;
    if status.success() {
        Ok(())
    } else {
        Err(format!("codesign {} failed", path.display()))
    }
}
