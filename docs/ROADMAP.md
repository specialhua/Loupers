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

The six phases below set the order of work. Release numbers remain open. The published v0.2.0 results and current benchmark checks remain unchanged.

| Phase | Outcome | Acceptance check |
|---|---|---|
| 1 | Safe writes and predictable large-RAW previews | Switching preview sources leaves the photo and its metadata targets unchanged |
| 2 | Responsive browsing and lower memory use | Repeatable SD-card scrolling and zoom results within the default budgets |
| 3 | Verifiable backups and simpler maintenance | Detect corrupted copies and test failure handling independently of the UI |
| 4 | Higher-resolution inspection on demand | Measure savings at the same visible detail and verify recovery after zoom |
| 5 | Cross-platform runtime parity | Verify native workflows on target hardware |
| 6 | Native macOS media support | Verify mixed-media culling and HDR display on supported Macs |

### Phase 1 — Protect files and make full RAW decoding explicit

- [ ] **Preserve file attributes on metadata writes.** Keep atomic replacement. Preserve macOS extended attributes and ACLs on existing XMP sidecars and rendered images, or fail before replacement. Reject unsafe changes to multiply linked files. Test both sidecar naming conventions, hard links and embedded writes. Distinguish pixel preservation from filesystem guarantees in both READMEs.
- [ ] **Check memory before decoding.** Inspect RAW dimensions after opening and before unpacking. Estimate sensor, working and output buffers for the requested mode, configure LibRaw's allocation limit and retain final output checks. Reject unsafe dimensions early. Budget PNG and TIFF thumbnail fallback before full-frame allocation, retaining native scaling and embedded previews where available.
- [ ] **Prefer JPEG for large RAWs.** Apply the following behavior consistently in Preview, Grid quick look, Compare and Review. Use estimated decode cost to identify expensive files. Include 40 MP and larger samples in testing.

| User action or condition | Expected behavior |
|---|---|
| Browse, zoom or press `Z` | Prefer a suitable embedded JPEG, then a matched JPEG companion. Show the active source and its decoded dimensions. 1:1 refers to that source. |
| Neither JPEG is usable | Use a budgeted half-size RAW preview when safe. Otherwise retain the best available preview and explain the limit. Never trigger automatic full-sensor demosaic. |
| Explicitly request full-resolution RAW | Show the estimated memory cost and potential delay. Start only after confirmation and a successful budget check. Cancel keeps the current view. |
| Switch photos, cancel or encounter an error | Discard stale results. Keep a usable preview where possible, report failures and never label a fallback as full-resolution RAW. The next photo starts with the default policy. |

The JPEG is a display source only. Keep the RAW selected, preserve zoom focus and use the existing RAW sidecar and companion rules for ratings, labels, rename and Trash. Test missing, corrupt, low-resolution and differently oriented previews. Keep `--full-demosaic` as an explicit, noninteractive benchmark path with no silent downgrade.

### Phase 2 — Reduce everyday memory use and UI stalls

- [ ] **Map fonts read-only.** Start with PingFang, then measure SFNS separately. Handle mapping lifetime and unavailable fonts. Verify Chinese and English UI, mixed-language filenames and glyph alignment. A temporary Chinese UI prototype reduced default zoom peak RSS from 472.1 MB to 393.2–398.6 MB over three mapped runs on five synthetic 40.8 MP DNGs. Reproduce on a production build and real files before marking complete.
- [ ] **Move filesystem work off the UI thread.** Run scans, reloads, batch Trash, undo and editor discovery in the background. Bound indexing, volume probes, metadata reads and message queues. Coalesce watcher events and discard obsolete results. Test rapid folder switches, slow I/O, partial failures and companion undo.
- [ ] **Avoid repeated decoding.** Reuse suitable previews for thumbnails and suppress redundant RAW fallback work. Adapt prefetch and cache retention to image size and memory pressure. Release obsolete resources on folder changes and zoom exit. Measure idle recovery and scrolling before reducing the 16 MiB thumbnail or 256 MiB multi-photo texture budgets.

### Phase 3 — Verify copies and simplify failure handling

- [ ] **Offer optional copy verification.** Compute CRC32 on the source stream, then reread each staged destination before committing the bundle. Test cancellation and same-length corruption in either copy. Explain the extra reads and that verification checks agreement with the bytes read from the card.
- [ ] **Separate UI responsibilities.** Group browsing, decode and task state within `App`. Use typed errors for cancellation, unsupported operations and I/O failures.
- [ ] **Isolate domain rules.** Separate catalog, XMP and archive planning decisions from filesystem execution. Keep the four-crate dependency graph and test pure decisions without filesystem fixtures.

### Phase 4 — Lower the cost of high-resolution inspection

- [ ] **Measure each stage.** Record unpack, demosaic, output conversion and texture upload separately. Investigate shorter LibRaw buffer lifetimes through supported APIs and independently releasable upload tiles. Preserve Compare focus and avoid repeated eviction and decoding.
- [ ] **Prototype visible-region decoding.** Start with high-resolution JPEG, then evaluate RAW formats individually. Account for full sensor unpacking, demosaic borders and orientation. Compare detail, seams, pan latency and peak memory against full-frame output. Preserve the full-frame benchmark as a separate workload.
- [ ] **Measure memory recovery.** On macOS, evaluate pressure notifications and allocator pressure relief after large releases. Adopt only if current memory falls without regressions in subsequent zoom and scrolling.

### Phase 5 — Cross-platform runtime parity

- [ ] Verify Windows x64 and Linux on real hardware with `wgpu` and `glow`. Complete native folder selection, reversible Trash and editor discovery.
- [ ] Verify Intel Mac behavior on hardware and evaluate x64 or universal releases.

### Phase 6 — Native macOS media enhancements

- [ ] Add lightweight in-app video preview with AVFoundation for mixed photo/video cards.
- [ ] Verify Metal HDR / EDR display of gain-map photos on supported displays while preserving lossless metadata writes.

## Proposed performance and safety checks

Keep **400 MB** for ordinary zoom. Track explicitly confirmed full-sensor decoding separately because the [current whole-frame LibRaw buffers](M3.3-MEMORY.md) alone can reach 571.2 MB at 40.8 MP. The full-sensor figures below are proposed engineering targets pending validation. Keep reporting the existing 400 MB comparison in benchmark results.

| Workload | Peak process RSS, decimal MB | Status |
|---|---:|---|
| Empty window / ordinary browsing | ≤ 120 / ≤ 180 | Optimization targets |
| Real SD-card scrolling | ≤ 250 | Required, with ≤ 1% of frames over 33.3 ms and idle CPU ≤ 2% |
| Default zoom, including 40.8 MP half-size fallback | ≤ 400 | Required |
| Explicit 40.8 MP full-sensor decode | ≤ 900 initially, then ≤ 700 | Proposed targets |
| Explicit 61 MP / 100 MP full-sensor decode | ≤ 1,200 / ≤ 1,800 | Provisional until measured on real files |

- Repeat the [five-image synthetic DNG test](M3-ACCEPTANCE.md) and real RAW runs. Report embedded JPEG, companion JPEG, half-size fallback and full demosaic separately. Require all five decodes, zero errors and `full_peak == 1`. Record source dimensions and output dimensions.
- Record current RSS, peak RSS and macOS physical footprint separately. Compare memory before zoom, after returning to fit and after idle across repeated cycles. Check for sustained growth.
- Keep SD cards and external media read-only during testing. Use temporary copies for all mutation tests.

---

## Explicit Non-Goals

To preserve Loupers' lightweight utility identity, the following are **intentionally out of scope**:

- **No managed catalog / SQLite photo database** or mandatory import workflow.
- **No image editing, RAW developing, cropping, or Adobe Camera Raw pipeline replication** — hand off to Lightroom, Photoshop, Capture One, darktable, etc.
- **No heavy bundled runtimes** (FFmpeg, ONNX/ML runtimes, Electron/Chromium).
- **No game controller culling (`gilrs`)** — too niche for the core workflow.
- **No non-culling side workflows**: iOS PhotoKit/iCloud sync, offline PDF client proofing, Instagram frame TIFF export, perspective correction, or multi-photo sequence video export.
