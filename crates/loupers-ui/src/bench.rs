use super::*;
use loupers_platform::usage;
use serde_json::{json, Value};
use std::time::Duration;
pub fn percentile(mut v: Vec<f64>, p: f64) -> f64 {
    if v.is_empty() {
        return 0.;
    }
    v.sort_by(f64::total_cmp);
    v[(v.len() as f64 * p).ceil() as usize - 1]
}
enum Phase {
    First,
    Settle,
    Scroll,
    Quiet,
    Idle(Instant, f64),
    Switch,
    Done,
}
pub struct Bench {
    launch: f64,
    out: PathBuf,
    phase: Phase,
    pub offset: f32,
    frames: Vec<f64>,
    updates: Vec<f64>,
    render: Vec<f64>,
    sleep: f64,
    result: Value,
    idle_frames: u32,
    similarity: Option<Trials>,
}
impl Bench {
    pub fn new(launch: f64, entered: f64, out: PathBuf, similarity: Option<usize>) -> Self {
        Self {
            launch,
            out,
            phase: Phase::First,
            offset: 0.,
            frames: vec![],
            updates: vec![],
            render: vec![],
            sleep: 0.,
            result: json!({"to_main_ms":(entered-launch)*1000.,"to_app_ms":(epoch()-launch)*1000.}),
            idle_frames: 0,
            similarity: similarity.map(Trials::new),
        }
    }
    pub fn render_time(&mut self, previous: Option<f32>, paced: f64) {
        if matches!(self.phase, Phase::Scroll) {
            if let Some(t) = previous {
                self.render.push(((t as f64 - self.sleep) * 1000.).max(0.))
            }
        }
        self.sleep = paced
    }
    pub fn pace(&self, last: Instant) {
        // Occluded Metal windows can submit without blocking on presentation.
        // Pace sub-8ms callbacks to avoid jumping over rows. Count actual wall time.
        if matches!(self.phase, Phase::Scroll) && last.elapsed() < Duration::from_millis(8) {
            let remain = Duration::from_nanos(16_666_667).saturating_sub(last.elapsed());
            if !remain.is_zero() {
                std::thread::sleep(remain);
            }
        }
    }
    pub fn tick(&mut self, ctx: &Context, a: &mut App, now: Instant, dt: f64, end: bool) {
        let q = a.decode.pool.queue.counts();
        let settled = !a.browse.loader.busy() && a.decode.pending.is_empty() && q.active == 0;
        let scans_done = a.browse.lib.meta_busy.load(Ordering::Acquire) == 0
            && a.browse.lib.index_busy.load(Ordering::Acquire) == 0;
        let r = &mut self.result;
        if !settled && a.decode.pending.is_empty() {
            ctx.request_repaint_after(Duration::from_millis(30))
        }
        match self.phase {
            Phase::First => {
                r["first_update_ms"] = json!((epoch() - self.launch) * 1000.);
                self.phase = Phase::Settle;
                ready(ctx)
            }
            Phase::Settle => {
                if a.browse.loader.busy() {
                    return;
                }
                if r.get("first_frame_ms").is_none() {
                    r["first_frame_ms"] = json!((epoch() - self.launch) * 1000.);
                    r["paired"] = json!(a
                        .browse
                        .files
                        .iter()
                        .filter(|p| !p.companions.is_empty())
                        .count());
                    r["photos"] = json!(a.browse.files.len());
                    r["backend"] = json!(if cfg!(feature = "backend-wgpu") {
                        "wgpu"
                    } else {
                        "glow"
                    });
                }
                if settled {
                    if let Some(t) = &mut self.similarity {
                        t.start(a);
                    }
                    self.phase = Phase::Scroll;
                    self.offset = 48.;
                    ready(ctx)
                }
            }
            Phase::Scroll => {
                self.frames.push(dt);
                self.updates.push(now.elapsed().as_secs_f64() * 1000.);
                if let Some(t) = &mut self.similarity {
                    self.offset = if end { 0. } else { self.offset + 48. };
                    if t.tick(a, r, &mut self.frames) {
                        std::fs::write(&self.out, serde_json::to_vec(r).unwrap()).unwrap();
                        self.phase = Phase::Done;
                        ctx.send_viewport_cmd(ViewportCommand::Close);
                    }
                } else if end {
                    self.phase = Phase::Quiet
                } else {
                    self.offset += 48.
                }
                ready(ctx)
            }
            Phase::Quiet => {
                if settled && scans_done {
                    r["exif_count"] = json!(a
                        .browse
                        .files
                        .iter()
                        .filter(|p| !p.info.camera.trim().is_empty())
                        .count());
                    r["capture_count"] = json!(a
                        .browse
                        .files
                        .iter()
                        .filter(|p| !p.info.date.is_empty())
                        .count());
                    r["indexed"] = json!(a.browse.lib.index.len());
                    r["errors_a"] = json!(a.decode.failed.len());
                    r["scroll_peak_rss"] = json!(usage().1);
                    self.phase = Phase::Idle(now, usage().0);
                    let timer = ctx.clone();
                    std::thread::spawn(move || {
                        std::thread::sleep(Duration::from_secs(10));
                        ready(&timer)
                    });
                }
            }
            Phase::Idle(t, cpu) => {
                let elapsed = now - t;
                if elapsed < Duration::from_secs(10) {
                    self.idle_frames += 1;
                    if !ctx.input(|i| i.events.is_empty()) {
                        let count = r["input_updates"].as_u64().unwrap_or(0);
                        r["input_updates"] = json!(count + 1);
                        // Start a fresh idle window when the user moves the mouse.
                        self.phase = Phase::Idle(now, usage().0);
                        self.idle_frames = 0;
                    }
                    if let Phase::Idle(start, _) = self.phase {
                        ctx.request_repaint_after(
                            Duration::from_millis(10050).saturating_sub(now - start),
                        );
                    }
                    return;
                }
                let pct = (usage().0 - cpu) * 100. / elapsed.as_secs_f64();
                if r.get("idle_seconds").is_none() {
                    // Preserve the original post-scroll 10s gate. A second,
                    // independent window is diagnostic only.
                    r["idle_seconds"] = json!(elapsed.as_secs_f64());
                    r["idle_cpu_pct"] = json!(pct);
                    r["idle_updates"] = json!(self.idle_frames);
                    r["before"] = snapshot(a);
                    self.phase = Phase::Idle(now, usage().0);
                    self.idle_frames = 0;
                    ctx.request_repaint_after(Duration::from_millis(10050));
                    return;
                }
                r["steady_seconds"] = json!(elapsed.as_secs_f64());
                r["steady_cpu_pct"] = json!(pct);
                r["steady_updates"] = json!(self.idle_frames);
                // Simulate returning to the top and immediately changing folders mid-flight.
                a.decode.invalidate();
                for i in 0..a.browse.files.len().min(96) {
                    a.request(ctx, i, THUMB, Priority::Visible)
                }
                let begin = Instant::now();
                a.switch(1);
                r["switch_ms"] = json!(begin.elapsed().as_secs_f64() * 1000.);
                r["after"] = snapshot(a);
                self.offset = 0.;
                self.phase = Phase::Switch;
                ready(ctx)
            }
            Phase::Switch => {
                if settled && scans_done {
                    r["settled_b"] = snapshot(a);
                    r["errors_b"] = json!(a.decode.failed.len());
                    r["paired_b"] = json!(a
                        .browse
                        .files
                        .iter()
                        .filter(|p| !p.companions.is_empty())
                        .count());
                    r["photos_b"] = json!(a.browse.files.len());
                    r["peak_rss"] = json!(usage().1);
                    r["texture_peak"] = json!(a.decode.textures.peak);
                    r["texture_cap"] = json!(textures::CAP);
                    for (k, p) in [("p50", 0.50), ("p95", 0.95), ("p99", 0.99)] {
                        r[k] = json!(percentile(self.frames.clone(), p));
                        r[format!("cpu_render_{k}")] = json!(percentile(self.render.clone(), p));
                        r[format!("update_{k}")] = json!(percentile(self.updates.clone(), p));
                    }
                    r["dropped"] = json!(self.frames.iter().filter(|t| **t > 33.3).count());
                    r["cpu_render_ms"] = json!(self.render);
                    r["updates_ms"] = json!(self.updates);
                    r["frames_ms"] = json!(self.frames);
                    std::fs::write(&self.out, serde_json::to_vec_pretty(r).unwrap()).unwrap();
                    self.phase = Phase::Done;
                    ctx.send_viewport_cmd(ViewportCommand::Close)
                }
            }
            Phase::Done => (),
        }
    }
}
fn snapshot(a: &App) -> Value {
    let q = a.decode.pool.queue.counts();
    json!({
        "rss":Host.process_rss_bytes(),
        "ram":a.decode.ram.stats().bytes_used,
        "gpu":a.decode.textures.bytes,
        "submitted":q.submitted,
        "completed":q.completed,
        "cancelled_before_decode":q.cancelled_before_decode,
        "discarded_stale":q.discarded_stale,
        "active":q.active
    })
}

// Use the normal wgpu grid and scheduler while timing the same scan as Review.
struct Trials {
    workers: usize,
    phase: usize,
    since: Instant,
    cancel: Option<Instant>,
    done: Arc<AtomicU64>,
    stop: Arc<AtomicBool>,
    rx: Option<mpsc::Receiver<(Instant, Option<burst::Graph>, usize)>>,
}
impl Trials {
    fn new(workers: usize) -> Self {
        Self {
            workers: workers.clamp(2, 4),
            phase: 0,
            since: Instant::now(),
            cancel: None,
            done: Arc::default(),
            stop: Arc::default(),
            rx: None,
        }
    }
    fn start(&mut self, a: &App) {
        let (tx, rx) = mpsc::sync_channel(1);
        self.rx = Some(rx);
        self.cancel = None;
        self.done.store(0, Ordering::Relaxed);
        self.stop.store(false, Ordering::Relaxed);
        self.since = Instant::now();
        a.tasks.similarity.run(
            a,
            self.workers,
            self.stop.clone(),
            self.done.clone(),
            move |graph, n| {
                let _ = tx.send((Instant::now(), graph, n));
            },
        );
    }
    fn tick(&mut self, a: &mut App, r: &mut Value, frames: &mut Vec<f64>) -> bool {
        if matches!(self.phase, 0 | 4)
            && self.cancel.is_none()
            && self.done.load(Ordering::Relaxed) >= 32
        {
            self.cancel = Some(Instant::now());
            self.stop.store(true, Ordering::Relaxed);
        }
        let (end, graph, n) = match self.rx.as_ref().unwrap().try_recv() {
            Ok(r) => r,
            Err(mpsc::TryRecvError::Empty) => return false,
            Err(_) => panic!("scan aborted"),
        };
        if matches!(self.phase, 0 | 4) {
            r["workers"] = json!(self.workers);
            r[if self.phase == 0 {
                "cancel_ms"
            } else {
                "incremental_cancel_ms"
            }] = json!(self
                .cancel
                .filter(|_| graph.is_none())
                .map(|t| (end - t).as_secs_f64() * 1000.));
            if self.phase == 4 {
                return true;
            }
            a.tasks.similarity.clear();
            a.decode.ram.clear_all();
        } else {
            let graph = graph.unwrap();
            let key = match self.phase {
                1 => "full",
                2 => "incremental",
                _ => "changed",
            };
            let mut row = json!({"ms":(end-self.since).as_secs_f64()*1000.,"extractions":n,"errors":graph.errors,"frames":frames.len(),"slow":frames.iter().filter(|&&dt|dt>33.3).count(),"peak_rss":usage().1,"current_rss":Host.process_rss_bytes(),"physical_footprint":loupers_platform::physical_footprint()});
            for pct in [50, 65, 75, 90] {
                row[pct.to_string()] = json!(graph.groups(pct));
            }
            r[key] = row;

            if self.phase == 2 {
                // Simulate invalidations without touching the input directory.
                for id in a.browse.ids.iter_mut().step_by(100) {
                    *id |= 1 << 63;
                }
            }
        }
        frames.clear();
        self.phase += 1;
        self.start(a);
        false
    }
}
