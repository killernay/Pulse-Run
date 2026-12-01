# On-device Thai OCR on macOS, Windows and Linux

Research ticket: [#4](https://github.com/killernay/Pulse-Run/issues/4) (map: [#1](https://github.com/killernay/Pulse-Run/issues/1)). Researched 2026-12-01.

## Question

Which ways of reading Thai + English text from photos or PDFs of lab reports work **on the user's machine** (no image leaves the device) inside a Tauri (Rust) app on macOS, Windows and Linux? For each: Thai support, platforms, how to call it from Rust, bundle size, licence, and accuracy on lab-value tables.

## Answer

- **Text PDFs need no OCR.** If the PDF has a text layer, PDFium (`pdfium-render`) extracts the Thai and English exactly, in row order, in about 4 MB compressed per platform. Check the text before trusting it: PDFs made with old Windows Thai fonts can put tone marks in the Private Use Area (U+F700–F71A). If they do, map them back or render the page and OCR it.
- **Windows has no built-in Thai OCR.** `Windows.Media.Ocr` has no Thai language pack: Microsoft's language-pack table lists OCR packages for 35 locales, and `th-TH` gets only a font package. The newer Windows AI `TextRecognizer` needs an NPU (Copilot+ PCs) and has no published language list. **Linux has no system OCR.** So Windows and Linux need an engine we bundle.
- **Apple Vision reads Thai** (`th-TH`, `.accurate` only, revision 3; macOS 14+ according to a third party, and confirmed on macOS 27.2 here). It adds nothing to the bundle and was the most accurate engine in our test. On macOS 26+, `RecognizeDocumentsRequest` also returns table rows and cells. It is Apple-only, though, so it cannot be the whole answer.
- **Tesseract `tha` is not safe for lab values.** On the clean scan its default page mode got every value right, but on a phone-style photo it dropped decimal points (`14.2`→`1142`, `4.1`→`41`, `13.0-17.0`→`143.0-17.0`). Its block mode (`--psm 6`) garbled the table even on the clean scan.
- **The best bundleable engine is OpenThai2.2-OCR-Text** (iApp; Apache-2.0; about 8 MB of ONNX). It is a PaddleOCR PP-OCRv6-tiny model fine-tuned for printed Thai + English. Run it through ONNX Runtime with the `ort` crate, or through the `oar-ocr` crate's `openthai` preset. It got all 10 values right on both test images, and its few errors were in units and in a reference-range symbol. Plain PaddleOCR `th_PP-OCRv5_mobile_rec` (Apache-2.0, 7.6 MiB ONNX) works the same way but has no Thai lab-style benchmark; Paddle reports 82.68 % on its own Thai line set.

**Recommendation for v0.2:** one pipeline on all three platforms:

1. PDF with a usable text layer → PDFium text extraction.
2. Anything else (photos, scanned PDFs rendered by PDFium) → **OpenThai2.2-OCR-Text through `ort`**, the same engine on macOS, Windows and Linux.
3. The user always confirms every extracted value before it is saved.

Apple Vision is a later option for macOS only: a zero-size engine or a second opinion. It is not needed for v0.2, and a second engine would double the test matrix. Expected bundle cost: about 8 MB of models plus the ONNX Runtime library (35 MB measured on macOS arm64; smaller with a reduced-operator build, size unverified) plus about 4 MB compressed for PDFium.

## Comparison

| Option | Thai | Platforms | Call from Rust/Tauri | Added bundle | Licence | Lab-table result in our test* |
|---|---|---|---|---|---|---|
| **PDF text layer** via PDFium ([`pdfium-render`](https://crates.io/crates/pdfium-render) + [pdfium-binaries](https://github.com/bblanchon/pdfium-binaries)) | Yes, exact when the PDF maps glyphs to Unicode | All 3 | `pdfium-render` (loads `libpdfium` dynamically) | about 3.6–4.1 MB per platform (compressed `.tgz`, release `chromium/8193`) | crate MIT OR Apache-2.0; binaries repo MIT; PDFium BSD-3 / Apache-2.0 ([LICENSE](https://pdfium.googlesource.com/pdfium/+/refs/heads/main/LICENSE)) | 10/10 rows exact, row order kept (pdftotext and PDFium) |
| **Apple Vision** `VNRecognizeTextRequest` | Yes: `th-TH`, `.accurate` level, revision 3 | macOS (14+ for Thai†) | [`objc2-vision`](https://crates.io/crates/objc2-vision) (Zlib OR Apache-2.0 OR MIT) | 0 (part of the OS) | Apple system framework | Scan: values 10/10, 1 unit error (`uIU`→`ulU`). Photo: values 10/10, 1 unit error; my simple row grouping broke on the 1.8° tilt, so rows must be rebuilt from boxes |
| **Apple Vision** `RecognizeDocumentsRequest` | Yes ("26 languages"; no word-level split for Thai) | macOS 26+ | Swift-only struct → small Swift shim via [`swift-rs`](https://crates.io/crates/swift-rs) (MIT OR Apache-2.0) | 0 | Apple system framework | Found the table; rows/cells 10/10 with values 10/10; dropped `%` in both runs; one ref cell garbled on the scan (`< 125`→`< 12šîŚŘ`) |
| **Windows.Media.Ocr** | **No** (no `th-TH` OCR package) | Windows 10/11 | `windows` crate (WinRT) | 0 | OS API | Not possible |
| **Windows AI `TextRecognizer`** (Windows App SDK) | Unknown: no published language list | Windows 11 with an NPU only | WinRT via Windows App SDK | Windows App SDK runtime | OS API | Not tested (needs a Copilot+ PC) |
| **Tesseract 5** + `tha` | Yes | All 3 | [`tesseract-rs`](https://crates.io/crates/tesseract-rs) (MIT, builds Tesseract and Leptonica statically), [`leptess`](https://crates.io/crates/leptess) / [`tesseract`](https://crates.io/crates/tesseract) (MIT, use system libraries), or the CLI as a Tauri sidecar | libtesseract 2.8 MB + libleptonica 2.2 MB (macOS arm64 Homebrew dylibs) + image codecs + `tha` 1.07 MB (fast) or 7.61 MB (best) + `eng` 4.11 MB (fast) or 15.4 MB (best) ≈ 10–30 MB | Apache-2.0 (engine and tessdata) | Scan `--psm 3`: values 10/10, 2 Thai-name errors. Scan `--psm 6`: table unreadable. Photo `--psm 3`: **4 of 10 values wrong** (decimal points lost), plus reference ranges and Thai names wrong |
| **OpenThai2.2-OCR-Text** (PP-OCRv6-tiny detector + Thai/English recognizers, ONNX) | Yes (528-character Thai + English dictionary) | All 3 | [`ort`](https://crates.io/crates/ort) (MIT OR Apache-2.0) with your own pre- and post-processing, or [`oar-ocr`](https://crates.io/crates/oar-ocr) (Apache-2.0) `OAROCRBuilder::openthai()` | models 8.3 MB (det 1.78 + rec 2.39 + rec2 2.39 + judge9 1.69 MB) + ONNX Runtime library (35 MB, macOS arm64, 1.32.0) | Apache-2.0 (models and runtime), [model card](https://huggingface.co/iapp/OpenThai2.2-OCR-Text-20261127) | Scan: values 10/10, units 8/10 (`ulU`, `%` dropped). Photo: values 10/10, 3 unit errors (`9/dL`, `uiU/mtL`, `%` dropped), 1 ref error (`<125`→`๔125`), 2 Thai first-letter errors. Rows grouped by the runtime |
| **PaddleOCR PP-OCRv5** `th_PP-OCRv5_mobile_rec` (+ PP-OCRv5 detector) | Yes (Thai + English) | All 3 | `ort` or `oar-ocr` (PP-OCRv5 Thai ONNX is in its v0.3.0 release) | rec 7.6 MiB ONNX + detector + ONNX Runtime | Apache-2.0 | Not run here. Paddle reports **82.68 %** line accuracy on its 4,261-image Thai set |
| VLM document parsers (Typhoon OCR, OpenThai-OCR-Markdown, PaddleOCR-VL…) | Yes | All 3 in principle | `oar-ocr-vl` (Candle) | 0.8B+ parameters, hundreds of MB to GB | various (OpenMDW-1.1, modified OpenRAIL-M, …) | Not evaluated: too large for v0.2 |

\* Our test: one synthetic, fictional Thai/English lab report (10 analytes; columns name / result / unit / reference), set in Thonburi. It comes as a text PDF, a clean 2× render (1800×1240) and a degraded "phone photo" (60 % scale, 1.8° rotation, blur, noise, JPEG q60). **One document in one font is indicative only.** Real hospital reports (dot-matrix printing, stamps, curved paper) need a bigger test set before release. Inputs, scripts and raw outputs: [`research/local-thai-ocr-bench/`](local-thai-ocr-bench/).

† Apple does not publish a per-version language table. A third-party list ([Textify](https://www.isolidapps.com/textify/ocr-languages/), checked on macOS 26.6) dates `th-TH` to macOS 14 Sonoma. On this machine (macOS 27.2.1) `supportedRecognitionLanguages()` lists `th-TH` for revision 3 in `.accurate` mode only; `.fast` has six Latin-script languages. The macOS 14 minimum is **unverified** from a first-party source.

## Details

### 1. Text-based PDFs (no OCR)

- Many hospital and LIS systems issue text PDFs. If each font carries a ToUnicode map, extraction is exact. In our Chrome-generated PDF (fonts `Thonburi`, Identity-H, `uni: yes` in `pdffonts`), both poppler `pdftotext -layout` and PDFium returned all rows exactly, with columns in order ([output](local-thai-ocr-bench/out/report.pdf.pdftotext.txt)).
- Known Thai problem: pre-OpenType Windows Thai fonts (the UPC families, Angsana and others) draw shifted tone marks and vowels as Private Use Area glyphs, U+F700–U+F71A in the Windows set. Text extracted from such PDFs contains those code points instead of the real marks ([Thai shaping notes, linux.thai.net](http://linux.thai.net/~thep/th-otf/shaping.html), "PUA Shaping" table). Fix: map that block back to the standard marks (a small fixed table), or fall back to OCR when PUA characters or `uni: no` fonts appear. That such PDFs show up among Thai lab reports is likely but unmeasured (**unverified**).
- Rust: `pdfium-render` (MIT OR Apache-2.0) binds PDFium, the PDF engine used in Chromium. Prebuilt libraries for macOS, Windows and Linux come from [bblanchon/pdfium-binaries](https://github.com/bblanchon/pdfium-binaries/releases) (MIT packaging; `pdfium-mac-arm64.tgz` 3.6 MB, `pdfium-win-x64.tgz` 4.1 MB, `pdfium-linux-x64.tgz` 4.0 MB, compressed, release `chromium/8193`). The same library renders scanned PDF pages to bitmaps for OCR, so it is needed either way. Pure-Rust `pdf-extract` / `lopdf` (MIT) were not tested on Thai.
- Avoid MuPDF-based crates: MuPDF is AGPL-3.0 and Pulse Run is all-rights-reserved ([NOTICE](../NOTICE)).

### 2. Apple Vision (macOS)

- `VNRecognizeTextRequest` runs entirely on the device ([Apple: Recognizing text in images](https://developer.apple.com/documentation/vision/recognizing-text-in-images)). The language list depends on the OS and the request revision. Measured on macOS 27.2.1, revision 3 `.accurate`: `en-US, fr-FR, it-IT, de-DE, es-ES, pt-BR, zh-Hans, zh-Hant, yue-Hans, yue-Hant, ko-KR, ja-JP, ru-RU, uk-UA, th-TH, vi-VT, ar-SA, ars-SA, tr-TR, id-ID, cs-CZ, da-DK, nl-NL, no-NO, nn-NO, nb-NO, ms-MY, pl-PL, ro-RO, sv-SE, fi-FI, hi-IN, mr-IN`. `.fast` supports Latin-script languages only, so Thai needs `.accurate`.
- `RecognizeDocumentsRequest` (iOS/macOS **26.0+**, [docs](https://developer.apple.com/documentation/vision/recognizedocumentsrequest)) returns a `DocumentObservation` with tables made of rows and cells, plus lists and paragraphs. Apple: "With the ability to recognize text in 26 languages … We can also get a list of individual words, but this is not supported for certain languages, such as Chinese, Japanese, Korean, and Thai" ([WWDC25 session 272](https://developer.apple.com/videos/play/wwdc2025/272/), [table sample](https://developer.apple.com/documentation/vision/recognize-tables-within-a-document)). It is a Swift struct with no Objective-C interface, so Rust calls it through a small Swift static library via `swift-rs`, which is already in Pulse Run's `Cargo.lock` through Tauri. `VNRecognizeTextRequest` is Objective-C and is reachable directly through `objc2-vision`.
- The first run on this machine took about 38 s, a one-time model load by the OS covering both requests. The next run, in a new process, took 0.6 s per page on Apple silicon. Warm up off the UI thread.
- Apple says language correction "helps minimize common recognition errors" ([docs](https://developer.apple.com/documentation/vision/recognizing-text-in-images)). Our test turned it off (`usesLanguageCorrection = false`) so dictionary correction would not touch numbers and units. Whether correction helps or hurts on lab tables was **not measured**.

### 3. Windows

- `Windows.Media.Ocr.OcrEngine` recognizes only languages whose OCR pack is installed ([OcrEngine](https://learn.microsoft.com/en-us/uwp/api/windows.media.ocr.ocrengine), [AvailableRecognizerLanguages](https://learn.microsoft.com/en-us/uwp/api/windows.media.ocr.ocrengine.availablerecognizerlanguages)). Microsoft's [LP-to-FOD mapping table](https://download.microsoft.com/download/7/6/0/7600F9DC-C296-4CF8-B92A-2D85BAFBD5D2/Windows-10-1809-FOD-to-LP-Mapping-Table.xlsx), linked from [Language and region Features on Demand](https://learn.microsoft.com/en-us/windows-hardware/manufacture/desktop/features-on-demand-language-fod), lists 35 `Microsoft-Windows-LanguageFeatures-OCR-*` packages (ar-sa, bg-bg, … zh-tw) and **no th-th**. For Thai it lists only `Microsoft-Windows-LanguageFeatures-Fonts-Thai-Package`. The table dates from Windows 10 1809; no later Microsoft list adds Thai (**absence unverified on current Windows 11 builds**).
- Windows AI APIs `TextRecognizer` ([get started](https://learn.microsoft.com/en-us/windows/ai/apis/text-recognition)) "run exclusively on devices with a neural processing unit (NPU)". Their documentation names no languages, and the API cannot list them. A Windows App SDK maintainer confirmed both points in [discussion #6980](https://github.com/microsoft/WindowsAppSDK/discussions/6980) (17 Nov 2026). It is unusable as the general Windows path.

### 4. Tesseract

- Engine and traineddata are Apache-2.0 ([tesseract](https://github.com/tesseract-ocr/tesseract), [tessdata_fast](https://github.com/tesseract-ocr/tessdata_fast), [tessdata_best](https://github.com/tesseract-ocr/tessdata_best)). `tha.traineddata`: 1.07 MB (fast), 7.61 MB (best). `eng`: 4.11 MB (fast), 15.4 MB (best). File sizes come from the GitHub contents API.
- Rust: `tesseract-rs` 0.5.1 (MIT, 2026-11-30) compiles Tesseract and Leptonica into the binary. `leptess` 0.14 (MIT, last release 2023) and `tesseract` 0.15 (MIT) link to libraries already installed on the system, which Windows and macOS users won't have. The CLI can also ship as a Tauri sidecar.
- Test (Tesseract 5.5.3, Homebrew `tesseract-lang` 4.1.0 `tha`, `-l tha+eng`): on the photo it corrupted values a clinician would act on (`14.2`→`1142`, `4.1`→`41`, `131`→`ar 31`, `5.6`→`[se`). Thai segmentation also broke Thai names (`แอลดีแอล`→`ไรลล`). Outputs: [`out/photo.jpg.tess3.txt`](local-thai-ocr-bench/out/photo.jpg.tess3.txt).

### 5. PaddleOCR / ONNX models

- PaddleOCR 3.x ships `th_PP-OCRv5_mobile_rec` for "Thai, English": 82.68 % accuracy on Paddle's 4,261-image Thai recognition set, Apache-2.0 ([PP-OCRv5 multilingual docs](https://www.paddleocr.ai/latest/en/version3.x/algorithm/PP-OCRv5/PP-OCRv5_multi_languages.html), [Hugging Face](https://huggingface.co/PaddlePaddle/th_PP-OCRv5_mobile_rec)). An ONNX export is 7.6 MiB ([oar-ocr model list](https://github.com/GreatV/oar-ocr/blob/main/docs/models.md)).
- **OpenThai2.2-OCR-Text-20261127** (iApp Technology, published 2026-10-02, latest revision 27 Nov 2026), from its [model card](https://huggingface.co/iapp/OpenThai2.2-OCR-Text-20261127) and [NOTICE](https://huggingface.co/iapp/OpenThai2.2-OCR-Text-20261127/blob/main/NOTICE):
  - 2.02 M parameters, CPU only, about 8 MB of ONNX, about 450 MB RAM per worker.
  - The detector is PaddlePaddle's PP-OCRv6_tiny_det as distributed. The recognizers are iApp fine-tunes of PP-OCRv6_tiny_rec. Everything is Apache-2.0.
  - Self-reported character accuracy: 88.2 average over 12 printed Thai/English sets, against 85.1 for Typhoon OCR V2 0.8B (vendor benchmark, **not independently verified**).
  - Listed limits: printed text only. Its runtime orders table rows but does not produce table structure ("No tables or Markdown").
  - Its runtime filters single-character boxes (`min_chars: 2` in `config.json`). That is why the lone `%` cells were dropped even though `%` is in the dictionary. Lower this filter or treat an empty unit cell as "ask the user".
- Rust: `oar-ocr` (Apache-2.0, 0.11.0, 2026-11-18, ort 2.0.0-rc.15 / ONNX Runtime 1.31) has `OAROCRBuilder::openthai()` since v0.10.3 and `openthai_2_2_from_dir` on `main`. It also has `predict_with_rows` for rebuilding table rows ([README](https://github.com/GreatV/oar-ocr), [usage](https://github.com/GreatV/oar-ocr/blob/main/docs/usage.md#openthai-text)). It is a small project (about 200 stars), so pin the version. Calling `ort` directly instead needs our own detector post-processing and CTC decoding.
- ONNX Runtime: `ort` (MIT OR Apache-2.0) downloads prebuilt ONNX Runtime binaries or links a custom static or dynamic build ([linking docs](https://ort.pyke.io/setup/linking)). The full `libonnxruntime.1.32.0.dylib` (macOS arm64, PyPI wheel) measured 35.3 MB. Sizes on Windows/Linux and with a reduced-operator build were **not measured**.
- `ocrs` (pure Rust, MIT OR Apache-2.0) is Latin-script only, so it does not fit.

### 6. Accuracy summary (synthetic test, indicative)

| Engine | Clean scan: values / units / refs wrong | Photo: values / units / refs wrong | Table rows recovered |
|---|---|---|---|
| PDF text (PDFium) | 0 / 0 / 0 (text PDF) | n/a | yes |
| Vision `VNRecognizeTextRequest` | 0 / 1 / 0 | 0 / 1 / 0 | yes on the scan; needs box-based grouping on tilted photos |
| Vision `RecognizeDocumentsRequest` | 0 / 2 / 2 | 0 / 2 / 0 | yes (native table) |
| OpenThai2.2 (ONNX Runtime) | 0 / 2 / 0 | 0 / 3 / 1 | yes (runtime row IDs) |
| Tesseract `tha+eng --psm 3` | 0 / 1 / 0 | **4** / 7 / 2 (units counted as wrong if not byte-exact, e.g. `mg/dl.`) | partly (whitespace columns) |

On the photo, Tesseract corrupted values ("Values" column); the other engines' errors were in units or reference symbols, which a confirmation screen can catch.

## Recommendation (v0.2)

1. **Input routing:** PDF → PDFium. If the text layer exists, has Thai/Latin characters and no U+F700–F71A, parse it. Otherwise render each page to an image (PDFium) and OCR it. Images → OCR.
2. **OCR engine:** OpenThai2.2-OCR-Text through `ort`, bundled the same way on macOS, Windows and Linux. Start from the `oar-ocr` crate, or vendor its OpenThai pre- and post-processing, to keep one tested code path. Rejected: Windows.Media.Ocr (no Thai), Tesseract (dropped decimal points), VLMs (size).
3. **Safety:** never save OCR'd lab values without the user confirming each row. Flag cells that fail the expected format (number, unit from a known list, reference range).
4. **Later (not v0.2):** on macOS 26+, `RecognizeDocumentsRequest` could be a zero-size engine with native table structure, or a cross-check. Build a larger, consented test set from real reports before release.
