//! OCR with OpenThai2.2-OCR-Text (iApp; PP-OCRv6-tiny detector + Thai/English recognizers,
//! Apache-2.0) through `oar-ocr`'s `openthai_2_2_from_dir` preset on ONNX Runtime.
//!
//! The engine is built for each report and dropped afterwards: it holds a few hundred MB
//! while it runs, and reports are read rarely.

use image::RgbImage;
use oar_ocr::oarocr::OAROCRBuilder;

use crate::{Error, Resources, Result, join_row, normalize};

/// Model files the engine needs, relative to [`Resources::models`].
pub const MODEL_FILES: &[&str] = &["det.onnx", "rec.onnx", "rec2.onnx", "judge9.onnx", "rec_dict.txt"];

/// Loads the ONNX Runtime library bundled for Intel Macs (no-op elsewhere: linked statically).
fn load_runtime(res: &Resources) -> Result<()> {
    #[cfg(all(target_os = "macos", target_arch = "x86_64"))]
    {
        use std::sync::OnceLock;
        static LOADED: OnceLock<std::result::Result<(), String>> = OnceLock::new();
        let lib = res.native.join("libonnxruntime.dylib");
        LOADED
            .get_or_init(|| {
                ort::init_from(&lib)
                    .map(drop)
                    .map_err(|e| format!("{}: {e}", lib.display()))
            })
            .clone()
            .map_err(Error::Ocr)?;
    }
    #[cfg(not(all(target_os = "macos", target_arch = "x86_64")))]
    let _ = res;
    Ok(())
}

/// The engine can run: models present (and on Intel Macs the runtime library).
pub fn available(res: &Resources) -> bool {
    MODEL_FILES.iter().all(|f| res.models.join(f).is_file())
        && (!cfg!(all(target_os = "macos", target_arch = "x86_64"))
            || res.native.join("libonnxruntime.dylib").is_file())
}

/// Reads each image into lines `(text, [x, y, w, h])` with fractional coordinates.
pub fn read_pages(res: &Resources, images: Vec<RgbImage>) -> Result<Vec<Vec<(String, [f32; 4])>>> {
    if !available(res) {
        return Err(Error::Ocr(format!(
            "OCR models not found in {}",
            res.models.display()
        )));
    }
    load_runtime(res)?;
    let engine = OAROCRBuilder::openthai_2_2_from_dir(&res.models)
        .build()
        .map_err(|e| Error::Ocr(e.to_string()))?;
    let sizes: Vec<(f32, f32)> = images
        .iter()
        .map(|i| (i.width().max(1) as f32, i.height().max(1) as f32))
        .collect();
    let pages = engine
        .predict_with_rows(images)
        .map_err(|e| Error::Ocr(e.to_string()))?;
    Ok(pages
        .into_iter()
        .zip(sizes)
        .map(|(p, (w, h))| {
            // Rows in reading order; the pipeline deskews before assigning them, so they hold
            // on slightly tilted photos where plain y-banding would mix neighbouring rows.
            let mut rows: Vec<(usize, Vec<(String, [f32; 4])>)> = Vec::new();
            for (region, &row) in p.page.text_regions.iter().zip(&p.row_ids) {
                let Some(text) = region.text.as_deref().map(str::trim).filter(|t| !t.is_empty())
                else {
                    continue;
                };
                let pts = &region.bounding_box.points;
                if pts.is_empty() {
                    continue;
                }
                let (x0, x1) = pts
                    .iter()
                    .fold((f32::MAX, f32::MIN), |(a, b), q| (a.min(q.x), b.max(q.x)));
                let (y0, y1) = pts
                    .iter()
                    .fold((f32::MAX, f32::MIN), |(a, b), q| (a.min(q.y), b.max(q.y)));
                let item = (text.to_owned(), [x0, y0, x1 - x0, y1 - y0]);
                match rows.iter_mut().find(|(id, _)| *id == row) {
                    Some((_, items)) => items.push(item),
                    None => rows.push((row, vec![item])),
                }
            }
            rows.into_iter()
                .map(|(_, items)| normalize(join_row(items), w, h))
                .collect()
        })
        .collect())
}
