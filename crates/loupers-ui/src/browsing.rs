use super::*;
type Listing = (PathBuf, std::io::Result<Vec<Photo>>);
#[derive(Default)]
pub(super) struct Browsing {
    worker: library::Latest,
    root_worker: library::Latest,
    root: Option<mpsc::Receiver<Option<PathBuf>>>,
    generation: Arc<AtomicU64>,
    result: Option<mpsc::Receiver<Listing>>,
    changes: HashSet<PathBuf>,
    pub focus: Option<PathBuf>,
    pub initial: bool,
    pub zoom: Option<PathBuf>,
}
impl Browsing {
    pub fn busy(&self) -> bool {
        self.result.is_some()
    }
    pub fn cancel(&mut self) {
        self.generation.fetch_add(1, Ordering::Release);
        self.root = None;
        self.result = None;
        self.changes.clear();
        self.focus = None;
    }
}
impl Drop for Browsing {
    fn drop(&mut self) {
        self.cancel()
    }
}
impl App {
    pub(super) fn add_root(&mut self, ctx: &Context, path: PathBuf) {
        if self.sheet.has_job() {
            return;
        }
        let (tx, rx) = mpsc::sync_channel(1);
        self.browsing.root = Some(rx);
        let ctx = ctx.clone();
        self.browsing.root_worker.submit(move || {
            let _ = tx.send(path.canonicalize().ok().filter(|p| p.is_dir()));
            ready(&ctx)
        })
    }
    pub(super) fn poll_root(&mut self, ctx: &Context) {
        if self.sheet.has_job() {
            return;
        }
        let Some(rx) = &self.browsing.root else {
            return;
        };
        let path = match rx.try_recv() {
            Err(mpsc::TryRecvError::Empty) => return,
            r => r.ok().flatten(),
        };
        self.browsing.root = None;
        self.accept_root(ctx, path);
    }
    pub(super) fn reload(&mut self, changes: &[PathBuf]) {
        let root = self.settings.last.clone();
        let b = &mut self.browsing;
        b.changes.extend(changes.iter().cloned());
        let gen = b.generation.clone();
        let n = gen.fetch_add(1, Ordering::AcqRel) + 1;
        let ctx = self.ctx.clone();
        let (tx, rx) = mpsc::sync_channel(1);
        b.result = Some(rx);
        b.worker.submit(move || {
            let canonical = root.canonicalize().unwrap_or_else(|_| root.clone());
            let result = if root.as_os_str().is_empty() {
                Ok(vec![])
            } else {
                scan_until(&root, || gen.load(Ordering::Acquire) != n)
            };
            if tx.send((canonical, result)).is_ok() {
                ready(&ctx)
            }
        });
    }
    pub(super) fn poll_folder(&mut self) {
        if self.sheet.has_job() {
            return;
        }
        let Some(rx) = &self.browsing.result else {
            return;
        };
        let (canonical, result) = match rx.try_recv() {
            Ok(data) => data,
            Err(mpsc::TryRecvError::Empty) => return,
            Err(_) => {
                self.browsing.cancel();
                self.status = self.lang().failed().into();
                return;
            }
        };
        self.browsing.result = None;
        self.canonical_last = canonical;
        let changes: Vec<_> = self.browsing.changes.drain().collect();
        let initial = std::mem::take(&mut self.browsing.initial);
        let files = match result {
            Ok(files) => files,
            Err(e) => {
                if matches!(
                    e.kind(),
                    std::io::ErrorKind::NotFound | std::io::ErrorKind::NotADirectory
                ) {
                    let root = &self.settings.last;
                    if let Some(state) = self.lib.root_states.get_mut(root) {
                        state.online = Some(false);
                        if let Some(w) = &mut self.lib.watcher {
                            w.remove(root)
                        }
                    }
                    self.status = self.lang().offline_folder().into();
                } else {
                    self.status = e.to_string();
                }
                vec![]
            }
        };
        self.apply_scan(files, &changes);
        if let Some(p) = self.browsing.focus.take() {
            if let Some(i) = self
                .files
                .iter()
                .position(|f| f.path == p || f.companions.contains(&p))
            {
                self.select(i, Modifiers::NONE);
                self.scroll_to = Some(ScrollTo::Center);
            } else {
                self.status = self.lang().missing().into();
            }
        } else if initial && self.bench.is_none() {
            if let Some(&first) = self.order.first() {
                self.select(first, Modifiers::NONE);
                self.scroll_to = Some(ScrollTo::Center);
            }
        }
        if let Some(out) = self.browsing.zoom.take() {
            self.zoom_run = Some(zoom::ZoomRun::new(self, out))
        }
        self.ctx.request_repaint();
    }
    #[cfg(test)]
    pub(super) fn wait_folder(&mut self) {
        let deadline = Instant::now() + std::time::Duration::from_secs(5);
        while self.browsing.busy() {
            assert!(Instant::now() < deadline, "folder did not load");
            self.poll_folder();
            std::thread::sleep(std::time::Duration::from_millis(1));
        }
    }
}

#[test]
fn blocked_scan_keeps_only_the_latest_folder() {
    use std::time::Duration;
    let root = tempfile::tempdir().unwrap();
    let latest = root.path().join("last");
    fs::create_dir(&latest).unwrap();
    fs::write(latest.join("照片.JPG"), b"test").unwrap();
    let mut app = App::create(
        Context::default(),
        Settings::default(),
        Pool::new(1, || {}),
        Arc::default(),
        true,
        None,
        true,
        FontDefinitions::default(),
    );
    let (started, wait) = mpsc::sync_channel(1);
    let (release, blocked) = mpsc::sync_channel(1);
    app.browsing.worker.submit(move || {
        started.send(()).unwrap();
        blocked.recv_timeout(Duration::from_secs(5)).unwrap();
    });
    wait.recv_timeout(Duration::from_secs(2)).unwrap();
    let before = app.reload_count;
    for _ in 0..100 {
        app.folder(root.path().to_owned());
    }
    app.folder(latest.clone());
    assert!(app.files.is_empty() && app.order.is_empty());
    release.send(()).unwrap();
    app.wait_folder();
    assert_eq!(app.reload_count, before + 1);
    assert_eq!(app.files[0].path, latest.join("照片.JPG"));
    assert_eq!(app.selection.focus, Some(0));
    let old = app.ids[0];
    app.reload(&[latest.join("照片.JPG")]);
    app.wait_folder();
    assert_ne!(app.ids[0], old);
}
