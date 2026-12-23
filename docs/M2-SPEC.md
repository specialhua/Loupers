# M2 Architecture Contract & Acceptance Spec — Loupers (Plan A: Fast Culling, Compare & Archive)

**Owner (PM & Independent Verifier)**: AGY
**Implementer**: Codex
**Target Repo**: `/Users/speciahua/Documents/projects/RSImagin-Raw`
**Product Name**: **`Loupers`** (binary: `loupers`, macOS config dir: `~/Library/Application Support/Loupers/`)
**Locked Renderer**: `backend-wgpu` (keep `backend-glow` compilable as fallback feature)
**Platform Priority**: macOS (`arm64`) first-class parity, keeping Windows/Linux cleanly compilable via `#[cfg]`.

---

## 0. Scope Decision (Plan A — Approved by User)

Focused strictly on the real-world **SD card fast culling → burst compare → archive/backup** workflow:
- **In Scope**:
  1. **Part 0**: M1 bugfixes (2 real-user UI bugs + 2 independent-audit findings) & brand rename to **`Loupers`**.
  2. **Part 1**: Multi-photo side-by-side compare (synced zoom/pan) + fast two-stage burst/similar photo detection & full-screen Review mode.
  3. **Part 2**: SD card ingest & simultaneous dual-backup (`CopyTo`) + safe in-place Batch Rename.
- **Explicitly Out of Scope for M2** (dropped to stay lightweight & focused):
  - Offline PDF client proofing
  - Instagram frame TIFF export
  - Perspective correction

Keep the strict 4-crate DAG: `loupers-core` (pure domain/traits, zero UI/OS deps) ← `loupers-media` & `loupers-platform` (zero mutual dependency) ← `loupers-ui` (`loupers` binary).

---

## 1. Part 0 — M1 Bugfixes & Brand Rename (`Loupers`)

Complete and verify Part 0 first (then make a clean git commit for M1+Rename baseline before starting Parts 1–2):

### 1.1 Mandatory Bugfixes
1. **Remove hardcoded `/Volumes/tfcard2` read-only guard** (`xmp.rs::editable()`):
   - Delete the hardcoded `/Volumes/tfcard2` path check so users can actually rate, label, and trash photos on their SD cards.
   - Retain `--read-only` CLI flag and automated benchmark read-only enforcement (as well as symlink protection).
2. **Fix mouse wheel / trackpad scrolling not working in thumbnail grid** (`views.rs::grid()`):
   - **Root cause found in audit**: `ScrollArea::vertical()` defaults to `auto_shrink([true, true])` and `show_viewport` only called `ui.set_height(y)` without reserving full horizontal width (`allocate_space` / `set_min_size`), causing the scroll area hitbox to collapse horizontally so wheel events over grid cells were ignored.
   - **Fix**: Set `.auto_shrink([false, false])` on `ScrollArea::vertical()`, reserve full content bounds `vec2(ui.available_width(), y)` inside `show_viewport`, and verify mouse wheel, trackpad two-finger scroll, scrollbar drag, and date minimap scrub all work seamlessly anywhere over the grid.
3. **Fix arrow-key `↓`/`↑` keeping selection stuck in upper half** (`views.rs::grid()`):
   - **Root cause found in audit**: `target = Some(y)` snapped the selected row's top edge `y` directly to the top of the viewport on every keypress.
   - **Fix**: Center the focused row vertically in the viewport (`y + ROW_HEIGHT * 0.5 - viewport_height * 0.5`, clamped to `[0.0, (total_height - viewport_height).max(0.0)]`), matching original `Imagin-Raw`'s "Keep selected photo centered" behavior.
4. **Toggle-off on repeat rating/label keypress** (`actions.rs`):
   - Re-pressing the same star key (`1–5`) when selected photo(s) already have that rating clears rating to `0`.
   - Re-pressing the same label key (`6–0` / `A`) when selected photo(s) already have that label clears label to `""`.
   - Keep `Cmd/Ctrl+0` (clear rating) and `-` (clear label) working as well.

### 1.2 Brand Rename → `Loupers`
- Rename workspace crates & binary cleanly:
  - `crates/loupers-core`, `crates/loupers-media`, `crates/loupers-platform`, `crates/loupers-ui` (binary `loupers`).
- Window title `"Loupers"`, sidebar header `"LOUPERS"`.
- macOS settings directory: `~/Library/Application Support/Loupers/settings.json` (if missing and legacy `RSImagin-Raw/settings.json` exists, read once as migration fallback).
- Update `README.md` and `scripts/bench_m1.sh` binary references cleanly.

### 1.3 Lightweight Strongly-Typed i18n (`loupers-ui/src/i18n.rs`, Zero Extra Dependencies)
- **Design**: Pure Rust strongly-typed dictionary with **zero third-party i18n crates**:
  - `pub enum LangSetting { Auto, En, ZhHans }` (persisted in `settings.json`, default `Auto`).
  - `pub enum Lang { En, ZhHans }` resolved from `LangSetting` + OS locale (`loupers-platform` detects macOS `AppleLanguages` / `LANG` / `LC_ALL`, fallback `En`).
  - Strongly-typed `Strings` struct / trait methods (e.g., `s.toolbar_filter`, `s.selected_count(n)`), using exhaustive `match lang` so the Rust compiler guarantees **zero missing translations** and **zero key typos** across every UI string (toolbar, sidebar, filter/sort/editor menus, context menu, EXIF panel, status messages, Compare/Review mode, CopyTo & Rename dialogs).
- **Live Switching**: Language selector in toolbar/settings (`Auto / English / 简体中文`) switches the entire UI immediately with no app restart.
- **CJK Font Hygiene**: When `Lang::ZhHans` is active (or switched to at runtime), immediately ensure the OS system CJK sans-serif fallback font is loaded (macOS `PingFang.ttc` / `Hiragino Sans GB` / `STHeiti`, Windows `msyh.ttc`, Linux `NotoSansCJK`) without regressing cold-start time (<300 ms) or rendering tofu (`□□□`).
- Note: Automated benchmark mode (`--bench-scroll`) continues to work deterministically regardless of system locale.

### 1.4 Adobe Lightroom / Photoshop / Bridge / Darktable XMP Compatibility
1. **Adobe `<stem>.xmp` Always Written for RAW**:
   - Reading RAW metadata checks `<stem>.xmp` first, then `<filename>.xmp` (darktable convention).
   - Writing RAW metadata MUST always create/update Adobe-standard `<stem>.xmp` (e.g. `DSCF2012.xmp`) so **Lightroom & Photoshop (Camera Raw)** always read ratings/labels directly; if a darktable-style `<filename>.xmp` (e.g. `DSCF2012.RAF.xmp`) also exists in the same folder, atomically sync `xmp:Rating`/`xmp:Label`/`xmp:MetadataDate` into it too while preserving all `darktable:*` fields!
2. **Color Label Set Interoperability (Lightroom + Bridge)**:
   - On **read**, recognize BOTH Lightroom default names (`Red / Yellow / Green / Blue / Purple`) AND Adobe Bridge/ACR default names (`Select / Second / Approved / Review / To Do`) mapped cleanly to the 5 color slots.
   - On **write**, default to **Lightroom standard** (`Red / Yellow / Green / Blue / Purple`), with a persisted setting (`LabelSet::Lightroom` / `LabelSet::Bridge`) allowing users to switch to Bridge names (`Select / Second / Approved / Review / To Do`).
3. **Optional Persistent Reject (`xmp:Rating="-1"`)**:
   - Add a persisted setting (default `false` — session-scoped reject matching original Imagin-Raw) to optionally persist Rejected (`X`) as `xmp:Rating="-1"` (recognized as Reject by Adobe Bridge, Camera Raw, and Lightroom); reading `xmp:Rating == -1` initializes `rejected = true`.

---

## 2. Part 1 — Side-by-Side Compare & Burst Duplicate Review

### 2.1 Multi-Photo Side-by-Side Compare (Synced Zoom & Pan)
- When **2 to 4 photos** are selected in the grid (via `Cmd+Click` / `Shift+Click`), the right preview area automatically switches to a responsive **side-by-side compare grid** (1×2, 1×3, 2×2), with a toolbar toggle for **Sync Zoom/Pan** (default ON) and **1:1 Focus Check (`Z`)**.
- Each tile displays filename, compact EXIF (shutter/aperture/ISO), star rating, label bar, and Rejected overlay; hovering a tile allows direct quick-rating/reject or clicking to focus.
- Supports toggling into full-screen **Compare / Review overlay** (`R` key or toolbar button, `Esc` exits and restores keyboard focus to thumbnail grid).

### 2.2 Two-Stage Burst / Similar Photo Detection (No $O(n^2)$ Matrix)
- Implemented in `loupers-core` (clustering & sparse graph traits/logic) + `loupers-media` (feature extraction + SSIM):
  1. **Stage 1 — Compact Features**: Compute 64-bit perceptual hash (`dHash`/`pHash`) + compact RGB/Lab color histogram (e.g. 3×16 bins) from fast thumbnails (reusing existing thumbnail decoder, streaming with progress & cancellation!).
  2. **Stage 2 — Candidate Retrieval + Fine Re-Rank**:
     - Index hashes in a **BK-tree** (Hamming distance) + prioritize temporal neighbors (capture timestamp delta window for burst shots).
     - Re-rank candidate pairs using lightweight thumbnail **SSIM** (`64×64` grayscale/luma) + color histogram distance to produce a normalized similarity score `[0.0, 1.0]`.
  3. **Sparse Graph Storage & Re-Clustering**:
     - Store ONLY sparse edges above the loosest threshold (`similarity >= 0.50`, i.e. `distance <= 0.50`) — ZERO dense $n \times n$ matrix!
     - Re-clustering at preset thresholds (**50% / 65% / 75% / 90%**) runs in milliseconds without re-scanning.
     - Enforce **representative-bounded clustering** (every member must be within threshold of the group representative / medoid, preventing single-linkage chaining drift).
- **Full-Screen Review Mode UI**:
  - Header bar: `Group X / N — K photos (XX% similarity)`, threshold selector, Previous/Next group (`[` / `]`), Close (`Esc`).
  - Side-by-side synced zoom/pan view of all photos in the current group (paginated cleanly if group > 4).
  - Full culling shortcuts active inside Review Mode (`1–5`, `6–0`, `A`, `X`, `Z`) plus a dedicated **"Keep Focused, Reject Others"** shortcut/button to cull bursts in one keystroke.

---

## 3. Part 2 — SD Card Ingest (`CopyTo`) & Batch Rename

### 3.1 SD Card Ingest & Dual-Backup Copy (`CopyTo`)
- Entry points: Toolbar button & grid context menu ("Copy to..." for current selection, or quick filter option: *Selected / Approved / Non-Rejected*).
- **Modal / Sheet UI**:
  - **Primary Destination** (native folder picker on macOS + path input)
  - **Optional Backup Destination** (simultaneous second copy to external HDD/NAS)
  - **Folder Organization**:
    - Organize by Year (`YYYY`), Month (`MM`), Day (`DD`), optional Join Date (`YYYY-MM-DD`)
    - Optional Event Name suffix (e.g., `2025-08-12_FujiTrip`)
    - Optional Camera Model subfolder
    - Optional `JPG/` subfolder for companion JPEGs
  - **Filename Options**: Keep original OR rename by EXIF date (`YYYYMMDD_HHMMSS`), optional custom prefix, optional sequential numbers (`0001`).
  - **Live Destination Preview**: Show sample resolved destination path(s) before clicking Start.
  - Persist `CopyTo` preferences & last destinations in `settings.json`.
- **Execution Engine (`loupers-core` / `loupers-platform`)**:
  - Background worker thread with real-time progress (`copied / total`, current filename, bytes/sec) and **Cancel** button (cancels cleanly between files, removes any partial `.tmp` file).
  - **Bundle Integrity**: Copies RAW + paired companion (`.JPG`/`.HEIC`/`.HIF`) + `.xmp` sidecar(s) together consistently (using matching base name if renaming).
  - **Safety**: Writes to `.loupers-copy.tmp` in destination dir → verifies byte count matches source → atomic rename. Never silently overwrites existing files (explicit collision policy: skip or auto-dedupe suffix `_1`, configurable, default safe-skip/report).
  - **Read-only awareness**: Allowed even when source SD card is `--read-only` (source is only read; destination must be writable!).

### 3.2 Safe In-Place Batch Rename (`Rename`)
- Entry point: Context menu / toolbar ("Rename..." for ≥1 selected photos; disabled in `--read-only` mode).
- **Modal / Sheet UI**:
  - Pattern options: EXIF capture date (`YYYYMMDD_HHMMSS`), custom prefix/base name, sequential counter (start index + zero-padding width).
  - **Live Preview Table**: Shows `Old Name → New Name` for every selected photo + highlights any conflicts in red before allowing Apply.
- **Execution Engine**:
  - Pre-flight check: verifies zero collisions among target names and existing files on disk before renaming a single file.
  - Renames full bundle together (`RAW` + paired companion + `.xmp` / `.<ext>.xmp` sidecars) with rollback on unexpected I/O failure.

---

## 4. M2 Acceptance Criteria (Independent Verification by AGY)

| Category | Acceptance Gate |
|---|---|
| **Architecture & Build** | `cargo test --workspace --locked` 100% green; `cargo fmt --all --check` green; 4-crate DAG intact; `loupers` `wgpu` Release binary **≤ 12 MB** (system dylibs only); Win x64 & Linux arm64 cross-compile cleanly |
| **Part 0 Bugfixes, i18n & Adobe XMP** | Mouse wheel & trackpad scroll work anywhere over thumbnail grid; `↓`/`↑` centers focused row; repeat rating/label key toggles off; `/Volumes/tfcard2` no longer hardcoded-blocked; all user-facing branding/paths cleanly say `Loupers`; pure-Rust strongly-typed `i18n` (`Auto / English / 简体中文`) compiles exhaustively with 0 extra i18n crates, hot-switches cleanly, and renders Chinese UI with zero `□□□` tofu; RAW write creates/updates Adobe `<stem>.xmp` AND syncs existing darktable `<file>.xmp`; reads both LR & Bridge label sets with LR default + Bridge option; optional `xmp:Rating="-1"` reject tested |
| **M1 Real SD Card Parity** | Re-run `./scripts/bench_m1.sh` on `/Volumes/tfcard2/DCIM/103_FUJI` → `102_FUJI`: **Peak RSS ≤ 250 MB**, **0 decode errors**, **≤ 1% dropped frames (>33.3 ms)**, **Idle CPU < 0.5%** |
| **Duplicate Finder & Compare** | Unit tests for BK-tree + sparse clustering + representative bound (no chaining drift); runs on real 897-photo `102_FUJI` folder in bounded memory with instant threshold re-clustering; synced zoom/pan & "Keep Focused, Reject Others" verified |
| **CopyTo & Batch Rename** | Integration tests on temporary copies of real paired `RAF + JPG + .RAF.xmp` bundles verifying: primary + backup byte-for-byte identity, date/camera/event folder rules, cancellation leaves 0 `.tmp` files, collision protection never overwrites, batch rename bundle consistency & rollback |
