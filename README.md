# KasaneDiff

Offline single-executable Windows visual diff viewer for mechanical drawings, schematics, PCBs, images, and PDFs, built with Rust and GPUI.

## Features
- **Images + PDFs**: PNG, JPEG, WebP, BMP, TIFF, and multi-page PDFs (embedded PDFium runtime, selectable 150 / 200 / 300 DPI).
- **5 Visual Comparison Modes** (all with synchronized zoom & pan):
  1. **Red/Blue Overlay (`1`)**: Neutral gray for matches, Cyan for A-only, Red for B-only.
  2. **Swipe (`2`)**: Interactive split divider slider.
  3. **Side-by-Side (`3`)**: Synchronized zoom/pan + synchronized crosshair guide.
  4. **Blink (`4`)**: Auto 0.5s toggle or instant `Space` toggle.
  5. **Heatmap (`5`)**: Thermal difference intensity map with pixel diff percentage and threshold sensitivity.
- **Precision Alignment & Inspection**:
  - 1px B-offset nudge with Arrow keys (`Shift` = 10px, `0` = reset).
  - Automatic connected-component diff bounding boxes (`B` to toggle, `N` / `P` to jump and zoom).
  - Synchronized PDF page stepping (`PageUp` / `PageDown`) with independent A/B page offset adjustment.
- **Export & Share**: Save current diff view as PNG (`Ctrl+S`) or copy directly to Windows clipboard (`CF_DIB`, `Ctrl+C`).
- **Bilingual (Japanese / English)**, **Dark / Light themes**, and **SHA-256 verified self-updater**.

## Usage
```powershell
kasanediff.exe [file_a] [file_b]
```

## License
MIT License — Copyright (c) 2026 deku
