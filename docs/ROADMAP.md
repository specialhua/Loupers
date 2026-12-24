# Loupers Roadmap

## Product Positioning

**Loupers** is a lightweight desktop utility focused on fast photo culling, rating, and color labeling directly on local disks, external drives, and SD cards.

- **Pain points solved**:
  - **Lightroom Classic** requires importing photos into a managed catalog database before culling.
  - **Adobe Bridge** works on folders directly, but depends on the Creative Cloud suite and carries heavy install size, high memory usage, slow startup, and sticky drive handles.
- **Core promise**:
  - Small binary footprint, minimal dependencies, low CPU and memory usage.
  - **Never modifies image pixel data or image quality** — RAW files are never touched (all culling metadata goes to standard Adobe XMP sidecars); common rendered formats (`JPEG`, `PNG`, `HEIC`, `TIFF`, `PSD`) use lossless metadata-segment updates only.
  - Standardized Adobe Lightroom / Bridge compatible metadata so editing, color grading, and export stay in dedicated professional software.

---

## Completed (`v0.1.0`)

- Direct multi-root browsing, real-time filesystem monitoring (`FSEvents` on macOS), cross-root search
- RAW+companion deduplication (`+JPG` / `+HEIC` / `+HIF`) and paired Trash/undo (`Cmd+Z`)
- Fixed top/bottom vector-icon chrome, Follow System / Dark / Light themes, English & 简体中文 UI
- Preview mode (1–3 column adjustable strip + dominant preview) and full-width adaptive Grid (`G`), reveal-on-edge arrow scrolling
- Memory-conscious zoom (`1:1` embedded preview priority + serialized on-demand LibRaw fallback)
- Side-by-side 2–4 photo compare, burst similarity scan, fullscreen Review (`R` / `K`)
- SD card dual-backup ingest (`Copy to…`) and collision-checked batch rename
- Protocol-level EXIF sanitization + community-extensible [`data/exif_rules.json`](../data/exif_rules.json)
- Reproducible macOS `.app` bundle & `.zip` packaging via [`scripts/bundle_macos.sh`](../scripts/bundle_macos.sh)

---

## Released (`v0.2.0`) — Culling Ergonomics, Scalability & Automated Releases

On macOS, the sidebar shows volume names and source types. Offline folders can be removed from the list.
1. **[Done] Grid Spacebar quick-zoom overlay**: Pressing `Space` in full-width Grid mode opens a floating preview overlay with `1:1`/wheel/pinch zoom, pan, `←`/`→` stepping, and single-photo culling without disturbing Grid selection, scroll position, filters, or fixed chrome.
2. **[Done] Off-UI-thread batch XMP & rename**: Large-batch XMP write-back (rating/label/persisted reject), rename preflight, and batch rename execution run on background workers with progress, cancellation, partial-save/reverse-rollback reporting, and coalesced watcher updates.
3. **[In Progress — Functional Guardrails Done, 40 MP+ RSS Gate Open] 40 MP+ full-sensor demosaic memory testing & guardrails**: Multi-RAW & `--full-demosaic` zoom benchmark, single-allocation LibRaw RGBA output, preview concurrency bounds, and Compare `FullRes` anti-thrash/budget policy are implemented; 40 MP+ no-embedded-JPEG `wgpu` peak RSS still exceeds the `400 MB` release gate (see [`docs/M3.3-MEMORY.md`](M3.3-MEMORY.md)).
4. **[Done] GitHub Actions CI & automated releases**: PR/`main` CI (`.github/workflows/ci.yml` — `fmt`, `clippy`, `--locked` tests, macOS `wgpu`/`glow` builds `< 15 MB`) and tag-triggered releases (`.github/workflows/release.yml` — macOS `arm64` `.app`/`.zip`, plus cross-compiled Windows x64 GNU & Linux arm64 GNU artifacts explicitly marked unverified on target OS).

## Planned Milestones

### `v0.3` — Cross-Platform Runtime Parity
5. **Windows & Linux runtime verification and native OS integration**:
   - Real-machine testing on Windows x64 and Linux (`wgpu` & `glow`).
   - Native folder picker, reversible system Trash, and installed external editor discovery.
6. **Intel Mac (`x86_64`) verification**: Real-hardware testing and optional universal/x64 release builds.

### `v0.4` — Native macOS Media Enhancements
7. **Embedded video playback (`AVFoundation`)**: Lightweight in-app video preview on macOS using native `AVFoundation` (no bundled FFmpeg) so mixed photo/video SD cards can be culled in one pass.
8. **Metal HDR / EDR display verification**: Render HDR Gain Map photos with true EDR headroom on supported displays while keeping lossless metadata write-back intact.

---

## Explicit Non-Goals

To preserve Loupers' lightweight utility identity, the following are **intentionally out of scope**:

- **No managed catalog / SQLite photo database** or mandatory import workflow.
- **No image editing, RAW developing, cropping, or Adobe Camera Raw pipeline replication** — hand off to Lightroom, Photoshop, Capture One, darktable, etc.
- **No heavy bundled runtimes** (FFmpeg, ONNX/ML runtimes, Electron/Chromium).
- **No game controller culling (`gilrs`)** — too niche for the core workflow.
- **No non-culling side workflows**: iOS PhotoKit/iCloud sync, offline PDF client proofing, Instagram frame TIFF export, perspective correction, or multi-photo sequence video export.
