# M1 Architecture Contract & Acceptance Spec — Core Culling Loop

**Owner (PM & Independent Verifier)**: AGY
**Implementer**: Codex
**Target Repo**: `/Users/speciahua/Documents/projects/RSImagin-Raw`
**Locked Renderer**: `backend-wgpu` (default & primary; keep `backend-glow` compilable as fallback feature)
**Platform Priority**: macOS (`arm64`) first-class parity, keeping Windows/Linux cleanly compilable via `#[cfg]`.

---

## 1. Real SD Card Benchmark Findings (Mandatory Fixes Entering M1)

We ran M0 `target/m0/wgpu` read-only against a real 93 GB Fujifilm SD card (`/Volumes/tfcard2/DCIM/103_FUJI` → `102_FUJI`: 1,371 × 54 MB `.RAF` + 1,371 × 12 MB `.JPG` + 1,712 `.xmp` + 18 `._*` AppleDouble files).
- **Wins**: Cold start 177.9 ms, scroll 544 frames with **0 dropped frames** (P50 16.66 ms, P95 16.94 ms, P99 17.37 ms), idle CPU 0.279%, 0 errors on all 948 real Fujifilm files in `103_FUJI`.
- **4 Real-World Issues to Fix in M1 (Hard Gates)**:
  1. **905 MB Peak RSS on 40MP Fujifilm files**: Decoding full 40MP JPEGs (~160 MB RGBA each × 4 workers) just to shrink to 256px thumbnails caused a ~700 MB transient RAM spike.
     - **Fix**: Thumbnail decode path MUST avoid full-resolution 40MP RGBA allocation! Specifically:
       - On macOS, inject a platform thumbnail decoder (via `imagin-core` trait, implemented in `imagin-platform` with `ImageIO` `CGImageSourceCreateThumbnailAtIndex` / `kCGImageSourceThumbnailMaxPixelSize`) OR fast EXIF thumbnail + DCT-scaled JPEG decode (`zune-jpeg` / `jpeg-decoder` scaling) so 256px/1024px thumbnails allocate only target-scale pixels (~1–4 MB transient, not 160 MB!).
       - Pure-Rust fallback (Win/Linux) should first check embedded EXIF IFD1 thumbnail (when `>= 160px` for grid thumbs) or DCT-scaled decode before full decode.
     - **Target on real 40MP Fujifilm SD card**: **Peak RSS ≤ 250 MB** (down from 905 MB!).
  2. **Viewport Scroll Churn (18,632 submitted / 18,380 cancelled / 159 discarded on 948 files)**:
     - M0 called `self.invalidate()` on every single row boundary, killing in-flight decodes for photos *still visible* on screen.
     - **Fix**: Split `folder_gen` (hard cancel everything on folder switch) from **incremental viewport pruning** (only drop queued jobs outside the current `visible + prefetch` set; NEVER cancel or discard in-flight jobs that are still in the active viewport!).
  3. **AppleDouble `._*` & Hidden Files**:
     - SD cards on macOS/exFAT contain `._DSCF*.JPG` / `._DSCF*.RAF` (4 KB AppleDouble metadata files). Directory scanner MUST skip hidden/dotfiles (`file_name.starts_with('.')`).
  4. **Dual XMP Sidecar Naming & Unknown Namespace Preservation**:
     - Real user SD card uses darktable-style `<filename>.xmp` (`DSCF2012.RAF.xmp`, `DSCF2012.JPG.xmp`) alongside Adobe-style `<stem>.xmp` (`DSCF2012.xmp`).
     - M1 MUST read BOTH conventions (preferring `<stem>.xmp` if present, else `<filename>.xmp`), write back to whichever sidecar exists (or `<stem>.xmp` when creating a new Adobe-compatible sidecar), and preserve all unknown namespaces (`crs:*`, `darktable:*`, `lr:*`, `dc:*`, child elements).
  5. **M0 Audit Cleanups**:
     - Upgrade `Ram` byte cache & `Textures` GPU cache from $O(N)$ linear scan to $O(1)$ LRU.
     - Align LibRaw params in `imagin-media/src/raw.rs` with original `RawWrapper.mm`: `use_camera_wb = 1`, `use_auto_wb = 0`, `no_auto_bright = 1`, `output_bps = 8`, `output_color = 1` (sRGB), plus configurable `half_size` for fast full-res preview.
     - Split frame benchmark reporting into **wall interval (P50/P95/P99 + dropped frames >33.3 ms)** AND **CPU update/render duration** so 60Hz VSync quantization isn't misread as jank.

---

## 2. M1 Functional Scope (Core Culling Loop Parity)

Keep the strict 4-crate DAG (`imagin-core` ← `imagin-media`, `imagin-core` ← `imagin-platform`, `imagin-ui` composes all three; `media` and `platform` NEVER depend on each other).

### 2.1 Multi-Root Folder Management & Real-Time FS Monitor
- **Multi-root sidebar**: Add/remove any number of root folders (local disks, external drives, SD cards), expand/collapse folder tree lazily, persist root folder list & last selected folder in app config (`~/Library/Application Support/...` on macOS).
- **Real-time watcher (`notify`)**:
  - Watch added roots, coalesce/debounce bursts (~300 ms for media/dirs, ~800 ms for sidecars `.xmp`/`.acr`).
  - Handle created/removed/renamed/modified media files and sidecar updates incrementally without wiping unrelated state.
  - **Clean eject hygiene**: Never hold long-lived open file handles on photos; remove/unmount root cleanly stops watching it.

### 2.2 RAW+Companion Deduplication & Photo Model (`imagin-core`)
- Supported desktop extensions aligned with original `Imagin-Raw`:
  - RAW: `dng, cr2, cr3, crw, nef, nrw, arw, srf, sr2, orf, rw2, raf, pef, ptx, srw, iiq, 3fr, erf, kdc, mef, mos, mrw, x3f`
  - Raster / Companion: `jpg, jpeg, png, tif, tiff, heic, heif, hif, webp, avif, jxl, psd`
  - Video (M1 thumbnail/placeholder + open externally): `mov, mp4, m4v, mkv, avi, mts`
- **RAW+Counterpart Pairing**: When a RAW and a counterpart (`jpg/jpeg/heic/heif/hif`, case-insensitive stem match) coexist in the same folder, show ONE grid item (the RAW) with a companion badge (`+JPG`, `+HEIC`, `+HIF`).
  - **SD card performance tip**: When a RAW has a companion JPEG or embedded JPEG, use the fast thumbnail path cleanly while preserving EXIF orientation.
  - Trash/delete of a paired item moves the RAW, its companion counterpart (if paired), and its XMP sidecar(s) together (aligned with Bridge/Imagin-Raw culling workflow), and `Cmd+Z` restores them together!

### 2.3 Virtual Thumbnail Grid, Layout Modes, Grouping & Minimap
- **Two grid layouts** (`G` key toggles, persisted):
  - **Compact grid**: narrow left/middle thumbnail strip (2–3 cols) giving maximum space to large preview.
  - **Large grid**: responsive multi-column thumbnail grid with compact preview.
- **Date grouping + Minimap**: Group photos by capture date (or flat when sorted by name/rating/size) with clean section headers + thin right-edge minimap scrubber when >1 group.
- **Multi-selection**: Single click, `Cmd+Click` (toggle), `Shift+Click` (range), `Cmd+A` (select all filtered), arrow keys (Up/Down/Left/Right) keeping selected photo scrolled into view.
- **Cell overlays (custom `egui::Painter`)**: Crisp dark theme, selection highlight, star rating dots/stars, color label bar/dot, companion badge (`+JPG`), rejected indicator (red `X` / dimmed overlay), `RAW` badge.

### 2.4 Large Preview, Zoom/Pan & EXIF Inspector
- **Preview panel**:
  - Instant display of cached thumb → seamless upgrade to `PreviewScreen` (1024–2048px) → `FullRes` on zoom.
  - Background prefetch of ±2 adjacent photos in current filtered order.
  - `Z` key (or double-click) toggles 100% zoom vs fit-to-view; scroll-wheel/pinch zoom + drag pan + compact **Zoom Minimap** overlay when zoomed in.
- **EXIF extraction & display** (non-blocking background pass, never stalls grid scroll):
  - Extract Camera Make/Model, Lens Model, Focal Length, Aperture (f-stop), Shutter Speed, ISO, Exposure Bias (EV), Capture Date, Resolution (orientation-adjusted), File Size.
  - Compact bottom bar + expandable extended EXIF popover/panel.

### 2.5 Full Culling Keyboard Workflow & Metadata Persistence
Align shortcuts 1:1 with original `Imagin-Raw` (using `Cmd` on macOS, `Ctrl` on Win/Linux):
- **Navigation**: Arrow keys (`Left/Right/Up/Down`), `Cmd+A`
- **Rating**: `1`–`5` set rating (`Cmd/Ctrl+0` clears rating; re-pressing current rating also clears)
- **Color Labels**: `6`–`0` apply label (`6`=Red, `7`=Yellow, `8`=Green, `9`=Blue, `0`=Purple, compatible with Adobe Bridge/Lightroom label names), `-` clears label
- **Approve / Reject**: `A` approves (same as `8` / Green), `X` or `Backspace`/`Delete` toggles **session-scoped Rejected state** (not persisted across folder changes unless user trashes)
- **Trash & Undo**: `Cmd+Backspace`/`Cmd+Delete` moves selected (or batch-delete rejected via context menu) to OS Trash; **`Cmd+Z` restores trashed batch back to original paths**!
- **Quick Filters**: `Opt+1`..`5` (rating), `Opt+6`..`0` (label), `Opt+X` (rejected), plus Filter & Sort UI popovers (Sort by Name / Capture Date / Modified Date / Rating / File Size, asc/desc).
- **View & External App**: `C` toggle sidebar, `G` toggle grid mode, `Z` toggle zoom, `Return` open selected photo(s) in chosen external editor.

#### Lossless Metadata Write Contract (Hard Gate)
- **RAW files**: Atomic write to `.xmp` sidecar (temp file in same dir → verify XML parse → atomic rename). Preserve all existing namespaces (`crs:*`, `darktable:*`, `lr:*`, `dc:*`) and update `xmp:Rating`, `xmp:Label`, `xmp:MetadataDate`.
- **Non-RAW files (`jpg/jpeg/png/tiff/tif/heic/heif/hif/psd`)**:
  - Pure-Rust lossless segment injection for JPEG (APP1 XMP) and PNG (iTXt XMP) without decoding/re-encoding pixel data.
  - On macOS (`imagin-platform`): thin `ImageIO` FFI (`CGImageDestinationCopyImageSource` with `kCGImageDestinationMergeMetadata`) for lossless embedded XMP on `heic/heif/hif/tiff/tif/psd` (and optionally JPEG/PNG verification).
  - **Forbidden**: NEVER silently re-encode pixel data! If lossless write is unsupported on a platform/format, return an explicit error (with optional user-configured fallback to `.xmp` sidecar).

### 2.6 Fast Cross-Platform Search & External Editor Integration
- **Search**: In-memory filename + folder-name index over added root folders with fast case-insensitive/fuzzy matching (e.g., `nucleo-matcher` or clean scored substring matcher), live updates from `notify`.
- **External Photo Apps (`imagin-platform`)**:
  - macOS: Discover installed photo editors (Lightroom, Photoshop, Capture One, Darktable, Affinity, Pixelmator, Preview, etc.) and open selected photos via `open -a` / LaunchServices; remember selected default editor.
  - Win/Linux: Clean `#[cfg]` fallback (`open` / default system handler).

### 2.7 Typography & Visual Craft
- Load macOS system UI + CJK fallback font (e.g. `PingFang SC` / `Hiragino Sans` / `SF Pro` or clean embedded subset) so Chinese/Japanese/Unicode folder & file names render cleanly without tofu boxes (`□□□`).
- Clean dark studio palette, restrained spacing, crisp 1px dividers, responsive hover/selection states.

---

## 3. M1 Acceptance Criteria (Independent Verification by AGY)

| Category | Gate / Verification Method |
|---|---|
| **Architecture & Build** | `cargo test --workspace --locked` 100% green; `imagin-core` has 0 UI/OS deps; `media` & `platform` remain decoupled; Win/Linux cross-check compiles; Release `wgpu` binary **≤ 12 MB** (only system dylibs) |
| **Real Fujifilm SD Card Benchmark** (`/Volumes/tfcard2/DCIM/103_FUJI` → `102_FUJI`, read-only) | **0 decode errors** (all 18 `._*` skipped); RAW+JPG paired counts exact (`103_FUJI` = 474, `102_FUJI` = 897); **Peak RSS ≤ 250 MB**; **≤ 1% dropped frames (>33.3 ms)**; **Idle CPU < 0.5%**; viewport scroll does NOT mass-cancel still-visible jobs |
| **Lossless Metadata Round-Trip** | Automated tests on copies of real/fixture `RAF` (both `.xmp` & `.RAF.xmp` darktable preservation), `JPG`, `PNG`, `TIFF`, `HEIC` verifying: pixel hash 100% identical, ICC profile preserved, EXIF orientation preserved, Adobe/darktable private fields preserved, Gain Map preserved, rating/label readable back cleanly |
| **Culling & Trash Undo** | Automated + interactive tests for 1–5 rating, 6–0 label, A approve, X reject, Opt+ filters, multi-select, paired Trash + `Cmd+Z` undo restore |
| **External Drive & FS Monitor** | File add/remove/sidecar modify events reflect live without crash; removing root stops watcher cleanly |

---

## 4. Naming Brainstorm Request (Bonus)

The user wants to name the project **`RS` + `<suffix>`** early in v1. At the end of M1 (or right away), please propose 3–5 concise `RS` + `?` naming ideas alongside your M1 completion summary so we can present our combined shortlist to the user!
