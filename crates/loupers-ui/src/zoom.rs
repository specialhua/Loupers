use super::*;
use serde_json::json;
use std::time::Duration;
pub const RSS_GATE_BYTES: u64 = 400_000_000;
pub fn wants_detail(scale: f32) -> bool {
    scale == 0. || scale > 1.35
}
#[derive(Default)]
pub struct Debounce {
    last: HashMap<PhotoId, (f32, Instant)>,
}
impl Debounce {
    pub fn check(&mut self, ctx: &Context, id: PhotoId, z: f32, now: Instant) -> bool {
        if !wants_detail(z) {
            self.last.remove(&id);
            return false;
        }
        let entry = self.last.entry(id).or_insert((z, now));
        if z != entry.0 {
            *entry = (z, now)
        }
        let wait = Duration::from_millis(120).saturating_sub(now.duration_since(entry.1));
        if z == 0. || wait.is_zero() {
            true
        } else {
            ctx.request_repaint_after(wait);
            false
        }
    }
    pub fn retain(&mut self, ids: &[PhotoId]) {
        self.last.retain(|id, _| ids.contains(id))
    }
}
enum Step {
    Preview,
    Bump,
    Detail,
    Fit,
}
#[derive(Default, Clone, Copy)]
struct PathCounts {
    embedded: u64,
    companion: u64,
    half: u64,
    full_demosaic: u64,
    rendered: u64,
}
impl PathCounts {
    fn snapshot(pool: &Pool) -> Self {
        let s = &pool.detail_stats;
        Self {
            embedded: s.embedded_full.load(Ordering::Relaxed),
            companion: s.companion_full.load(Ordering::Relaxed),
            half: s.libraw_half_full.load(Ordering::Relaxed),
            full_demosaic: s.libraw_full_demosaic.load(Ordering::Relaxed),
            rendered: s.rendered_full.load(Ordering::Relaxed),
        }
    }
    fn delta_label(before: Self, after: Self) -> &'static str {
        if after.full_demosaic > before.full_demosaic {
            "libraw_full_demosaic"
        } else if after.embedded > before.embedded {
            "embedded_jpeg"
        } else if after.companion > before.companion {
            "companion_jpg"
        } else if after.half > before.half {
            "libraw_half"
        } else if after.rendered > before.rendered {
            "rendered"
        } else {
            "unknown"
        }
    }
}
fn memory() -> serde_json::Value {
    json!({"current_rss":Host.process_rss_bytes(),"peak_rss":loupers_platform::usage().1,"physical_footprint":loupers_platform::physical_footprint()})
}
pub struct ZoomRun {
    before: serde_json::Value,
    fit_since: Option<Instant>,
    out: PathBuf,
    rows: Vec<usize>,
    results: Vec<serde_json::Value>,
    step: Step,
    since: Instant,
    before_detail: PathCounts,
}
impl ZoomRun {
    pub fn fitting(&self) -> bool {
        matches!(self.step, Step::Fit)
    }
    pub fn new(app: &mut App, out: PathBuf) -> Self {
        let rows: Vec<_> = app
            .browse
            .files
            .iter()
            .enumerate()
            .filter(|(_, p)| p.raw)
            .take(5)
            .map(|(i, _)| i)
            .collect();
        assert_eq!(rows.len(), 5, "Need five RAW files");
        app.select(rows[0], Modifiers::NONE);
        Self {
            out,
            rows,
            results: vec![],
            before: serde_json::Value::Null,
            fit_since: None,
            step: Step::Preview,
            since: Instant::now(),
            before_detail: PathCounts::snapshot(&app.decode.pool),
        }
    }
    pub fn tick(&mut self, ctx: &Context, a: &mut App) {
        let n = self.results.len();
        if n >= 5 {
            ctx.send_viewport_cmd(ViewportCommand::Close);
            return;
        }
        let i = self.rows[n];
        let id = a.browse.ids[i];
        assert_eq!(a.browse.selection.focus, Some(i));
        let stats = a.decode.pool.queue.counts();
        assert!(
            self.since.elapsed() < Duration::from_secs(60),
            "zoom timeout"
        );
        assert!(a.decode.failed.is_empty(), "failed to decode");
        match self.step {
            Step::Preview if a.decode.textures.has((id, PREVIEW)) => {
                self.before = memory();
                a.zoom = 1.2;
                self.step = Step::Bump;
                self.since = Instant::now();
            }
            Step::Bump if self.since.elapsed() >= Duration::from_millis(160) => {
                assert_eq!(stats.full_started, n as u64);
                self.before_detail = PathCounts::snapshot(&a.decode.pool);
                if n % 2 == 0 {
                    a.zoom = 2.25
                } else {
                    a.zoom = 1.;
                    a.act(actions::Action::Zoom)
                }
                self.step = Step::Detail;
                self.since = Instant::now();
            }
            Step::Detail if a.decode.textures.has((id, FULL)) => {
                let sz = a.decode.textures.full(id).unwrap().0;
                assert!(sz.x.max(sz.y) >= 1920.);
                if n % 2 == 0 {
                    assert!(self.since.elapsed() >= Duration::from_millis(120))
                }
                let after = PathCounts::snapshot(&a.decode.pool);
                let decode_path = PathCounts::delta_label(self.before_detail, after);
                if a.demosaic {
                    assert_eq!(
                        decode_path, "libraw_full_demosaic",
                        "full-demosaic mode must not fall back to {decode_path}"
                    );
                }
                let mp = (sz.x as f64 * sz.y as f64) / 1_000_000.0;
                self.results.push(json!({
                    "file": a.browse.files[i].name(),
                    "before_zoom":self.before,
                    "detail":memory(),
                    "sensor_dimensions":loupers_media::full_estimate(&a.browse.files[i].path).ok().map(|e|[e.width,e.height]),
                    "path": a.browse.files[i].path.display().to_string(),
                    "decode_path": decode_path,
                    "width": sz.x as u32,
                    "height": sz.y as u32,
                    "megapixels": (mp * 100.0).round() / 100.0,
                    "mode": if n % 2 == 0 { "2.25x" } else { "1:1" },
                    "detail_ms": self.since.elapsed().as_millis(),
                    "peak_bytes": loupers_platform::usage().1,
                    "full_texture_bytes": a.decode.textures.full_bytes(),
                }));
                self.step = Step::Fit;
                self.since = Instant::now();
            }
            _ => {}
        }
        ctx.request_repaint_after(Duration::from_millis(32));
    }
    pub fn advance(&mut self, ctx: &Context, a: &mut App) {
        if !matches!(self.step, Step::Fit) {
            return;
        }
        // Allow the actual wgpu upload, presentation and GPU retirement to occur.
        let n = self.results.len();
        if self.since.elapsed() < Duration::from_millis(180) {
            ctx.request_repaint_after(Duration::from_millis(32));
            return;
        }
        if a.zoom != 1. {
            a.zoom = 1.;
            a.pan = Vec2::ZERO;
            ctx.request_repaint();
            return;
        }
        if a.decode
            .textures
            .has((a.browse.ids[self.rows[n - 1]], FULL))
        {
            ctx.request_repaint();
            return;
        }
        if self.fit_since.is_none() {
            self.results[n - 1]["fit"] = memory();
            self.fit_since = Some(Instant::now());
        }
        let wait = Duration::from_millis(750).saturating_sub(self.fit_since.unwrap().elapsed());
        if !wait.is_zero() {
            ctx.request_repaint_after(wait);
            return;
        }
        self.results[n - 1]["idle"] = memory();
        self.fit_since = None;
        if n < 5 {
            a.select(self.rows[n], Modifiers::NONE);
            a.browse.scroll_to = Some(ScrollTo::Center);
            self.step = Step::Preview;
            self.since = Instant::now();
            return;
        }
        let q = a.decode.pool.queue.counts();
        let p = PathCounts::snapshot(&a.decode.pool);
        let peak = loupers_platform::usage().1;
        let mut raw_extensions: Vec<String> = self
            .rows
            .iter()
            .map(|&i| ext(&a.browse.files[i].path))
            .collect();
        raw_extensions.sort();
        raw_extensions.dedup();
        let within_400mb = peak > 0 && peak <= RSS_GATE_BYTES;
        let path_ok = !a.demosaic || (p.full_demosaic == 5 && p.embedded == 0 && p.half == 0);
        let guardrails_passed = q.full_peak == 1
            && q.full_started == 5
            && q.preview_peak <= 2
            && a.decode.failed.is_empty()
            && path_ok;
        let report = json!({
            "photos": self.results,
            "decode_mode": if a.demosaic { "full_demosaic" } else { "default" },
            "full_demosaic": a.demosaic,
            "raw_extensions": raw_extensions,
            "embedded_full": p.embedded,
            "companion_full": p.companion,
            "libraw_half_full": p.half,
            "libraw_full_demosaic": p.full_demosaic,
            "rendered_full": p.rendered,
            "camera": a.browse.files[self.rows[0]].info.camera,
            "exif_resolution": a.browse.files[self.rows[0]].info.resolution,
            "peak_rss": peak,
            "rss_budget_bytes": RSS_GATE_BYTES,
            "within_400mb_gate": within_400mb,
            "full_peak": q.full_peak,
            "full_started": q.full_started,
            "preview_peak": q.preview_peak,
            "full_texture_peak_bytes": a.decode.textures.full_peak_bytes(),
            "errors": a.decode.failed.len(),
            "read_only": a.read_only,
            "guardrails_passed": guardrails_passed,
            "passed": within_400mb && guardrails_passed,
        });
        fs::write(&self.out, serde_json::to_vec_pretty(&report).unwrap()).unwrap();
        ctx.send_viewport_cmd(ViewportCommand::Close)
    }
}
#[test]
fn threshold_and_debounce() {
    let mut gate = Debounce::default();
    let ctx = Context::default();
    let t = Instant::now();
    for (z, ms, ok) in [
        (1.35, 0, false),
        (1.4, 10, false),
        (1.6, 100, false),
        (1.6, 219, false),
        (1.6, 220, true),
        (1., 230, false),
        (0., 240, true),
    ] {
        assert_eq!(gate.check(&ctx, 1, z, t + Duration::from_millis(ms)), ok)
    }
}

#[test]
fn zoom_run_accepts_non_raf_raws() {
    let dir = tempfile::tempdir().unwrap();
    let dng = loupers_media::fixtures::dng();
    for i in 0..5 {
        fs::write(dir.path().join(format!("shot{i}.DNG")), &dng).unwrap();
    }
    let ctx = Context::default();
    let mut app = App::create(
        ctx.clone(),
        Settings {
            last: dir.path().into(),
            ..Default::default()
        },
        Pool::new(1, || {}),
        Arc::default(),
        true,
        None,
        true,
        FontDefinitions::default(),
    );
    let run = ZoomRun::new(&mut app, dir.path().join("out.json"));
    assert_eq!(run.rows.len(), 5);
    assert_eq!(app.browse.selection.focus, Some(0));
}
