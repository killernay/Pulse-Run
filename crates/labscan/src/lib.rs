//! Reads a check-up report (photo or PDF) on the device. Nothing here touches the network.
//!
//! - PDFs: each page's text layer is used when it has readable text (legacy Thai PUA tone
//!   marks mapped back, [`pua`]); pages without one are rendered and read by OCR.
//! - Photos (JPEG, PNG; HEIC on macOS) are read by OCR: OpenThai2.2-OCR-Text (iApp,
//!   Apache-2.0) through `oar-ocr` on ONNX Runtime ([`ocr`]).
//! - [`redact::results_only`] keeps only the results table: what may be sent to AI.
//!
//! Engines live in the app's resource directory ([`Resources`]): the models in `ocr/`, the
//! PDFium library (and on Intel Macs the ONNX Runtime library) in `native/`.

pub mod ocr;
mod pdf;
pub mod pua;
pub mod redact;

use std::io::Cursor;
use std::path::{Path, PathBuf};

use image::{DynamicImage, ImageDecoder, ImageReader, RgbImage};
use serde::Serialize;

/// Longest side of the page images returned for display.
const DISPLAY_MAX_SIDE: u32 = 1400;
/// Longest side photos are reduced to before OCR (the detector works at 1280).
const OCR_MAX_SIDE: u32 = 2400;
/// Pages read from one PDF; check-up reports have a few.
pub const MAX_PAGES: usize = 8;

#[derive(Debug, thiserror::Error)]
pub enum Error {
    /// Not a PDF, JPEG, PNG or (macOS) HEIC file.
    #[error("unsupported file type: {0}")]
    Unsupported(String),
    #[error("io: {0}")]
    Io(#[from] std::io::Error),
    /// The file could not be decoded as an image.
    #[error("image: {0}")]
    Image(String),
    /// PDFium is missing or could not read the PDF.
    #[error("pdf: {0}")]
    Pdf(String),
    /// The OCR engine is missing or failed.
    #[error("ocr: {0}")]
    Ocr(String),
}

pub type Result<T, E = Error> = std::result::Result<T, E>;

/// Where the bundled engines are.
#[derive(Debug, Clone)]
pub struct Resources {
    /// OpenThai models (`det.onnx`, `rec.onnx`, `rec2.onnx`, `judge9.onnx`, `rec_dict.txt`).
    pub models: PathBuf,
    /// `libpdfium.dylib` / `pdfium.dll` / `libpdfium.so` (and on Intel Macs
    /// `libonnxruntime.dylib`).
    pub native: PathBuf,
}

impl Resources {
    /// The layout `src-tauri` bundles: `<dir>/ocr` and `<dir>/native`.
    pub fn in_dir(dir: &Path) -> Self {
        Self {
            models: dir.join("ocr"),
            native: dir.join("native"),
        }
    }
}

/// How the text was read.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum Method {
    /// Every page came from the PDF's text layer.
    TextLayer,
    /// At least one page was read by OCR.
    Ocr,
}

/// One page as shown beside the review table.
#[derive(Debug, Clone, Serialize)]
pub struct Page {
    /// JPEG, longest side at most [`DISPLAY_MAX_SIDE`].
    #[serde(skip)]
    pub jpeg: Vec<u8>,
    pub width: u32,
    pub height: u32,
}

/// One line of text with its place on the page.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct Line {
    /// Index into [`Report::pages`].
    pub page: usize,
    /// Cells separated by tabs.
    pub text: String,
    /// `[x, y, width, height]` as fractions of the page (top-left origin).
    pub bbox: [f32; 4],
}

/// Everything read from one report.
#[derive(Debug, Clone, Serialize)]
pub struct Report {
    pub method: Method,
    pub pages: Vec<Page>,
    /// Pages in the PDF beyond [`MAX_PAGES`] that were not read.
    pub pages_skipped: usize,
    pub lines: Vec<Line>,
    /// All lines (the local text the user may copy from).
    pub text: String,
    /// [`redact::results_only`] of `text`: exactly what may be sent to AI.
    pub ai_text: String,
}

/// File types [`read_report`] accepts (lower-case extensions).
pub fn supported_extensions() -> &'static [&'static str] {
    if cfg!(target_os = "macos") {
        &["pdf", "jpg", "jpeg", "png", "heic", "heif"]
    } else {
        &["pdf", "jpg", "jpeg", "png"]
    }
}

/// Reads a report from `path`.
pub fn read_report(path: &Path, res: &Resources) -> Result<Report> {
    let ext = path
        .extension()
        .and_then(|e| e.to_str())
        .map(str::to_ascii_lowercase)
        .unwrap_or_default();
    if !supported_extensions().contains(&ext.as_str()) {
        return Err(Error::Unsupported(ext));
    }
    let (pages, pages_skipped) = if ext == "pdf" {
        pdf::read(path, res)?
    } else {
        let img = load_photo(path, &ext)?;
        let lines = ocr::read_pages(res, vec![img.clone()])?.remove(0);
        (vec![(img, lines, true)], 0)
    };
    Ok(assemble(pages, pages_skipped))
}

/// Combines per-page images and lines into a [`Report`]. `ocr` marks pages read by OCR.
fn assemble(pages: Vec<(RgbImage, Vec<(String, [f32; 4])>, bool)>, pages_skipped: usize) -> Report {
    let method = if pages.iter().any(|(_, _, ocr)| *ocr) {
        Method::Ocr
    } else {
        Method::TextLayer
    };
    let mut lines = Vec::new();
    let mut out_pages = Vec::new();
    for (i, (img, page_lines, _)) in pages.into_iter().enumerate() {
        lines.extend(page_lines.into_iter().map(|(text, bbox)| Line {
            page: i,
            text,
            bbox,
        }));
        out_pages.push(display_page(&img));
    }
    let text = lines
        .iter()
        .map(|l| l.text.as_str())
        .collect::<Vec<_>>()
        .join("\n");
    Report {
        method,
        pages: out_pages,
        pages_skipped,
        ai_text: redact::results_only(&text),
        lines,
        text,
    }
}

fn display_page(img: &RgbImage) -> Page {
    let img = DynamicImage::ImageRgb8(img.clone());
    let img = if img.width().max(img.height()) > DISPLAY_MAX_SIDE {
        img.resize(
            DISPLAY_MAX_SIDE,
            DISPLAY_MAX_SIDE,
            image::imageops::FilterType::Triangle,
        )
    } else {
        img
    };
    let mut jpeg = Vec::new();
    // Encoding an in-memory RGB image cannot fail; an empty image just shows no page.
    let _ = img
        .to_rgb8()
        .write_to(&mut Cursor::new(&mut jpeg), image::ImageFormat::Jpeg);
    Page {
        jpeg,
        width: img.width(),
        height: img.height(),
    }
}

/// Decodes a photo, applying its EXIF orientation. HEIC is converted with macOS's `sips`.
fn load_photo(path: &Path, ext: &str) -> Result<RgbImage> {
    if ext == "heic" || ext == "heif" {
        let dir = tempfile::tempdir()?;
        let out = dir.path().join("photo.jpg");
        let status = std::process::Command::new("/usr/bin/sips")
            .args(["-s", "format", "jpeg"])
            .arg(path)
            .arg("--out")
            .arg(&out)
            .stdout(std::process::Stdio::null())
            .stderr(std::process::Stdio::null())
            .status()?;
        if !status.success() {
            return Err(Error::Image("HEIC conversion failed".into()));
        }
        return decode(&out);
    }
    decode(path)
}

fn decode(path: &Path) -> Result<RgbImage> {
    let bad = |e: image::ImageError| Error::Image(e.to_string());
    let mut decoder = ImageReader::open(path)?
        .with_guessed_format()?
        .into_decoder()
        .map_err(bad)?;
    let orientation = decoder.orientation().map_err(bad)?;
    let mut img = DynamicImage::from_decoder(decoder).map_err(bad)?;
    img.apply_orientation(orientation);
    if img.width().max(img.height()) > OCR_MAX_SIDE {
        img = img.resize(OCR_MAX_SIDE, OCR_MAX_SIDE, image::imageops::FilterType::Lanczos3);
    }
    Ok(img.to_rgb8())
}

/// A line: text and `[x, y, w, h]`.
type Boxed = (String, [f32; 4]);

/// Groups boxes in page units (top-left origin) into reading-order lines: a box joins the
/// current line when its vertical centre falls inside the line's band.
fn group_lines(mut boxes: Vec<Boxed>) -> Vec<Boxed> {
    boxes.retain(|(t, b)| !t.trim().is_empty() && b[3] > 0.0);
    boxes.sort_by(|a, b| (a.1[1] + a.1[3] / 2.0).total_cmp(&(b.1[1] + b.1[3] / 2.0)));
    let mut rows: Vec<Vec<Boxed>> = Vec::new();
    for item in boxes {
        let centre = item.1[1] + item.1[3] / 2.0;
        let joins = rows.last().is_some_and(|row| {
            let (top, bottom) = row
                .iter()
                .fold((f32::MAX, f32::MIN), |(t, b), (_, r)| (t.min(r[1]), b.max(r[1] + r[3])));
            (centre - (top + bottom) / 2.0).abs() <= ((bottom - top) * 0.5).max(item.1[3] * 0.5)
        });
        match rows.last_mut() {
            Some(row) if joins => row.push(item),
            _ => rows.push(vec![item]),
        }
    }
    rows.into_iter().map(join_row).collect()
}

/// Joins one line's boxes (page units) left to right: a tab between cells further apart than
/// about one character height, a space otherwise. Returns the text and the union box.
fn join_row(mut row: Vec<Boxed>) -> Boxed {
    row.sort_by(|a, b| a.1[0].total_cmp(&b.1[0]));
    let mut text = String::new();
    let (mut x0, mut y0, mut x1, mut y1) = (f32::MAX, f32::MAX, f32::MIN, f32::MIN);
    let mut prev_right: Option<f32> = None;
    for (t, b) in &row {
        if let Some(right) = prev_right {
            text.push(if b[0] - right > b[3] * 0.9 { '\t' } else { ' ' });
        }
        text.push_str(t.trim());
        prev_right = Some(b[0] + b[2]);
        x0 = x0.min(b[0]);
        y0 = y0.min(b[1]);
        x1 = x1.max(b[0] + b[2]);
        y1 = y1.max(b[1] + b[3]);
    }
    (text, [x0, y0, x1 - x0, y1 - y0])
}

/// `bbox` in page units → fractions of a `w` × `h` page.
fn normalize((text, b): Boxed, w: f32, h: f32) -> Boxed {
    (text, [b[0] / w, b[1] / h, b[2] / w, b[3] / h])
}

#[cfg(test)]
mod tests {
    use super::{group_lines, normalize};

    #[test]
    fn boxes_group_into_rows_with_tabs_between_cells() {
        // Page points, top-left origin, 12 pt text.
        let b = |t: &str, x: f32, y: f32, w: f32| (t.to_owned(), [x, y, w, 12.0]);
        let lines = group_lines(vec![
            b("mg/dL", 300.0, 301.0, 48.0),
            b("Hemoglobin", 30.0, 400.0, 80.0),
            b("FBS", 30.0, 300.0, 30.0),
            b("98", 180.0, 299.0, 16.0),
            b("14.2", 180.0, 402.0, 30.0),
            b("g/dL", 300.0, 400.0, 36.0),
            b("Chol", 63.0, 500.0, 30.0),
            b("Total", 30.0, 500.0, 30.0),
        ]);
        let texts: Vec<&str> = lines.iter().map(|(t, _)| t.as_str()).collect();
        assert_eq!(texts, ["FBS\t98\tmg/dL", "Hemoglobin\t14.2\tg/dL", "Total Chol"]);
        assert_eq!(lines[0].1, [30.0, 299.0, 318.0, 14.0]);
        let (_, frac) = normalize(lines[0].clone(), 600.0, 1000.0);
        assert_eq!(frac, [0.05, 0.299, 0.53, 0.014]);
    }
}

/// End-to-end reads of a synthetic, fictional report with the real engines (downloaded once
/// into `target/pulse-assets` by the `assets` crate).
#[cfg(test)]
mod e2e {
    use super::*;
    use crate::pdf::tests::{render_first_page, write_report_pdf, write_scanned_pdf};

    fn resources() -> Resources {
        let layout = assets::ensure(assets::COMPILED_FOR).expect("bundled assets");
        Resources {
            models: layout.models,
            native: layout.native,
        }
    }

    /// The line whose text contains `name`, ignoring case (OCR mixes up letter case, e.g.
    /// "HemOglobin").
    fn line_with<'a>(report: &'a Report, name: &str) -> &'a str {
        report
            .lines
            .iter()
            .map(|l| l.text.as_str())
            .find(|t| t.to_lowercase().contains(&name.to_lowercase()))
            .unwrap_or_else(|| panic!("no line with {name:?} in:\n{}", report.text))
    }

    /// Every result value is read, on its row; the header stays out of the AI text.
    fn assert_values(report: &Report) {
        for (name, value) in [
            ("hemo", "14.2"),
            ("creat", "0.92"),
            ("potas", "4.1"),
            ("ldl", "131"),
        ] {
            let line = line_with(report, name);
            assert!(line.contains(value), "{name}: {value} missing in {line:?}");
        }
        for header in ["John", "0000000", "Hospital"] {
            assert!(!report.ai_text.contains(header), "{header} in {}", report.ai_text);
        }
        assert!(report.ai_text.contains("14.2"));
    }

    #[test]
    fn text_pdf_is_read_from_its_text_layer() {
        let res = resources();
        let dir = tempfile::tempdir().unwrap();
        let pdf = dir.path().join("report.pdf");
        write_report_pdf(&res, &pdf);
        let report = read_report(&pdf, &res).unwrap();
        assert_eq!(report.method, Method::TextLayer);
        assert_eq!(line_with(&report, "Hemoglobin"), "Hemoglobin\t14.2\tg/dL\t13.0-17.0");
        assert_values(&report);
        assert!(report.ai_text.starts_with("Collected: 15/11/2026\n"));
        let hb = report.lines.iter().find(|l| l.text.starts_with("Hemoglobin")).unwrap();
        assert!(hb.bbox[0] > 0.05 && hb.bbox[0] < 0.15 && hb.bbox[1] > 0.1 && hb.bbox[1] < 0.2);
        assert_eq!(report.pages.len(), 1);
        assert!(report.pages[0].jpeg.starts_with(&[0xFF, 0xD8]));
    }

    #[test]
    fn photo_and_scanned_pdf_are_read_by_ocr() {
        let res = resources();
        let dir = tempfile::tempdir().unwrap();
        let pdf = dir.path().join("report.pdf");
        write_report_pdf(&res, &pdf);
        let image = render_first_page(&res, &pdf);

        let photo = dir.path().join("photo.png");
        image.save(&photo).unwrap();
        let report = read_report(&photo, &res).unwrap();
        assert_eq!(report.method, Method::Ocr);
        assert_values(&report);

        let scanned = dir.path().join("scanned.pdf");
        write_scanned_pdf(&res, &image, &scanned);
        let report = read_report(&scanned, &res).unwrap();
        assert_eq!(report.method, Method::Ocr);
        assert_values(&report);
    }

    #[test]
    fn unsupported_files_are_refused() {
        let err = read_report(Path::new("report.docx"), &resources()).unwrap_err();
        assert!(matches!(err, Error::Unsupported(e) if e == "docx"));
    }
}
