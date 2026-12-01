//! PDF reading with PDFium: the text layer where it is readable, OCR of the rendered page
//! where it is not.

use std::path::Path;
use std::sync::{Mutex, OnceLock, PoisonError};

use image::RgbImage;
use pdfium_render::prelude::*;

use crate::{Error, MAX_PAGES, Resources, Result, group_lines, normalize, ocr, pua};

/// Render size: longest side in pixels (about 200 dpi on A4), enough for OCR.
const RENDER_MAX_SIDE: i32 = 2339;
/// A page whose text layer has fewer letters and digits than this is treated as scanned.
const MIN_TEXT_CHARS: usize = 20;

/// PDFium binds once per process; calls are serialized.
static PDFIUM: OnceLock<std::result::Result<Mutex<Pdfium>, String>> = OnceLock::new();

pub(crate) fn library_name() -> &'static str {
    if cfg!(target_os = "windows") {
        "pdfium.dll"
    } else if cfg!(target_os = "macos") {
        "libpdfium.dylib"
    } else {
        "libpdfium.so"
    }
}

fn pdfium(res: &Resources) -> Result<std::sync::MutexGuard<'static, Pdfium>> {
    let lib = res.native.join(library_name());
    PDFIUM
        .get_or_init(|| {
            Pdfium::bind_to_library(&lib)
                .map(|b| Mutex::new(Pdfium::new(b)))
                .map_err(|e| format!("{}: {e}", lib.display()))
        })
        .as_ref()
        .map(|m| m.lock().unwrap_or_else(PoisonError::into_inner))
        .map_err(|e| Error::Pdf(e.clone()))
}

type PageOut = (RgbImage, Vec<(String, [f32; 4])>, bool);

/// Reads up to [`MAX_PAGES`] pages; returns them with the number of pages skipped.
pub(crate) fn read(path: &Path, res: &Resources) -> Result<(Vec<PageOut>, usize)> {
    let pdf_err = |e: PdfiumError| Error::Pdf(e.to_string());
    let pdfium = pdfium(res)?;
    let doc = pdfium.load_pdf_from_file(path, None).map_err(pdf_err)?;
    let total = doc.pages().len() as usize;
    let mut out: Vec<PageOut> = Vec::new();
    let mut scanned: Vec<usize> = Vec::new();
    for page in doc.pages().iter().take(MAX_PAGES) {
        let image = render(&page)?;
        match text_lines(&page) {
            Some(lines) => out.push((image, lines, false)),
            None => {
                scanned.push(out.len());
                out.push((image, Vec::new(), true));
            }
        }
    }
    drop(doc);
    drop(pdfium);
    if !scanned.is_empty() {
        let images = scanned.iter().map(|&i| out[i].0.clone()).collect();
        for (i, lines) in scanned.into_iter().zip(ocr::read_pages(res, images)?) {
            out[i].1 = lines;
        }
    }
    Ok((out, total.saturating_sub(MAX_PAGES)))
}

fn render(page: &PdfPage) -> Result<RgbImage> {
    let config = PdfRenderConfig::new()
        .set_maximum_width(RENDER_MAX_SIDE)
        .set_maximum_height(RENDER_MAX_SIDE)
        .scale_page_by_factor(RENDER_MAX_SIDE as f32 / 842.0);
    let bitmap = page
        .render_with_config(&config)
        .map_err(|e| Error::Pdf(e.to_string()))?;
    let image = bitmap.as_image().map_err(|e| Error::Pdf(e.to_string()))?;
    Ok(image.to_rgb8())
}

/// The page's text layer as lines, or `None` when it is missing or unreadable (too little
/// text, replacement characters, or private-use glyphs left after the Thai PUA mapping).
fn text_lines(page: &PdfPage) -> Option<Vec<(String, [f32; 4])>> {
    let text = page.text().ok()?;
    let (w, h) = (page.width().value, page.height().value);
    if w <= 0.0 || h <= 0.0 {
        return None;
    }
    let mut boxes = Vec::new();
    let mut chars = 0usize;
    for segment in text.segments().iter() {
        let s = pua::fix(&segment.text()).into_owned();
        if s.contains('\u{FFFD}') || pua::has_private_use(&s) {
            return None;
        }
        chars += s.chars().filter(|c| c.is_alphanumeric()).count();
        let r = segment.bounds();
        // Page points with a top-left origin.
        boxes.push((
            s,
            [
                r.left().value,
                h - r.top().value,
                r.width().value,
                r.height().value,
            ],
        ));
    }
    (chars >= MIN_TEXT_CHARS).then(|| {
        group_lines(boxes)
            .into_iter()
            .map(|line| normalize(line, w, h))
            .collect()
    })
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;

    /// A fictional report as a text PDF built with PDFium's Helvetica (Latin only).
    pub(crate) const REPORT: &[(&str, f32, f32)] = &[
        ("Example General Hospital", 60.0, 790.0),
        ("Patient: Mr. John Example   HN: 0000000", 60.0, 770.0),
        ("Collected: 15/11/2026", 60.0, 750.0),
        ("Test", 60.0, 710.0),
        ("Result", 250.0, 710.0),
        ("Unit", 330.0, 710.0),
        ("Reference", 420.0, 710.0),
        ("Hemoglobin", 60.0, 690.0),
        ("14.2", 250.0, 690.0),
        ("g/dL", 330.0, 690.0),
        ("13.0-17.0", 420.0, 690.0),
        ("Creatinine", 60.0, 670.0),
        ("0.92", 250.0, 670.0),
        ("mg/dL", 330.0, 670.0),
        ("0.67-1.17", 420.0, 670.0),
        ("Potassium", 60.0, 650.0),
        ("4.1", 250.0, 650.0),
        ("mmol/L", 330.0, 650.0),
        ("3.5-5.1", 420.0, 650.0),
        ("LDL-C", 60.0, 630.0),
        ("131", 250.0, 630.0),
        ("mg/dL", 330.0, 630.0),
        ("< 130", 420.0, 630.0),
    ];

    pub(crate) fn write_report_pdf(res: &Resources, path: &Path) {
        let pdfium = pdfium(res).expect("PDFium");
        let mut doc = pdfium.create_new_pdf().unwrap();
        let font = doc.fonts_mut().helvetica();
        let mut page = doc
            .pages_mut()
            .create_page_at_end(PdfPagePaperSize::a4())
            .unwrap();
        for (text, x, y) in REPORT {
            page.objects_mut()
                .create_text_object(
                    PdfPoints::new(*x),
                    PdfPoints::new(*y),
                    *text,
                    font,
                    PdfPoints::new(13.0),
                )
                .unwrap();
        }
        drop(page);
        doc.save_to_file(path).unwrap();
    }

    /// The first page of `path` rendered as for OCR.
    pub(crate) fn render_first_page(res: &Resources, path: &Path) -> RgbImage {
        let pdfium = pdfium(res).expect("PDFium");
        let doc = pdfium.load_pdf_from_file(path, None).unwrap();
        render(&doc.pages().get(0).unwrap()).unwrap()
    }

    /// A "scanned" PDF: one A4 page holding only `image`, no text layer.
    pub(crate) fn write_scanned_pdf(res: &Resources, image: &RgbImage, path: &Path) {
        let pdfium = pdfium(res).expect("PDFium");
        let mut doc = pdfium.create_new_pdf().unwrap();
        let mut page = doc
            .pages_mut()
            .create_page_at_end(PdfPagePaperSize::a4())
            .unwrap();
        let (w, h) = (page.width(), page.height());
        page.objects_mut()
            .create_image_object(
                PdfPoints::ZERO,
                PdfPoints::ZERO,
                &image::DynamicImage::ImageRgb8(image.clone()),
                Some(w),
                Some(h),
            )
            .unwrap();
        drop(page);
        doc.save_to_file(path).unwrap();
    }
}
