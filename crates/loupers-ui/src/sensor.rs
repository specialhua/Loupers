use super::*;
use loupers_media::Estimate;
use std::sync::mpsc;

struct Prompt {
    id: PhotoId,
    rx: mpsc::Receiver<Result<Estimate, String>>,
    result: Option<Result<Estimate, String>>,
}
#[derive(Default)]
pub(super) struct Inspection {
    prompt: Option<Prompt>,
    focus: Option<usize>,
    pub confirmed: Option<(PhotoId, u64)>,
    pub error: Option<(PhotoId, String)>,
}
impl Inspection {
    pub fn pinned(&self, focus: Option<usize>) -> Option<PhotoId> {
        if focus != self.focus {
            return None;
        }
        self.prompt
            .as_ref()
            .map(|p| p.id)
            .or_else(|| self.confirmed.map(|c| c.0))
    }
    pub fn limit(&self, k: Key) -> Option<u64> {
        self.confirmed
            .filter(|&(id, _)| k == (id, FULL))
            .map(|(_, bytes)| bytes)
    }
}

impl App {
    pub(super) fn sensor_loaded(&self, id: PhotoId) -> bool {
        matches!(
            self.decode.textures.displayed(id),
            Some((Source::Sensor, _))
        )
    }
    pub(super) fn reconcile_sensor(&mut self, active: Option<PhotoId>) {
        if let Some((id, _)) = self.decode.sensor.confirmed {
            if Some(id) != active {
                self.decode.sensor.confirmed = None;
                self.decode.invalidate();
                self.decode.textures.discard_sensor(id);
            }
        }
    }
    fn confirm_sensor(&mut self, i: usize, estimate: Estimate) {
        let id = self.browse.ids[i];
        self.decode.invalidate();
        self.decode.failed.remove(&(id, FULL));
        self.decode.full_deferred.remove(&id);
        self.decode.sensor.error = None;
        self.decode.sensor.confirmed = Some((id, estimate.bytes));
        self.decode.sensor.focus = self.browse.selection.focus;
        self.decode.raw_cost_acknowledged = true;
        ready(&self.ctx);
    }
    fn choose_preview(&mut self, choice: RawPreview) {
        let current = self.settings.raw_preview;
        if current == choice
            && self.decode.sensor.confirmed.is_none()
            && self.decode.sensor.prompt.is_none()
        {
            return;
        }
        self.decode.sensor.prompt = None;
        self.settings.raw_preview = choice;
        self.decode.sensor.confirmed = None;
        self.decode.sensor.error = None;
        self.decode.invalidate();
        self.decode.textures.change_raw_source();
        self.decode.full_deferred.clear();
        self.decode
            .failed
            .retain(|&(_, tier)| !matches!(tier, PREVIEW | FULL));
        self.save();
        ready(&self.ctx);
    }
    // Both F and the per-photo menu probe the selected tile before confirmation.
    fn request_sensor(&mut self, i: usize) {
        self.reconcile_sensor(Some(self.browse.ids[i]));
        let path = self.browse.files[i].path.clone();
        let (tx, rx) = mpsc::channel();
        let wake = self.ctx.clone();
        std::thread::spawn(move || {
            let _ = tx.send(loupers_media::full_estimate(&path));
            wake.request_repaint();
        });
        self.decode.sensor.focus = self.browse.selection.focus;
        self.decode.sensor.prompt = Some(Prompt {
            id: self.browse.ids[i],
            rx,
            result: None,
        });
        ready(&self.ctx);
    }
    pub(super) fn sensor_input(&mut self, ctx: &Context) -> bool {
        let active = self.active_tile(&self.tiles()).filter(|&i| {
            (self.mode() != ViewMode::Grid || self.quick.is_open()) && self.browse.files[i].raw
        });
        let Some(i) = active else {
            self.decode.sensor.prompt = None;
            return false;
        };
        let id = self.browse.ids[i];
        let esc = ctx.input(|i| i.key_pressed(eframe::egui::Key::Escape));
        if self.decode.sensor.prompt.is_none() {
            if self.decode.sensor.confirmed.is_some() && !self.sensor_loaded(id) && esc {
                self.reconcile_sensor(None);
                return true;
            }
            if ctx.input_mut(|input| input.consume_key(Modifiers::NONE, eframe::egui::Key::J)) {
                // Auto may already be displaying the companion. Toggle to actual
                // half-size RAW in that case instead of requesting the same JPEG.
                let choice = if !self.sensor_loaded(id)
                    && (self.settings.raw_preview == RawPreview::Companion
                        || (self.settings.raw_preview == RawPreview::Auto
                            && matches!(
                                self.decode.textures.displayed(id),
                                Some((Source::Companion, _))
                            ))) {
                    RawPreview::Half
                } else {
                    RawPreview::Companion
                };
                self.choose_preview(choice);
                return true;
            }
            if !ctx.input_mut(|i| i.consume_key(Modifiers::NONE, eframe::egui::Key::F))
                || self.decode.sensor.confirmed.is_some()
            {
                return false;
            }
            self.request_sensor(i);
        }
        let l = self.lang();
        let prompt = self.decode.sensor.prompt.as_mut().unwrap();
        if prompt.id != id || esc {
            self.decode.sensor.prompt = None;
            return true;
        }
        if prompt.result.is_none() {
            prompt.result = match prompt.rx.try_recv() {
                Ok(r) => Some(r),
                Err(mpsc::TryRecvError::Empty) => None,
                Err(_) => Some(Err("RAW probe failed".into())),
            };
        }
        // Consent lasts for this app session, but each request must pass a fresh
        // budget check for this exact photo before dispatching the decode.
        if self.decode.raw_cost_acknowledged {
            let Some(result) = prompt.result.take() else {
                return false;
            };
            self.decode.sensor.prompt = None;
            match result {
                Ok(cost) => self.confirm_sensor(i, cost),
                Err(error) => {
                    self.status = error.clone();
                    self.decode.sensor.error = Some((id, error));
                }
            }
            return true;
        }
        let mut confirm = None;
        let mut cancel = false;
        Modal::new(Id::new("raw-confirm")).show(ctx, |ui| {
            ui.set_max_width(375.);
            ui.heading(l.raw_title());
            ui.label(self.browse.files[i].name());
            match &prompt.result {
                None => {
                    ui.spinner();
                }
                Some(Err(e)) => {
                    ui.label(e);
                }
                Some(Ok(cost)) => {
                    ui.strong(format!(
                        "{} × {}  ·  ≈ {:.1} MB",
                        cost.width,
                        cost.height,
                        cost.bytes as f64 / 1e6
                    ));
                    ui.label(l.raw_cost());
                }
            }
            ui.horizontal(|ui| {
                cancel = ui.button(l.cancel()).clicked();
                if let Some(Ok(cost)) = prompt.result {
                    if ui.button(l.raw_decode()).clicked() {
                        confirm = Some(cost)
                    }
                }
            });
        });
        if cancel || confirm.is_some() {
            self.decode.sensor.prompt = None;
        }
        if let Some(cost) = confirm {
            self.confirm_sensor(i, cost)
        }
        true
    }
    pub(super) fn source_badge(&mut self, ui: &mut Ui, r: Rect, i: usize) {
        if !self.browse.files[i].raw {
            return;
        }
        let id = self.browse.ids[i];
        let l = self.lang();
        let mut label = l.raw_choice().to_owned();
        if let Some((source, size)) = self.decode.textures.displayed(id) {
            let name = match source {
                Source::Rendered => l.raw_thumb(),
                Source::Embedded => l.raw_embedded(),
                Source::Companion => l.raw_pair(),
                Source::Half => l.raw_half(),
                Source::Sensor => l.raw_title(),
            };
            label = format!("{name}  {:.0} × {:.0}", size.x, size.y);
            let preferred = match self.settings.raw_preview {
                RawPreview::Auto => None,
                RawPreview::Companion => Some(Source::Companion),
                RawPreview::Embedded => Some(Source::Embedded),
                RawPreview::Half => Some(Source::Half),
            };
            if source != Source::Sensor
                && preferred.is_some_and(|wanted| wanted != source)
                && (self.decode.textures.has((id, PREVIEW)) || self.decode.textures.has((id, FULL)))
            {
                label.push_str(&format!("\n{}", l.raw_fallback()));
            }
        }
        let probing = self.decode.raw_cost_acknowledged
            && self
                .decode
                .sensor
                .prompt
                .as_ref()
                .is_some_and(|probe| probe.id == id);
        if probing || (self.decode.sensor.limit((id, FULL)).is_some() && !self.sensor_loaded(id)) {
            label.push_str(&format!("\n{}", l.raw_loading()));
        }
        if let Some((_, e)) = self
            .decode
            .sensor
            .error
            .as_ref()
            .filter(|(photo, _)| *photo == id)
        {
            label.push_str(&format!("\n{e}"));
        }
        let pal = Palette::get(ui.ctx());
        let painter = ui.painter_at(r);
        let text = painter.layout(
            label,
            FontId::proportional(12.),
            pal.text_primary,
            (r.width() - 48.).max(1.),
        );
        let bounds = Rect::from_min_size(
            r.right_top() + vec2(-text.size().x - 36., 8.),
            text.size() + vec2(28., 10.),
        );
        let button = ui.interact(
            bounds.intersect(r),
            ui.id().with(("raw-source", id)),
            Sense::click(),
        );
        let popup_id = button.id.with("menu");
        if button.clicked() {
            ui.memory_mut(|m| m.toggle_popup(popup_id));
        }
        let highlighted = button.hovered() || ui.memory(|m| m.is_popup_open(popup_id));
        painter.rect_filled(bounds, 5., pal.bar_bg);
        painter.galley(bounds.min + vec2(6., 5.), text, pal.text_primary);
        icons::paint(
            &painter,
            bounds.right_center() - vec2(12., 0.),
            Icon::Down,
            if highlighted {
                pal.accent
            } else {
                pal.text_primary
            },
        );
        popup::popup_above_or_below_widget(
            ui,
            popup_id,
            &button,
            AboveOrBelow::Below,
            popup::PopupCloseBehavior::CloseOnClickOutside,
            |ui| {
                ui.set_min_width(185.);
                ui.strong(l.raw_preference());
                for (choice, name) in [
                    (RawPreview::Auto, l.raw_auto()),
                    (RawPreview::Companion, l.raw_pair_first()),
                    (RawPreview::Embedded, l.raw_embedded_first()),
                    (RawPreview::Half, l.raw_half()),
                ] {
                    let mut row = ui.selectable_label(self.settings.raw_preview == choice, name);
                    if choice == RawPreview::Half {
                        row = row.on_hover_text(l.raw_half_hint());
                    }
                    if row.clicked() {
                        self.choose_preview(choice);
                        ui.memory_mut(|m| m.close_popup());
                    }
                }
                ui.weak(l.raw_toggle());
                ui.separator();
                let available = self.decode.sensor.limit((id, FULL)).is_none();
                if ui
                    .add_enabled(
                        available,
                        Button::new(l.raw_this_photo()).shortcut_text("F"),
                    )
                    .clicked()
                {
                    ui.memory_mut(|m| m.close_popup());
                    self.request_sensor(i);
                }
            },
        );
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use eframe::egui::Key as K;
    #[test]
    fn source_menu_switches_while_zoomed_and_rejects_stale_results() {
        use loupers_media::fixtures;
        let dir = tempfile::tempdir().unwrap();
        let raw = dir.path().join("A.dng");
        let jpg = dir.path().join("A.JPG");
        let data = fixtures::dng();
        fs::write(&raw, &data).unwrap();
        fs::write(&jpg, fixtures::jpeg(230, 6)).unwrap();
        let ctx = Context::default();
        let mut app = App::create(
            ctx.clone(),
            Settings {
                last: dir.path().into(),
                language: LangSetting::En,
                ..Default::default()
            },
            Pool::new(1, || {}),
            Arc::default(),
            true,
            None,
            true,
            FontDefinitions::default(),
        );
        app.select(0, Modifiers::NONE);
        let id = app.browse.ids[0];
        let bundle = app.browse.files[0].bundle();
        let pan = vec2(0.07, -0.06);
        app.zoom = 5.;
        app.pan = pan;
        let frame = |a: &mut App, events: Vec<Event>| {
            ctx.run(
                RawInput {
                    screen_rect: Some(Rect::from_min_size(Pos2::ZERO, vec2(900., 600.))),
                    events,
                    ..Default::default()
                },
                |ctx| {
                    if !ctx.memory(|m| m.any_popup_open()) {
                        a.sensor_input(ctx);
                    }
                    a.drain(ctx);
                    a.decode.textures.pump(ctx);
                    CentralPanel::default().show(ctx, |ui| a.single(ui, 0));
                    a.plan(ctx, vec![], vec![]);
                },
            )
        };
        let click = |a: &mut App, label: &str| {
            let output = frame(a, vec![]);
            let pos = output
                .shapes
                .iter()
                .find_map(|s| match &s.shape {
                    Shape::Text(t) if t.galley.text().starts_with(label) => {
                        Some(t.pos + vec2(5., 6.))
                    }
                    _ => None,
                })
                .unwrap_or_else(|| panic!("missing {label}"));
            frame(a, vec![Event::PointerMoved(pos)]);
            for pressed in [true, false] {
                frame(
                    a,
                    vec![Event::PointerButton {
                        pos,
                        button: PointerButton::Primary,
                        pressed,
                        modifiers: Modifiers::NONE,
                    }],
                );
            }
            frame(a, vec![]);
        };
        let wait = |a: &mut App, source: Source| {
            let until = Instant::now() + std::time::Duration::from_secs(5);
            while !a.decode.textures.has((id, FULL)) || !a.decode.textures.has((id, PREVIEW)) {
                assert!(Instant::now() < until, "{} {:?}", a.status, a.decode.failed);
                frame(a, vec![]);
                std::thread::sleep(std::time::Duration::from_millis(3));
            }
            let (actual, size) = a.decode.textures.displayed(id).unwrap();
            assert_eq!(actual, source);
            assert_eq!(
                a.decode.textures.full_bytes(),
                (size.x * size.y) as usize * 4
            );
            assert_eq!((a.zoom, a.pan), (5., pan));
            assert_eq!(a.browse.selection.focus, Some(0));
            assert_eq!(a.browse.files[0].bundle(), bundle);
        };
        wait(&mut app, Source::Half);
        let output = frame(&mut app, vec![]);
        assert!(!output.shapes.iter().any(|s| {
            matches!(&s.shape, Shape::Text(t) if t.galley.text().contains(app.lang().raw_title()))
        }));
        click(&mut app, "Half-size RAW");
        assert!(ctx.memory(|m| m.any_popup_open()));
        click(&mut app, "Companion JPEG first");
        assert_eq!(app.settings.raw_preview, RawPreview::Companion);
        assert!(!ctx.memory(|m| m.any_popup_open()));
        wait(&mut app, Source::Companion);
        assert_eq!(
            app.decode.textures.displayed(id).unwrap().1,
            vec2(256., 384.)
        );
        click(&mut app, "Companion JPEG");
        click(&mut app, Lang::En.raw_this_photo());
        assert_eq!(app.decode.sensor.prompt.as_ref().unwrap().id, id);
        assert!(app.decode.sensor.confirmed.is_none());
        frame(
            &mut app,
            vec![Event::Key {
                key: K::Escape,
                physical_key: None,
                pressed: true,
                repeat: false,
                modifiers: Modifiers::NONE,
            }],
        );
        assert!(app.decode.sensor.prompt.is_none());
        assert_eq!(app.settings.raw_preview, RawPreview::Companion);
        wait(&mut app, Source::Companion);
        assert!(!app.decode.raw_cost_acknowledged);
        let saved: Settings =
            serde_json::from_slice(&serde_json::to_vec(&app.settings).unwrap()).unwrap();
        assert_eq!(saved.raw_preview, RawPreview::Companion);
        let toggle = |a: &mut App| {
            for pressed in [true, false] {
                frame(
                    a,
                    vec![Event::Key {
                        key: K::J,
                        physical_key: None,
                        pressed,
                        repeat: false,
                        modifiers: Modifiers::NONE,
                    }],
                );
            }
        };
        toggle(&mut app);
        toggle(&mut app);
        toggle(&mut app);
        wait(&mut app, Source::Half);
        fs::write(&jpg, b"corrupt").unwrap();
        toggle(&mut app);
        wait(&mut app, Source::Half);
        let output = frame(&mut app, vec![]);
        assert!(output.shapes.iter().any(|s| {
            matches!(&s.shape, Shape::Text(t) if t.galley.text().contains(app.lang().raw_fallback()))
        }));
        assert_eq!(fs::read(raw).unwrap(), data);
        assert_eq!(
            app.decode
                .pool
                .detail_stats
                .libraw_full_demosaic
                .load(Ordering::Relaxed),
            0
        );

        // Cancel did not acknowledge the cost. Confirm once, then use the menu
        // a second time without a modal, even at fit.
        click(&mut app, "Half-size RAW");
        click(&mut app, Lang::En.raw_this_photo());
        let deadline = Instant::now() + std::time::Duration::from_secs(5);
        while app.decode.sensor.prompt.as_ref().unwrap().result.is_none() {
            assert!(Instant::now() < deadline);
            frame(&mut app, vec![]);
            std::thread::sleep(std::time::Duration::from_millis(2));
        }
        frame(&mut app, vec![]);
        click(&mut app, Lang::En.raw_decode());
        assert!(app.decode.raw_cost_acknowledged);
        let wait_sensor = |a: &mut App| {
            let deadline = Instant::now() + std::time::Duration::from_secs(5);
            while !a.sensor_loaded(id) {
                assert!(Instant::now() < deadline, "{}", a.status);
                let output = frame(a, vec![]);
                assert!(!output.shapes.iter().any(
                    |s| matches!(&s.shape,Shape::Text(t) if t.galley.text()==Lang::En.raw_cost())
                ));
                std::thread::sleep(std::time::Duration::from_millis(2));
            }
        };
        wait_sensor(&mut app);
        assert_eq!((app.zoom, app.pan), (5., pan));
        app.zoom = 1.;
        frame(&mut app, vec![]);
        assert!(app.sensor_loaded(id));
        app.choose_preview(RawPreview::Companion);
        frame(&mut app, vec![]);
        click(&mut app, "Half-size RAW");
        click(&mut app, Lang::En.raw_this_photo());
        wait_sensor(&mut app);
        assert_eq!(app.zoom, 1.);
        app.folder(dir.path().into());
        assert!(app.decode.raw_cost_acknowledged);
        assert!(app.decode.sensor.confirmed.is_none());
    }

    #[test]
    fn full_raw_survives_fit_and_releases_on_photo_change_in_each_view() {
        let dir = tempfile::tempdir().unwrap();
        for i in 0..2 {
            fs::write(
                dir.path().join(format!("{i}.dng")),
                loupers_media::fixtures::dng(),
            )
            .unwrap();
            fs::write(
                dir.path().join(format!("{i}.jpg")),
                loupers_media::fixtures::jpeg(1, 1),
            )
            .unwrap();
        }
        let ctx = Context::default();
        let mut app = App::create(
            ctx.clone(),
            Settings {
                last: dir.path().into(),
                compact: true,
                ..Default::default()
            },
            Pool::new(1, || {}),
            Arc::default(),
            true,
            None,
            true,
            FontDefinitions::default(),
        );
        let press = |a: &mut App, key| {
            let input = RawInput {
                events: vec![Event::Key {
                    key,
                    physical_key: None,
                    pressed: true,
                    repeat: false,
                    modifiers: Modifiers::NONE,
                }],
                ..Default::default()
            };
            let _ = ctx.run(input, |ctx| {
                a.sensor_input(ctx);
            });
        };
        let path = app.browse.files[0].path.clone();
        let bundle = app.browse.files[0].bundle();
        let cost = loupers_media::full_estimate(&path).unwrap();
        for mode in [
            ViewMode::Preview,
            ViewMode::Grid,
            ViewMode::PreviewCompare,
            ViewMode::Review,
        ] {
            app.select(0, Modifiers::NONE);
            app.settings.compact = mode != ViewMode::Grid;
            if mode == ViewMode::Grid {
                app.open_quick_look();
            }
            if matches!(mode, ViewMode::PreviewCompare | ViewMode::Review) {
                app.browse.selection.ids.insert(1);
            }
            if mode == ViewMode::Review {
                app.toggle_review();
            }
            assert_eq!(app.mode(), mode);
            let focus = app.browse.selection.focus;
            let id = app.browse.ids[0];
            press(&mut app, K::J);
            assert_eq!(app.settings.raw_preview, RawPreview::Companion);
            press(&mut app, K::J);
            assert_eq!(app.settings.raw_preview, RawPreview::Half);
            app.choose_preview(RawPreview::Auto);
            let before = app
                .decode
                .pool
                .detail_stats
                .libraw_full_demosaic
                .load(Ordering::Relaxed);
            press(&mut app, K::F);
            assert!(app.decode.sensor.prompt.is_some());
            press(&mut app, K::Escape);
            assert!(app.decode.sensor.prompt.is_none());
            assert!(app.decode.sensor.confirmed.is_none());
            assert_eq!(
                app.decode
                    .pool
                    .detail_stats
                    .libraw_full_demosaic
                    .load(Ordering::Relaxed),
                before
            );
            if !app.tiles().is_empty() {
                app.review.hover = Some(1);
                press(&mut app, K::F);
                app.review.hover = None;
                assert_eq!(app.active_tile(&app.tiles()), Some(1));
                press(&mut app, K::Escape);
            }
            app.confirm_sensor(0, cost);
            app.plan(&ctx, vec![], vec![]);
            let generation = app.decode.pool.queue.generation();
            press(&mut app, K::Escape);
            assert!(app.decode.pool.queue.generation() > generation);
            assert!(app.decode.sensor.confirmed.is_none());
            assert!(!app.sensor_loaded(id));
            assert_eq!(app.zoom, 1.);
            assert!(app.decode.raw_cost_acknowledged);
            press(&mut app, K::F);
            let deadline = Instant::now() + std::time::Duration::from_secs(5);
            while !app.sensor_loaded(id) {
                assert!(Instant::now() < deadline, "{}", app.status);
                let _ = ctx.run(RawInput::default(), |ctx| {
                    app.sensor_input(ctx);
                });
                app.drain(&ctx);
                app.decode.textures.pump(&ctx);
                app.plan(&ctx, vec![], vec![]);
                std::thread::sleep(std::time::Duration::from_millis(2));
            }
            assert_eq!(app.zoom, 1.);
            assert_eq!(app.quick.zoom, 1.);
            assert_eq!(app.review.scale(0), 1.);
            for scale in [3., 1.2, 1.] {
                if app.quick.is_open() {
                    app.quick.zoom = scale;
                } else if app.tiles().is_empty() {
                    app.zoom = scale;
                } else if scale != 1.2 {
                    app.review.zoom(0);
                }
                app.drain(&ctx);
                app.plan(&ctx, vec![], vec![]);
                assert!(app.sensor_loaded(id));
                assert!(!app.decode.pending.contains(&(id, FULL)));
            }
            assert_eq!(app.browse.selection.focus, focus);
            assert_eq!(app.browse.files[0].path, path);
            assert_eq!(app.browse.files[0].bundle(), bundle);
            assert!(
                app.decode
                    .pool
                    .detail_stats
                    .libraw_full_demosaic
                    .load(Ordering::Relaxed)
                    > before
            );
            if app.quick.is_open() {
                app.step_quick_look(1)
            } else {
                app.browse.selection.focus = Some(1)
            }
            app.drain(&ctx);
            assert!(app.decode.sensor.confirmed.is_none());
            assert!(!app.sensor_loaded(id));
            app.close_quick_look();
        }
    }
}
