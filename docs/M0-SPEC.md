# M0 Architecture Contract & Acceptance Spec — RSImagin-Raw

**Owner (PM & Independent Verifier)**: AGY
**Implementer**: Codex
**Target Repo**: `/Users/speciahua/Documents/projects/RSImagin-Raw`
**Platform Priority**: macOS (`arm64`) first-class parity with original `Imagin-Raw`, while keeping Windows/Linux cleanly compilable via `#[cfg]` abstraction boundaries.

---

## 1. Objective (Go / No-Go Spike)

Before writing full M1 product features, validate the two riskiest paths of the `Rust + egui` rewrite:
1. **Rendering & UI runtime (`eframe/egui`)**: `wgpu` vs `glow` Release A/B comparison on binary size, cold start, idle CPU, 1,300-photo virtual grid scrolling (P50/P95/P99 frame times), RSS + GPU texture budget, and folder-switch resource cleanup.
2. **Media decoding pipeline**: Pure-Rust bounded embedded-JPEG extraction + multi-worker LibRaw C API decoding throughput vs single-threaded serial decoding.

If **both** `wgpu` and `glow` fail the hard M0 gates, we trigger **No-Go** and analyze bottlenecks before committing to M1.

---

## 2. Cargo Workspace & Dependency Rules (Hard Constraints)

```text
RSImagin-Raw/
├── Cargo.toml                  # workspace + release profile (lto, strip, codegen-units=1)
├── docs/
│   ├── M0-SPEC.md              # this contract
│   └── M0-BENCHMARK.md         # Codex fills with measured A/B data
├── scripts/
│   └── bench_m0.sh             # reproducible M0 build + size + perf benchmark runner
└── crates/
    ├── imagin-core/            # pure domain types, traits, scheduler/cancellation logic
    ├── imagin-media/           # depends ONLY on imagin-core
    ├── imagin-platform/        # depends ONLY on imagin-core
    └── imagin-ui/              # binary `rsimagin-raw`; depends on core, media, platform
```

### Dependency Invariants (Verified in M0 Acceptance)
- `imagin-core` MUST have **zero** dependencies on `eframe`, `egui`, `wgpu`, `glow`, `libraw`, `objc*`, or Apple/Windows/Linux GUI frameworks.
- `imagin-media` and `imagin-platform` MUST **NOT** depend on each other. Any cross-capability (e.g., macOS ImageIO fallback in M1+) is defined as a trait in `imagin-core` and injected by `imagin-ui` at startup.
- `imagin-ui` owns the GPU texture LRU cache (`egui::TextureHandle`); `imagin-media` owns the decoded/encoded byte caches (RAM + disk). `imagin-core` holds no platform or GPU handles.

---

## 3. Core Trait & Domain Contracts (`imagin-core`)

Codex should implement at least these core abstractions (naming/ergonomics may be refined as long as invariants hold):

```rust
pub type PhotoId = u64; // stable hash or monotonic folder-scoped id

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum DecodeTier {
    Thumb256,
    Preview1024,
    PreviewScreen,
    FullRes,
}

#[derive(Debug, Clone)]
pub struct DecodedImage {
    pub width: u32,
    pub height: u32,
    pub rgba8: Vec<u8>, // length == width * height * 4
}

#[derive(Debug, Clone, Copy, Default)]
pub struct CacheStats {
    pub entries: usize,
    pub bytes_used: usize,
    pub budget_bytes: usize,
    pub hits: u64,
    pub misses: u64,
}

pub trait MediaDecoder: Send + Sync {
    /// Fast pure-Rust embedded JPEG extraction from RAW container (bounded reads only).
    fn extract_embedded_jpeg(&self, path: &Path) -> Result<Option<Vec<u8>>, MediaError>;
    /// Decode a thumbnail (EXIF orientation applied) bounded by max_dim.
    fn decode_thumbnail(&self, path: &Path, max_dim: u32) -> Result<DecodedImage, MediaError>;
    /// Decode full-resolution image (LibRaw worker pool for RAW; standard decoder otherwise).
    fn decode_full_res(&self, path: &Path) -> Result<DecodedImage, MediaError>;
}

pub trait ByteCache: Send + Sync {
    fn get(&self, key: &str) -> Option<Vec<u8>>;
    fn put(&self, key: String, data: Vec<u8>);
    fn clear_prefix(&self, prefix: &str);
    fn clear_all(&self);
    fn stats(&self) -> CacheStats;
}

pub trait PlatformServices: Send + Sync {
    fn process_rss_bytes(&self) -> Option<u64>;
    fn move_to_trash(&self, path: &Path) -> Result<(), PlatformError>;
    fn open_in_external_app(&self, path: &Path, app_id: Option<&str>) -> Result<(), PlatformError>;
}
```

### Cancellation & Priority Contract (`imagin-core`)
- Maintain a monotonic `generation: AtomicU64` bumped on folder switch (and viewport/scroll priority updates).
- Decode queue MUST support:
  1. Priority ordering (current preview > visible grid cells > prefetch neighbors).
  2. Immediate cancellation of queued tasks whose `generation` is stale before invoking `MediaDecoder`.
  3. Discarding completed results whose `generation` no longer matches before GPU upload.
  4. Measurable counters (`submitted`, `completed`, `cancelled_before_decode`, `discarded_stale`) exposed for tests & M0 diagnostics.

---

## 4. Technical Requirements per Crate (M0 Scope)

### 4.1 `imagin-media`
- **Pure-Rust embedded JPEG extractor**:
  - Parse TIFF/EXIF IFDs (CR2/NEF/ARW/ORF/RW2/DNG) and ISO-BMFF boxes (CR3) + RAF header with **strict file-size and offset bounds checking** — no unbounded whole-file scanning.
  - Apply EXIF orientation (`1..=8`) properly.
  - Fall back cleanly to LibRaw if embedded JPEG is missing or unreadable.
- **LibRaw Integration**:
  - Host machine note: macOS `arm64`, `/usr/bin/clang++` + `cargo` available; **no `cmake` or `pkg-config` preinstalled**. Use a self-contained `cc`-based C/C++ build (e.g., pinning LibRaw upstream source or thin C API wrapper built directly with `clang++`) so `cargo build --release` works cleanly without external build-tool fragility. Document the pinned LibRaw version.
  - Fixed worker pool (**default 2–4 workers**, configurable for benchmarking): each worker thread owns one dedicated `libraw_data_t*` instance, calls `libraw_recycle` after every job, using thread-safe LibRaw build flags (`-DLIBRAW_NOTHREADS` MUST NOT be set).
- **RAM + Disk Byte Cache**:
  - Byte-budgeted RAM LRU (e.g. default 64–96 MB for thumbnails) + optional disk thumbnail cache.
  - Immediate prefix/folder eviction API.

### 4.2 `imagin-ui` (`rsimagin-raw`)
- **Feature-gated single rendering backend**:
  - `default = ["backend-wgpu"]`
  - `backend-wgpu` and `backend-glow` MUST be mutually exclusive (`compile_error!` if both or neither enabled) so Release binaries only link one graphics backend.
- **M0 Functional Surface**:
  - Minimal photography-grade dark theme (clean layout, crisp typography, no default cluttered egui demo chrome).
  - Left folder switcher (at least 2 folders or CLI-supplied folder list so folder switching & resource cleanup can be tested live).
  - Virtualized thumbnail grid rendering **only visible rows** (+ small overscan), using `egui::Painter` for crisp aspect-fit cells + placeholder skeleton + optional compact diagnostic HUD (toggleable, showing FPS, P95 frame ms, RSS, GPU texture bytes, active/cancelled decode jobs).
  - Clicking a photo opens right-side preview with basic zoom/pan.
  - **Strict zero-idle-repaint**: when no user input occurs and no background decode completes, UI MUST NOT call `ctx.request_repaint()`.
  - Explicit **byte-budgeted GPU texture LRU** (e.g. default 64 MB for thumbnails + current preview); folder switch immediately drops old `TextureHandle` entries.
- **Automated Benchmark Mode (CLI flags)**:
  - Support deterministic, reproducible CLI runs (e.g., `--folder <dir> --folder-b <dir2> --bench-scroll --bench-out <json>` or headless/windowed scripted scroll + idle + folder-switch capture) so both Codex and AGY can measure the exact same workload on the same machine.

### 4.3 Regression Corpus & Fixture Generator
- Provide a deterministic fixture builder (unit/integration tests + CLI generator) that creates:
  1. Valid minimal DNG (uncompressed CFA RAW) to verify real LibRaw FFI end-to-end in `cargo test`.
  2. Multi-orientation JPEG/TIFF-with-embedded-JPEG fixtures (orientations 1–8).
  3. Adversarial fixtures: truncated file, corrupted header, out-of-bounds IFD offset, RAW without embedded JPEG.
  4. A 1,300-image mixed benchmark folder generator (for repeatable local perf testing without committing large binaries to git), while also supporting any real camera RAW directory via `--folder`.

---

## 5. M0 Go / No-Go Acceptance Gates

AGY will independently run builds, tests, and benchmarks against these criteria:

| Gate | Target / Pass Condition | Measurement Rule |
|---|---|---|
| **Workspace & DAG** | `cargo test --workspace` green; both `backend-wgpu` & `backend-glow` build cleanly; dependency invariants intact | `cargo tree` + `cargo test` |
| **Release Binary Size** | **≤ 15 MB** | Single-arch `arm64`, `--release`, `lto=true`, `strip=true`, `codegen-units=1`, binary + any non-system dylibs |
| **Cold Start** | **< 300 ms** | Launch to first rendered frame |
| **Idle CPU** | **< 0.5% (~0%)** | Window open, decoding settled, measured over 10s with no input |
| **Scroll Smoothness (1,300 photos)** | **P95 ≤ 16.6 ms** (60 fps); report P50 / P95 / P99 | Automated scroll sweep across 1,300 thumbnails |
| **Memory & GPU Budget (1,300 photos)** | **Peak RSS ≤ 220 MB**; GPU texture cache strictly within configured byte cap | Log both process RSS and GPU texture allocated bytes |
| **Folder Switch & Cancellation** | Immediate task cancellation + GPU/RAM reference release (allocator lazy OS return noted) | Verified by scheduler counters + before/after cache stats |
| **Multi-worker Decode Scaling** | 4-worker pool shows clear throughput gain over 1-worker on RAW/JPEG batch | Reproducible media micro-benchmark |

**Backend Decision Rule**: Default to **`wgpu`** if it passes all gates. Only switch to **`glow`** if `wgpu` fails size/startup/compatibility while `glow` passes. If both fail, declare **No-Go** and root-cause before M1.

---

## 6. Deliverables Expected from Codex for M0

1. Initialized Cargo workspace at `/Users/speciahua/Documents/projects/RSImagin-Raw` implementing the above crates and M0 prototype.
2. Unit + integration tests covering:
   - Core scheduler cancellation & priority ordering.
   - Pure-Rust embedded JPEG extraction (valid + corrupt/OOB + EXIF orientations).
   - Real LibRaw multi-worker concurrent decoding & `recycle` safety (on programmatic valid DNG).
   - Byte-budgeted LRU cache eviction & folder prefix clearing.
3. Reproducible benchmark script (`scripts/bench_m0.sh`) + `docs/M0-BENCHMARK.md` containing full `wgpu` vs `glow` A/B results and any bottlenecks discovered.
