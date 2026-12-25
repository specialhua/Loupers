# Loupers

**English** | [简体中文](README.zh-CN.md)

A lightweight, fast RAW photo culling and organization desktop app written in Rust (`egui` + `wgpu`) — built for direct folder and SD-card workflows with no import step or managed library.

> **[Download v0.3.0](https://github.com/specialhua/Loupers/releases/tag/v0.3.0)**: macOS Apple Silicon (`arm64`) is the primary verified platform (Intel Mac is unverified). Windows x64 GNU and Linux ARM64 GNU cross-compiled release artifacts are built in CI via `cargo-zigbuild`, with native runtime verification still pending.

## Screenshots

<p align="center">
  <img src="docs/screenshots/主界面-暗色.webp" alt="Main 3-pane Preview workspace (Dark theme)" width="100%" />
  <br />
  <sub>Main 3-pane Preview workspace — Dark theme</sub>
</p>

<p align="center">
  <img src="docs/screenshots/主界面-浅色.webp" alt="Main 3-pane Preview workspace (Light theme)" width="100%" />
  <br />
  <sub>Main 3-pane Preview workspace — Light theme</sub>
</p>

<p align="center">
  <img src="docs/screenshots/相似度为组进行选片.webp" alt="Fullscreen similarity burst review and side-by-side comparison" width="100%" />
  <br />
  <sub>Fullscreen similarity burst review &amp; side-by-side comparison</sub>
</p>

<table>
  <tr>
    <td align="center" width="50%">
      <img src="docs/screenshots/大图预览.webp" alt="Grid Space quick-look overlay" width="100%" />
      <br />
      <sub>Grid <code>Space</code> quick-look overlay</sub>
    </td>
    <td align="center" width="50%">
      <img src="docs/screenshots/拒绝筛选界面.webp" alt="Rating, color label and rejected filter" width="100%" />
      <br />
      <sub>Rating, color label &amp; rejected filter</sub>
    </td>
  </tr>
</table>

## Features

- **Folder sources** — distinguish identically named folders by volume on macOS. Select an offline source and click `−` to remove it from the sidebar without deleting any files.
- **Multi-root folder browsing** — open local disks, external drives, or SD cards directly with no catalog database or import step
- **Real-time monitoring & instant search** — live directory/sidecar updates (`FSEvents` on macOS) and cross-root filename/folder search
- **Supported formats** — major camera RAWs via LibRaw (`RAF`, `NEF`, `ARW`, `CR2`, `CR3`, `DNG`, etc.) plus `JPEG`, `PNG`, `HEIC`/`HEIF`/`HIF`, `TIFF`, and `PSD` (videos open in your external player; exact decoding/metadata support varies by format and OS)
- **RAW+companion deduplication** — pairs RAW + `JPG`/`HEIC`/`HIF` into one card (`+JPG` badge) and moves, copies, or renames paired files and sidecars together
- **Preview & full-width Grid views** — adjustable 1–3 column strip + dominant preview pane, or full-width adaptive Grid (`G`; `Space` quick-look zoom overlay; double-click any photo to return to Preview)
- **RAW preview source** — Click the source badge in Preview, Grid quick look, Compare or Review. The choice applies across photos and is saved. Auto tries a suitable embedded JPEG, a companion JPEG, then half-size RAW. Choose Companion JPEG first for the camera’s standalone JPG, Embedded JPEG first for the preview inside the RAW, or Half-size RAW for a budgeted LibRaw decode. The badge shows the actual source and decoded size, including fallbacks. `Z` uses that source for 1:1.
- **Culling & Adobe XMP compatibility** — 1–5 star ratings, 5 color labels (Lightroom / Bridge naming), session reject or optional XMP `-1` persistence, off-UI-thread batch XMP write-back with progress/cancel, and reversible Trash on macOS (`Cmd+Z`)
- **Side-by-side compare & burst review** — automatic 2–4 photo compare with synced/independent zoom & pan, similarity burst scan, and fullscreen Review (`R`, `K` to keep focused and reject the rest of the group)
- The similarity scan runs in the background. It reuses unchanged photos in the current folder and regroups at 50%, 65%, 75% or 90% without decoding again. See the [10,000-photo benchmark](docs/PHASE2.md).
- **SD card dual-backup ingest & batch rename** — `Copy to…` with date/event/camera/`JPG/` folder rules and optional simultaneous backup, plus background pre-flight collision-checked batch rename with reverse-order rollback on cancel/failure
  - **Verify copies (CRC32)** is off by default. Loupers reads each destination back once before publishing the photo, companions and sidecars. This takes extra time. The check compares each copy with the bytes read from the card. It cannot detect damage already present in those bytes. Cancellation or a mismatch during verification discards the current bundle and leaves earlier copies in place.
- **Native themes & bilingual UI** — Follow System / Dark / Light themes, built-in `English` & `简体中文`

## Measured Performance (`v0.1.0`)

Measured on Apple M4 (macOS) with the release `wgpu` build against a real Fujifilm X-T3 SD card (`1,371` RAW+JPG pairs across two folders, ~57–59 MB `.RAF` each, `--read-only`):

| Metric | Loupers (`v0.1.0`) |
| --- | --- |
| Release binary size | **7.8 MB** (7.4 MiB, single binary, system libs only) |
| Thumbnail scrolling RSS (897 pairs) | **~156 MB** (0 slow frames `> 33.3 ms`) |
| Zoom / `1:1` peak RSS (5 consecutive `.RAF`) | **~376 MB** (serialized on-demand `FullRes`) |
| Idle CPU | **< 0.3%** |

*Scrolling uses a fixed 4-column benchmark; zoom measurements use embedded 4416 × 2944 JPEG previews rather than full-sensor demosaic. Detailed milestone reports live in [`docs/`](docs/).*

## Before Using Your Originals

- Start with `--read-only` when trying a new folder or SD card.
- **Batch Rename has no `Cmd+Z` undo** — review the preview table and back up originals first.
- Enabling **Save rejects in XMP (-1)** overwrites any existing star rating on rejected photos (un-rejecting writes `0`); by default, rejects stay in memory only.
- Moving a paired RAW to Trash moves its companion image and existing sidecars (`<stem>.xmp` / `<filename>.xmp`) together; undo history lasts for the current session only.
- **Pixels and file attributes** — JPEG previews are for display only. Ratings and labels still go to the RAW’s `<stem>.xmp` and any existing `<filename>.xmp`. RAW bytes stay untouched and rendered images receive lossless metadata updates only. Replacement is atomic per file. Multiple hard links block replacement. On macOS, existing targets’ extended attributes and ACLs are copied and checked before replacement. A failed check stops the write. The two sidecars commit separately, and a failed second replacement reports a partial save.

## Keyboard & Mouse Shortcuts

| Input | Action |
| --- | --- |
| `↑` `↓` `←` `→` | Navigate photos (reveal-on-edge scroll) |
| `Cmd+A` / `Cmd+Click` / `Shift+Click` | Select all / toggle / range select |
| `1`–`5` / `Cmd+0` | Set star rating (repeat key to clear) / clear rating |
| `6`–`0` / `-` | Apply color label (Red..Purple; repeat to clear) / clear label |
| `A` / `X` (`Del`) | Approve (Green) / toggle Reject |
| `Opt+1`–`5` / `Opt+6`–`0` / `Opt+X` | Filter by rating / color label / rejected |
| `C` / `G` / `Z` | Toggle sidebar / toggle Grid & Preview / toggle `1:1` & Fit zoom |
| `J` | Switch between the companion JPEG and half-size RAW. Use the badge to return to Auto. |
| `F` | Load full-resolution RAW from the source menu or press `F`. Confirm memory use once per app session. Each photo still gets a budget check. Loading preserves zoom, and Fit keeps the full-resolution source. Switch photos or choose another source to exit. Press `Esc` to cancel loading. |
| `Space` | Quick-look zoom overlay in Grid (`←` `→` step, `Z`/double-click `1:1`, `Space`/`Esc` close) |
| Wheel / Pinch / Drag / Double-click | Zoom / pan / toggle `1:1` (double-click in Grid opens Preview) |
| `R` / `[` `]` / `K` / `Esc` | Fullscreen Review / prev & next group / keep focused & reject group / exit |
| `Return` | Open selection in external editor |
| `Cmd+Del` / `Cmd+Z` | Move paired bundle to Trash / undo last Trash *(macOS)* |

*On Windows and Linux, use `Ctrl` and `Alt` in place of `Cmd` and `Opt` (Trash/undo is currently macOS-only).*

### Reviewing bursts

Choose **Bursts** to scan the folder. Choose **Auto** or **1–5 columns** at the bottom. The app saves this setting independently of the preview strip. Move horizontally across a cover to see the frames. In 1–3 columns, pause on a frame for a sharper preview. Click the group number at the top to jump, or navigate with the arrow keys. Press `Space` for a single preview. Double-click or press `Enter` to compare. Within results, `G` switches between overview and comparison, `[` and `]` change groups, and `Esc` goes back one level.

Click the frame number to jump across pages. **K** keeps the focused frame and rejects every other frame in the group, including other pages. Optional automatic advance waits for success. Rejects stay in memory unless **Save rejects in XMP (-1)** is enabled in a writable session. The overview uses current marks and session keeps to filter groups. Changing similarity reuses the scan.

## Build & Run

### Requirements
- Rust toolchain (`cargo` / `rustc`)
- **macOS**: Xcode Command Line Tools (LibRaw `0.22.0` is vendored and compiled via `cc` — no `cmake` or `pkg-config` needed)

```sh
cargo build --release --locked
./target/release/loupers

# Open folder(s) safely in read-only mode
./target/release/loupers --read-only --folder "/path/to/photos" --folder-b "/path/to/other"
```

Common flags:
- `--read-only` — disables metadata write-back, Trash/undo, rename, and external open (`Copy to…` to a separate destination remains available)
- `--workers N` — decode worker count for thumbnails/previews (default `4`; `FullRes` zoom decode is always serialized)
- `--full-demosaic` — requires `--bench-zoom`. Runs noninteractive full-sensor RAW benchmarks without fallback.
- OpenGL (`glow`) fallback build: `cargo build --release --locked -p loupers-ui --no-default-features --features backend-glow`

Verify locally:

```sh
cargo fmt --all --check
cargo test --workspace --locked
```

## Platform Status

| Capability | macOS (Apple Silicon) | Windows / Linux |
| --- | --- | --- |
| Native folder picker | Supported | Manual path entry |
| Reversible Trash & undo | Supported | Not implemented |
| External editor discovery | Supported | System default open |
| RAW XMP sidecar read/write | Supported | Implemented (unverified runtime) |
| JPEG / PNG embedded XMP write | Supported (lossless) | Implemented (unverified runtime) |
| HEIC / TIFF / PSD metadata write | Supported via `ImageIO` (lossless) | Not implemented |

## Configuration & Custom EXIF Rules

Settings path:
- **macOS**: `~/Library/Application Support/Loupers/settings.json`
- **Linux**: `~/.config/Loupers/settings.json`
- **Windows**: `%APPDATA%\Loupers\settings.json`

To customize camera or lens display names locally, place an `exif_rules.json` file next to `settings.json` using the schema in [`data/exif_rules.json`](data/exif_rules.json). User entries take precedence over built-in rules.

## Architecture

- **UI**: `egui` (`eframe` + `wgpu`, optional `glow`), vector-drawn icons, Follow System / Dark / Light themes
- **Decoding**: Vendored **LibRaw 0.22.0**, `zune-jpeg` embedded high-res extraction, EXIF/DCT thumbnails, macOS `ImageIO`
- **Metadata**: Lossless XMP writer (RAW sidecars + embedded JPEG/PNG/ImageIO) and protocol-level EXIF sanitizer with [`data/exif_rules.json`](data/exif_rules.json)
- **FS Monitoring**: `notify` (`FSEvents` on macOS)

<details>
<summary>4-crate acyclic workspace layout</summary>

- `crates/loupers-core` — pure domain logic (catalog, XMP, burst clustering, archive planner, EXIF rules)
- `crates/loupers-media` — decode worker pool, RAM/disk caches, LibRaw wrapper, similarity extraction
- `crates/loupers-platform` — OS services (picker, reversible Trash, ImageIO metadata, editor discovery, watcher)
- `crates/loupers-ui` — `egui` shell, viewport renderer, themes, vector icons, and i18n

</details>

## Roadmap

See [`docs/ROADMAP.md`](docs/ROADMAP.md) for the full product positioning, planned milestones, and explicit non-goals. Highlights:
- **v0.2.0**: Grid `Space` quick-zoom overlay, off-UI-thread batch XMP/rename, and GitHub Actions CI/release workflows are in place; 40 MP+ no-embedded-JPEG memory optimization remains open ([`docs/M3.3-MEMORY.md`](docs/M3.3-MEMORY.md))
- **v0.3.0** adds safer metadata writes, explicit full RAW decoding, incremental similarity scans and adjustable burst review.
- **Later**: Windows / Linux runtime verification & native OS integration, Intel Mac verification
- **Later**: Native macOS `AVFoundation` video playback & Metal HDR / EDR display verification

*(Local macOS `.app` packaging is available via `./scripts/bundle_macos.sh`; tag pushes `v*` trigger `.github/workflows/release.yml` for macOS `arm64` plus cross-compiled unverified Windows x64 GNU / Linux ARM64 GNU artifacts.)*

## Contributing

Issues, bug reports, and ideas are welcome.

If a third-party lens, adapter, or camera body displays awkwardly, feel free to open a PR adding a rule to [`data/exif_rules.json`](data/exif_rules.json) — `cargo test --workspace --locked` automatically checks syntax and duplicates.

## Acknowledgements

- **[Imagin RAW](https://github.com/cristibaluta/Imagin-Raw)** by Cristian Baluta — the native macOS RAW browser that inspired Loupers' workflow, layout philosophy, and lightweight design goals.
- **[LibRaw](https://www.libraw.org/)** (vendored `0.22.0`, licenses in `crates/loupers-media/vendor`), **[egui / eframe](https://github.com/emilk/egui)**, and **[wgpu](https://wgpu.rs/)**.
