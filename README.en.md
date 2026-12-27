# KasaneDiff

[日本語](README.md) | English | [简体中文](README.zh-CN.md)

A fast, completely offline visual diff viewer for Windows, built with **Rust + GPUI**.

Designed as a single portable executable for instantly spotting revisions across mechanical drawings, schematics, PCB layouts, images, and multi-page PDFs (Rev A vs Rev B).

![KasaneDiff Dark Theme — Red/Blue Overlay, Checklist & Minimap](docs/images/kasanediff-overlay-dark.png)

<details>
<summary>Screenshots: Folder Batch Compare, Command Palette & Light Theme (Swipe)</summary>

![KasaneDiff Dark Theme — Folder Batch Compare](docs/images/kasanediff-batch-dark.png)

![KasaneDiff Dark Theme — Command Palette (Ctrl+K)](docs/images/kasanediff-palette-dark.png)

![KasaneDiff Light Theme — Swipe Comparison](docs/images/kasanediff-split-light.png)

</details>

---

## Key Features

### 1. 5 Visual Comparison Modes (Synchronized Zoom & Pan)
Every mode shares synchronized wheel zoom, drag pan, Fit (`F` / `Ctrl+0`), and 100% (`Ctrl+1`) controls:
- **Red/Blue Overlay (`1`)**: Renders matching areas in neutral gray, A-only pixels in cyan, and B-only pixels in red—making drawing and PCB revisions stand out immediately.
- **Swipe (`2`)**: Drag an interactive vertical split divider to compare A and B smoothly.
- **Side-by-Side (`3`)**: Displays A and B side by side with synchronized zoom, pan, and crosshair cursor guide.
- **Blink (`4`)**: Automatically alternates between A and B every 0.5s, or toggle instantaneously with `Space`.
- **Heatmap (`5`)**: Visualizes pixel difference intensity as a thermal map with live diff percentage (`Δ %`) and adjustable sensitivity threshold (1–100).

### 2. Images + Synchronized Multi-Page PDF Comparison (Embedded PDFium)
- **Supported formats**: PNG, JPEG, WebP, BMP, TIFF, and PDF (embedded PDFium runtime with selectable 150 / 200 / 300 DPI rendering).
- **Effortless loading**: Drag and drop 2 files at once to auto-assign A & B, pick via native file dialogs, pass paths via CLI arguments, or swap A & B in one click (`S`).
- **Synchronized PDF paging**: Step both documents together with `PageUp` / `PageDown`, while supporting independent A/B page offset adjustments.

### 3. Auto-Align & 1px Precision Alignment
- **One-click Auto-Align (`A`)**: Automatically detects `(dx, dy)` drift between A and B using coarse-to-fine pyramid search (±120px range) and applies the offset directly to image B with a summary toast.
- **1px B-offset nudge**: Fine-tune manually with Arrow keys (1px) or `Shift + Arrow` (10px), and press `0` to reset to `(0, 0)`—ideal for scanned drawings or shifted margins.

### 4. Diff Checklist, Minimap & Automatic Jump
- **Diff Checklist (`D`)**: Collapsible right-side panel listing every detected diff region (`#1–#N`) with cropped thumbnails, pixel sizes, review checkboxes (`✓`), and `checked / total` progress—click any item to jump & zoom right to it.
- **Overview Minimap (`M`)**: Floating bottom-right minimap showing the full overlay, diff markers, and current viewport rectangle; click or drag to pan instantly.
- **Diff bounding boxes & jump**: Connected-component clustering displays the diff count badge, toggles highlight boxes (`B`), and steps through regions with `N` / `P`.

### 5. 3.5x Cursor Diff Loupe (Magnifier)
- Press **`L`** (or toggle the toolbar button / hold right-click drag) to show a **3.5x magnifying loupe** around the cursor.
- Press **`Shift+L`** to cycle the loupe content between **Overlay / B / A**, letting you inspect fine details while keeping the full drawing fitted in view.

### 6. Match Fade Slider & 3 Color Palettes (Colorblind-Friendly)
- **Match Fade (0%–100%)**: Real-time slider controlling the opacity of matching pixels in Overlay mode—set to 0% to isolate changed lines completely.
- **3 Overlay Palettes**: Switch between **`Red / Cyan`**, **`Magenta / Cyan`**, and **`Orange / Blue` (colorblind-friendly)** right from the toolbar, persisted automatically in settings.

### 7. `Ctrl+V` Quick Clipboard Compare & PNG / `CF_DIB` Export
- **`Ctrl+V` two-tap paste (`CF_DIB` / `CF_HDROP`)**: If A is empty it fills A; if A is loaded and B is empty it fills B; if both are filled it **shifts A←old B and B←new** for instant back-to-back comparison (also supports `Ctrl+Shift+A` / `Ctrl+Shift+B` and per-slot Paste buttons).
- **Export**: Save the current diff view as a PNG with **`Ctrl+S`**, or copy it directly to the Windows clipboard (`CF_DIB`) with **`Ctrl+C`** for instant pasting into chat apps or reports.

### 8. Folder Batch Compare & Diff-Only Review (`Ctrl+Shift+F`)
- Pick a baseline folder A and revised folder B to automatically pair matching images/PDFs and evaluate them in the background (also accepts two folders directly via CLI arguments).
- The left batch panel shows **`Changed / Identical / Only A / Only B`** counts and status badges. Use the **Diff-only** filter and **`[` / `]`** keys to step exclusively through modified files while tracking per-file `✓` review progress.

### 9. Self-Contained, Print-to-PDF HTML Diff Reports (`Ctrl+Shift+E`)
- Export single-pair or full folder-batch comparisons as a **single self-contained HTML file** with embedded Base64 PNG previews—no external assets required, and print-ready for saving to PDF directly from any browser.
- Includes diff ratios (`Δ %`), detected region counts, review statuses, and overlay previews for easy sharing and archival.

### 10. `Ctrl+K` Command Palette & Explorer SendTo Integration
- Press **`Ctrl+K`** (or click the **`>_`** toolbar button) to open the fuzzy Command Palette and trigger modes, folder compare, HTML export, theme toggles, and more using Japanese or English keywords.
- Register or unregister KasaneDiff in the Windows Explorer **"Send to" (SendTo)** right-click menu directly from the Command Palette (works with both 2 selected files and 2 selected folders).

### 11. Sample Drawing Onboarding
- On the empty start screen, click **"Try with sample drawings"** to generate a synthetic Rev A / Rev B technical drawing pair with 3 intentional revisions and immediately experience overlay diffing and the checklist.

### 12. Bilingual UI, Dark / Light Themes & SHA-256 Verified Self-Updater
- Switch between **Japanese / English UI** and **Dark / Light themes** directly from the toolbar (preferences and window bounds are persisted in `%APPDATA%\KasaneDiff\settings.json`).
- Check GitHub Releases via the toolbar update button (`↻`) or startup check, with **SHA-256 verified in-app self-update** and automatic `.old` cleanup on next launch.

---

## Requirements

- **OS**: Windows 10 / 11 (x64)
- **External runtime**: None required (single executable with embedded PDFium runtime)
- **Build environment**: Rust toolchain (Edition 2024, MSVC target `x86_64-pc-windows-msvc`) and Windows SDK (resource compiler `rc.exe`)

---

## Download (Windows x64)

Download `kasanediff.exe` from [Releases](https://github.com/dekunocode/KasaneDiff/releases) and run it directly (a single portable executable with no installer required). Each release also includes `SHA256SUMS.txt` for verification.

---

## Keyboard Shortcuts

| Key | Action |
| --- | --- |
| `1` / `2` / `3` / `4` / `5` | Switch comparison mode (Red/Blue / Swipe / Side-by-Side / Blink / Heatmap) |
| `A` | Auto-Align (coarse-to-fine pyramid search, ±120px range) |
| Arrow keys / `Shift + Arrow` | Nudge B image alignment offset (1px / 10px) |
| `0` | Reset alignment offset to `(0, 0)` |
| `L` / `Shift+L` | Toggle 3.5x Diff Loupe (or hold right-drag) / cycle loupe mode (Overlay / B / A) |
| `D` | Toggle Diff Checklist side panel |
| `M` | Toggle overview Minimap |
| `B` | Toggle diff highlight bounding boxes |
| `N` / `P` | Jump & zoom to next / previous diff region |
| `Space` | Manual blink toggle (instant A / B switch) |
| `PageUp` / `PageDown` | Synchronized PDF previous / next page |
| `F` / `Ctrl+0` | Fit to view |
| `Ctrl+1` | Zoom to 100% |
| `+` / `-` | Zoom in / zoom out |
| `S` | Swap A and B |
| `Ctrl+K` | Open Command Palette (search actions & toggle SendTo registration) |
| `Ctrl+Shift+F` | Open Folder Batch Compare |
| `[` / `]` | Step to previous / next folder pair (respects diff-only filter) |
| `Ctrl+Shift+E` | Export self-contained HTML diff report (print-to-PDF ready) |
| `Ctrl+V` | Paste clipboard image/file to compare (A → B → auto-shift) |
| `Ctrl+Shift+A` / `Ctrl+Shift+B` | Paste clipboard directly into slot A / B |
| `Ctrl+S` | Save current diff view as PNG |
| `Ctrl+C` | Copy current diff view to clipboard (`CF_DIB`) |
| `Esc` | Close modal |

---

## Build, Test & Run

```powershell
# Run unit tests
cargo test

# Static analysis (fail on warnings)
cargo clippy --all-targets -- -D warnings

# Release build (with embedded icon, version info, and PDFium runtime)
cargo build --release

# Run (optionally pass base A and revised B files or folders via CLI)
.\target\release\kasanediff.exe [file_or_dir_a] [file_or_dir_b]
```

---

## Project Structure

```text
├── .github/workflows/    # Automated Windows x64 release build workflow
├── docs/images/          # Screenshots for README (Overlay / Batch / Palette / Swipe)
├── native/               # Embedded PDFium runtime (pdfium.dll)
├── resources/            # Win32 application icon & version info (.rc / .ico / .png)
└── src/
    ├── main.rs           # App startup, CLI args (files/folders) & window bounds persistence
    ├── settings.rs       # JSON settings persistence, sanitization & monitor validation
    ├── i18n.rs           # Japanese / English localization strings
    ├── loader.rs         # Unified image & PDF document loader
    ├── pdf_runtime.rs    # Embedded PDFium extraction, high-DPI rasterization & page sync
    ├── diff_engine.rs    # Red/Blue overlay, heatmap, diff ratio & connected-component clustering
    ├── folder_diff.rs    # Folder batch pairing, evaluation & diff-only sequential review
    ├── html_report.rs    # Self-contained Base64 HTML diff report generator
    ├── sample_pair.rs    # Built-in sample drawing pair generator for onboarding
    ├── sendto.rs         # Windows Explorer "Send to" shortcut register / unregister
    ├── updater.rs        # WinHTTP / BCrypt SHA-256 verified in-app self-updater
    ├── win32.rs          # Win32 window icon & CF_DIB clipboard export
    └── ui/               # GPUI toolbar, comparison canvas, command palette, themes & update modal
```

---

## License

This project is licensed under the **MIT License** (Copyright (c) 2026 deku) — see [LICENSE](LICENSE) for details.

Note: The embedded PDFium binary used for PDF rasterization is provided by the Chromium / PDFium project under the BSD-3-Clause / Apache-2.0 license.
