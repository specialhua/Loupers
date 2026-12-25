# Loupers Roadmap

Loupers is a lightweight desktop utility for culling, rating and labeling photos directly on disks and SD cards. Preserve pixels, leave RAW files untouched and keep metadata compatible with Lightroom and Bridge. See [AGENTS.md](../AGENTS.md) for architecture, safety rules and non-goals.

**Next up is Phase 4.1.** Then complete Phase 5.0 and review the measurements before starting any Phase 5 optimizations.

## Completed work

| Version | Scope and verification records |
|---|---|
| v0.1.0 | Direct browsing, metadata, Compare, Review, backup and rename |
| [v0.2.0](releases/v0.2.0.md) | Grid quick look, background batch jobs, RAW guardrails and CI. [Historical memory results](M3.3-MEMORY.md) |
| [v0.3.0](releases/v0.3.0.md) | [1 · Safe writes and explicit RAW decoding](PHASE1.md), [2 · Large folders and similarity](PHASE2.md), [3 · Burst overview and culling](PHASE3.md) |
| Unreleased | [4 · Optional CRC32 copy verification, grouped UI state and testable domain rules](PHASE4.md) |

## Phase 4.1 — Choose the preview source for RAW + JPEG pairs

- [ ] Turn the source badge into a selector in Preview, Grid quick look, Compare and Review. Offer Auto (current default), Companion JPEG first for camera-rendered output, Embedded JPEG first and budgeted half-size RAW. Keep full-sensor decoding behind per-photo confirmation with `F`.
- [ ] Add a shortcut (proposed `J`) to toggle between the companion JPEG and the RAW-side preview. Show the actual source and decoded dimensions. If a source is missing, corrupt or over budget, keep a usable preview and explain the fallback.
- [ ] Keep the pair as one photo. Preserve zoom, focus point, selection and existing metadata, rename and Trash targets. Discard stale results and avoid retaining two full-resolution versions of the same photo.
- [ ] Test with visibly distinct JPEGs, different dimensions and orientations, unavailable sources and rapid switching while zoomed. Verify the displayed image matches the badge and culling still targets the original pair.

## Phase 5 — Lower the cost of high-resolution inspection

[Phase 2](PHASE2.md) measured 382.68 MB peak RSS for 40.8 MP half-size RAW and 840.09 MB for explicit full-sensor decoding. The latter still held 831.6 MB at 750 ms after returning to fit. Determine how much recovers over time. The [whole-frame LibRaw buffers](M3.3-MEMORY.md) alone can reach 571.2 MB at this size.

### 5.0 — Measure first

- [ ] Generate reproducible sets of five synthetic Bayer DNGs at 24, 40.8, 61 and 100 MP (6000 × 4000, 8000 × 5100, 10000 × 6100 and 10000 × 10000). Repeat the [historical 40.8 MP test](M3-ACCEPTANCE.md) with embedded JPEG, companion JPEG and no JPEG. Record budget rejections separately.
- [ ] Use available GR IV files for everyday browsing and permitted public high-resolution camera RAW samples for compression, compatibility and image detail. Document gaps when samples are unavailable. Synthetic runs establish allocation and scheduling behavior only.
- [ ] On a release build, measure time and memory for unpack, demosaic, output conversion and texture upload separately. Record build, hardware, renderer, decode path, source and output dimensions.
- [ ] Repeat five-photo sequences and zoom cycles. Record current RSS, peak RSS and macOS physical footprint before zoom, while enlarged, on return to fit and after 1, 5, 15 and 30 seconds idle. Check for sustained growth and time the next zoom.
- [ ] Publish the baseline, script results, dominant costs and a recommendation to proceed or stop. Keep the full-frame benchmark intact for later comparisons.

### 5.1–5.3 — Conditional on measurements

- [ ] **5.1 · Recovery.** If memory stays high, isolate LibRaw buffers, upload staging, GPU textures and allocator retention. Test supported lifetime changes and macOS pressure relief. Require lower retained memory without slower subsequent zoom or scrolling.
- [ ] **5.2 · Visible regions.** Prototype JPEG region decoding and independently releasable upload tiles first. Compare equal-detail output, seams, orientation, pan latency and peak memory. Evaluate RAW per format, accounting for full sensor unpack and demosaic borders. Preserve Compare focus and avoid repeated decoding.
- [ ] **5.3 · Decide.** Keep only measured wins. Stop if benefits are marginal or require fragile LibRaw internals, heavy dependencies, reduced detail or compatibility regressions.

## Proposed performance and safety checks

| Workload | Peak process RSS in decimal MB | Status |
|---|---:|---|
| Empty window / ordinary browsing | ≤ 120 / ≤ 180 | Optimization targets |
| Real SD-card scrolling | ≤ 250 | Required, ≤ 1% of frames over 33.3 ms and idle CPU ≤ 2% |
| Default zoom, including 40.8 MP half-size fallback | ≤ 400 | Required |
| Explicit 40.8 MP full-sensor decode | ≤ 900 initially, then ≤ 700 | Proposed |
| Explicit 61 MP full-sensor decode | ≤ 1,200 initially, then ≤ 1,000 | Proposed |
| Explicit 100 MP full-sensor decode | ≤ 1,800 initially, then ≤ 1,500 | Proposed |

Full-sensor targets await validation. [bench_zoom.sh](../scripts/bench_zoom.sh) still exits nonzero above 400 MB in either mode. Report the actual exit code alongside each mode's target. Require five completed images, zero errors, `full_peak == 1` and `preview_peak <= 2`. Require five full-sensor decodes for `--full-demosaic`. Keep external media read-only and use temporary copies for mutation tests.

## Later phases

- **6 · Cross-platform parity.** Test Windows x64 and Linux on hardware with wgpu and glow, including folder selection, reversible Trash and editor discovery. Verify Intel Mac behavior and assess universal builds.
- **7 · Native macOS media.** Add AVFoundation video previews for mixed cards and verify Metal HDR/EDR gain-map display with lossless metadata writes.
