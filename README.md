# BetterRSVP

A local-first RSVP (Rapid Serial Visual Presentation) speed reader built with **Rust** and **WebAssembly**.

All parsing, pacing, entity tracking, and storage run locally in the browser—no backend or API keys required.

## Features

- **Document Import**: Open `.pdf` (via `pdf.js`), `.epub` (via `JSZip`), and `.txt` files directly from your device. Scanned PDFs without selectable text are not supported.
- **ORP Alignment**: Optimal Recognition Point highlighting with a fixation guide to keep your eye anchored while reading word-by-word.
- **Cognitive Pacing Engine**: Allocates word display durations under a target WPM time budget using word length, surprisal (information density), punctuation/clause pauses, anticipation/spillover smoothing, and slew-rate limiting. See [docs/PACING_AND_MEMORY_PLAN.md](docs/PACING_AND_MEMORY_PLAN.md) for the mathematical design.
- **Character & Entity Memory**: Tracks recurring characters/entities locally with an ACT-R power-law forgetting model to detect dormant re-appearances, plus a **Cast** tab and look-behind card for aliases and previous context.
- **Library & Navigation**: Local IndexedDB library shelf, sections view, page/word jump controls, quick rewind chips (`-10`, `-25`, `-50`, paragraph start), and immersive playback mode with automatic pause when the tab goes to the background.

## Keyboard Shortcuts

| Key | Action |
| --- | --- |
| `Space` | Play / Pause |
| `←` / `→` | Previous / Next sentence |
| `↑` / `↓` | Increase / Decrease speed by 25 WPM |
| `,` / `.` | Step back / forward one word (when paused) |
| `E` | Open character look-behind card |
| `Esc` | Close active dialog or menu sheet |

## Getting Started

### Prerequisites

- [Rust](https://www.rust-lang.org/) toolchain (with `wasm32-unknown-unknown` target)
- [`wasm-pack`](https://rustwasm.github.io/wasm-pack/)
- A static HTTP server (e.g., `python -m http.server`) to serve the ES module and `.wasm` file

### Build & Run

```sh
wasm-pack build --target web
```

Serve the project root over HTTP (opening `index.html` via `file://` won't load the WASM module):

```sh
python -m http.server 8000
```

Then open `http://localhost:8000` in your browser.

### Tests

Run the core Rust tests natively:

```sh
cargo test
```

## Project Structure

```text
src/
  core/       # Text processing, ORP, complexity, pacing, calibration, entity memory, state
  platform/   # Browser interop (importers, IndexedDB storage, wake lock)
  ui/         # Reader stage, controls, sheet menu, shelf, entity card, gestures, keyboard
styles/
  main.css    # Reader styling
web/
  boot.js     # Loads ./pkg/better_rsvp.js
  idb.js      # IndexedDB helper
  importers.js# PDF / EPUB / TXT import, wake lock, and haptics helpers
tests/
  core_tests.rs
docs/
  PACING_AND_MEMORY_PLAN.md
index.html    # Web app entry point
```

> **Note:** `index.html` loads `pdf.js` (`3.11.174`) and `JSZip` (`3.10.1`) from cdnjs for PDF and EPUB importing.
