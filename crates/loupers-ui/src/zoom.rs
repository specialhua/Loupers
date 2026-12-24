use super::*;
use serde_json::json;
use std::time::Duration;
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
pub struct ZoomRun {
    out: PathBuf,
    rows: Vec<usize>,
    results: Vec<serde_json::Value>,
    step: Step,
    since: Instant,
}
impl ZoomRun {
    pub fn fitting(&self) -> bool {
        matches!(self.step, Step::Fit)
    }
    pub fn new(app: &mut App, out: PathBuf) -> Self {
        let rows: Vec<_> = app
            .files
            .iter()
            .enumerate()
            .filter(|(_, p)| ext(&p.path) == "raf")
            .take(5)
            .map(|(i, _)| i)
            .collect();
        assert_eq!(rows.len(), 5, "Need five RAF files");
        app.select(rows[0], Modifiers::NONE);
        Self {
            out,
            rows,
            results: vec![],
            step: Step::Preview,
            since: Instant::now(),
        }
    }
    pub fn tick(&mut self, ctx: &Context, a: &mut App) {
        let n = self.results.len();
        if n >= 5 {
            ctx.send_viewport_cmd(ViewportCommand::Close);
            return;
        }
        let i = self.rows[n];
        let id = a.ids[i];
        assert_eq!(a.selection.focus, Some(i));
        let stats = a.pool.queue.counts();
        assert!(
            self.since.elapsed() < Duration::from_secs(45),
            "zoom timeout"
        );
        assert!(a.failed.is_empty(), "failed to decode");
        match self.step {
            Step::Preview if a.textures.has((id, PREVIEW)) => {
                a.zoom = 1.2;
                self.step = Step::Bump;
                self.since = Instant::now();
            }
            Step::Bump if self.since.elapsed() >= Duration::from_millis(160) => {
                assert_eq!(stats.full_started, n as u64);
                if n % 2 == 0 {
                    a.zoom = 2.25
                } else {
                    a.zoom = 1.;
                    a.act(actions::Action::Zoom)
                }
                self.step = Step::Detail;
                self.since = Instant::now();
            }
            Step::Detail if a.textures.has((id, FULL)) => {
                let sz = a.textures.full(id).unwrap().0;
                assert!(sz.x.max(sz.y) >= 1920.);
                if n % 2 == 0 {
                    assert!(self.since.elapsed() >= Duration::from_millis(120))
                }
                self.results.push(json!({"file":a.files[i].name(),"width":sz.x,"height":sz.y,"mode":if n%2==0{"2.25x"}else{"1:1"},"detail_ms":self.since.elapsed().as_millis(),"peak_bytes":loupers_platform::usage().1}));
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
        if a.textures.has((a.ids[self.rows[n - 1]], FULL)) {
            ctx.request_repaint();
            return;
        }
        if n < 5 {
            a.select(self.rows[n], Modifiers::NONE);
            a.scroll_to = Some(ScrollTo::Center);
            self.step = Step::Preview;
            self.since = Instant::now();
            return;
        }
        let q = a.pool.queue.counts();
        let peak = loupers_platform::usage().1;
        let report = json!({"photos":self.results,"embedded_full":a.pool.embedded_full.load(Ordering::Relaxed),"camera":a.files[self.rows[0]].info.camera,"exif_resolution":a.files[self.rows[0]].info.resolution,"peak_rss":peak,"full_peak":q.full_peak,"full_started":q.full_started,"errors":a.failed.len(),"read_only":a.read_only,"passed":peak>0&&peak<=400_000_000&&q.full_peak==1&&q.full_started==5&&a.failed.is_empty()});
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
