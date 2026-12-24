# Loupers — Agent & Contributor Guide

## Product Identity
Loupers is a lightweight, fast desktop **utility** written in Rust (`egui` + `wgpu`) for direct folder and SD-card RAW photo culling, rating, and color labeling.
It targets the gap left by **Lightroom Classic** (mandatory catalog database import) and **Adobe Bridge** (Creative Cloud dependency, multi-GB install/memory footprint, slow startup).

Read [`docs/ROADMAP.md`](docs/ROADMAP.md) before proposing new features or architectural changes.

## Hard Product Boundaries (Non-Goals)
Do **not** propose or implement:
- Managed catalog/library databases or import-first workflows.
- Image editing, color grading, cropping, or ACR-style RAW adjustment pipelines.
- Heavy bundled runtimes or bloated dependencies (FFmpeg, ONNX, Chromium/Electron, external i18n frameworks, `cmake`/`pkg-config` requirements).
- Game controller input (`gilrs`), iOS PhotoKit/iCloud, offline PDF proofing, Instagram frame export, or sequence-to-video export.

## Architecture Guardrails
1. **Acyclic 4-crate workspace** — strictly preserve dependency direction:
   - `loupers-core`: pure domain logic (catalog, XMP, burst clustering, archive planner, EXIF rules). No OS/UI coupling.
   - `loupers-media`: decode pool, caches, vendored LibRaw `0.22.0` (`cc` build), EXIF/similarity extraction. Must **not** depend on `loupers-platform`.
   - `loupers-platform`: OS services (picker, reversible Trash, ImageIO lossless metadata, editor discovery, `notify` watcher). Must **not** depend on `loupers-media`.
   - `loupers-ui`: `egui` shell, fixed chrome, themes, vector icons, pure-Rust typed `i18n.rs`.
2. **Declarative EXIF normalization**: Never hardcode camera-brand display overrides in Rust code. Fix generic protocol issues in `loupers-media/src/fast.rs` and put brand/camera/lens display rules in [`data/exif_rules.json`](data/exif_rules.json).
3. **UI discipline**: Keep top and bottom chrome fixed across Preview and full-width Grid (`G`) modes; use semantic `Palette` tokens (no hardcoded dark grays); keep all icons vector-drawn via `icons.rs`.

## Data Safety & Performance Gates
- **Pixel-lossless rule**: Never modify RAW source bytes (write standard Adobe `<stem>.xmp` and sync existing `<filename>.xmp`). For JPEG/PNG/HEIC/TIFF/PSD, update metadata segments losslessly or fail explicitly — never silently re-encode pixels.
- **Read-only test discipline**: Never write, rename, or trash files on user SD cards or external media during automated tests or benchmarks; copy fixtures to `tempfile::tempdir()` for mutation tests.
- **Footprint & performance targets**:
  - Single lightweight release binary (`< 15 MB`, currently ~7.8 MB on macOS arm64, system libraries only).
  - Real SD-card scrolling peak RSS `<= 250 MB`, slow frames (`> 33.3 ms`) `<= 1%`, idle CPU `<= 2%`.
  - **Default RAW zoom** requires peak RSS `<= 400 MB` (400,000,000 bytes), including embedded JPEG, companion JPEG and 40.8 MP half-size LibRaw fallback.
  - **Explicit full-sensor decoding** has separate [proposed memory targets](docs/ROADMAP.md#proposed-performance-and-safety-checks). For 40.8 MP, aim for `<= 900 MB` initially and `<= 700 MB` later. These targets are pending validation.
  - **Both zoom modes** must complete all five benchmark images with zero errors, `full_peak == 1` and `preview_peak <= 2`. Require five full-sensor decodes for `--full-demosaic`. Report decode paths, dimensions and peak RSS separately by mode.
  - [`bench_zoom.sh`](scripts/bench_zoom.sh) still exits nonzero above 400 MB in either mode. Report its actual result alongside the mode-specific target. Passing the functional checks alone does not establish a benchmark pass.

## Standard Verification Commands
```sh
cargo fmt --all --check
cargo test --workspace --locked
cargo build --release --locked
./scripts/bundle_macos.sh   # macOS .app + .zip packaging
```

Use this guide for current development rules and [the roadmap](docs/ROADMAP.md) for priorities and proposed targets. Files under `docs/M*` record milestone-specific requirements, acceptance decisions and measurements. Preserve their original results when adding later context.
