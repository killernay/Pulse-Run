#!/bin/sh
# Regenerates the synthetic inputs (fictional data only) used in ../local-thai-ocr.md.
set -e
CH="/Applications/Google Chrome.app/Contents/MacOS/Google Chrome"
"$CH" --headless --disable-gpu --no-pdf-header-footer --print-to-pdf=report.pdf "file://$PWD/report.html"
"$CH" --headless --disable-gpu --hide-scrollbars --force-device-scale-factor=2 --window-size=900,620 --screenshot=scan.png "file://$PWD/report.html"
python3 - <<'PY'
from PIL import Image, ImageFilter
import random
im = Image.open('scan.png').convert('RGB'); w, h = im.size
p = im.resize((int(w*0.6), int(h*0.6)), Image.BILINEAR).rotate(1.8, expand=True, fillcolor=(225,222,215), resample=Image.BICUBIC)
p = p.filter(ImageFilter.GaussianBlur(0.9)); px = p.load(); random.seed(1)
for y in range(p.size[1]):
    for x in range(p.size[0]):
        n = random.randint(-18, 18); s = int(18*y/p.size[1])
        px[x, y] = tuple(max(0, min(255, c+n-s)) for c in px[x, y])
p.save('photo.jpg', quality=60)
PY
# Engines:
#   swiftc -O vision.swift -o vision && ./vision scan.png && ./vision photo.jpg     (macOS 26+ for RecognizeDocumentsRequest)
#   tesseract scan.png out -l tha+eng --psm 3                                          (Tesseract 5.5.3, tessdata tha 4.1.0)
#   python ot.py   (needs OpenThai2.2-OCR-Text-20261127 snapshot in ./OpenThai + onnxruntime)
#   pdftotext -layout report.pdf -
