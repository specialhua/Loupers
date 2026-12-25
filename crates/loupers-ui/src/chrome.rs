use super::*;
use actions::Action;
pub const BAR_HEIGHT: f32 = 40.;
pub fn bar_frame(pal: Palette) -> Frame {
    Frame::new()
        .fill(pal.bar_bg)
        .inner_margin(Margin::symmetric(10, 6))
}

impl App {
    fn filter_menu(&mut self, ui: &mut Ui, l: Lang) {
        let mut dirty = false;
        dirty |= ui
            .add(
                TextEdit::singleline(&mut self.browse.filter.text)
                    .desired_width(118.)
                    .hint_text(l.filename()),
            )
            .changed();

        for n in 0..5 {
            dirty |= ui
                .checkbox(
                    &mut self.browse.filter.ratings[n],
                    format!("{} {}", n + 1, l.star()),
                )
                .changed()
        }
        ui.separator();
        for (n, label) in l.colors().iter().enumerate() {
            dirty |= ui
                .checkbox(&mut self.browse.filter.labels[n], *label)
                .changed()
        }
        dirty |= ui
            .checkbox(&mut self.browse.filter.rejected, l.rejected())
            .changed();
        if ui.button(l.clear()).clicked() {
            self.browse.filter.text.clear();
            self.browse.filter.ratings = [false; 5];
            self.browse.filter.labels = [false; 5];
            self.browse.filter.rejected = false;
            dirty = true
        }

        if dirty {
            self.reorder();
            self.browse.scroll_to = Some(ScrollTo::Center);
        }
    }
    fn sort_menu(&mut self, ui: &mut Ui, l: Lang) {
        let mut dirty = false;
        for mode in [
            Sort::Name,
            Sort::Capture,
            Sort::Modified,
            Sort::Rating,
            Sort::Size,
        ] {
            dirty |= ui
                .radio_value(&mut self.browse.filter.sort, mode, l.sort(mode))
                .changed()
        }
        dirty |= ui
            .checkbox(&mut self.browse.filter.reverse, l.reverse())
            .changed();

        if dirty {
            self.reorder();
            self.browse.scroll_to = Some(ScrollTo::Center);
        }
    }
    fn preferences(&mut self, ui: &mut Ui, l: Lang) {
        let mut changed = false;
        ui.strong(l.appearance());
        for (key, name) in [
            (ThemeSetting::Auto, l.auto()),
            (ThemeSetting::Dark, l.dark()),
            (ThemeSetting::Light, l.light()),
        ] {
            if ui
                .radio_value(&mut self.settings.theme, key, name)
                .changed()
            {
                changed = true;
            }
        }
        ui.separator();
        for (key, label) in [
            (LangSetting::Auto, "Auto"),
            (LangSetting::En, "English"),
            (LangSetting::ZhHans, "简体中文"),
        ] {
            changed |= ui
                .radio_value(&mut self.settings.language, key, label)
                .changed();
        }
        ui.separator();
        for (set, name) in [
            (LabelSet::Lightroom, "Lightroom"),
            (LabelSet::Bridge, "Bridge"),
        ] {
            changed |= ui
                .radio_value(&mut self.settings.label_set, set, name)
                .changed();
        }
        changed |= ui
            .checkbox(&mut self.settings.persist_reject, l.persist())
            .changed();
        if changed {
            self.ensure_fonts();
            self.save();
            self.ctx.request_repaint()
        }
    }
    fn editor(&mut self, ui: &mut Ui, l: Lang) {
        let mut changed = ui
            .radio_value(&mut self.settings.editor, None, l.system())
            .changed();
        for e in &self.browse.lib.editors {
            let name = Path::new(e).file_stem().unwrap().to_string_lossy();
            changed |= ui
                .radio_value(&mut self.settings.editor, Some(e.clone()), name)
                .changed()
        }
        if changed {
            self.save()
        }
        if ui.button(l.open()).clicked() {
            ui.memory_mut(|m| m.close_popup());
            self.act(Action::Open)
        }
    }
    fn show_stats(&self, ui: &mut Ui, l: Lang) {
        let q = self.decode.pool.queue.counts();
        let p = |v| bench::percentile(self.times.iter().copied().collect(), v);
        let fps = 1000. / p(0.5).max(0.1);
        let rss = Host.process_rss_bytes().unwrap_or(0) as f64 / 1e6;
        let grid = self.decode.textures.bytes as f64 / 1e6;
        let stats=format!("{fps:.0} fps    p95 {:.2} ms    RSS {rss:.1} MB    {} {grid:.1} MB    {} {}    {} {}    {} {}",p(0.95),l.grid(),l.active(),q.active,l.cancelled(),q.cancelled_before_decode,l.errors(),self.decode.failed.len());
        ui.monospace(format!("{stats}    FullRes {}/1", q.full_active));
    }
    pub fn header(&mut self, ctx: &Context) {
        let l = self.lang();
        let pal = Palette::get(ctx);
        let frame = bar_frame(pal);

        TopBottomPanel::top("header")
            .exact_height(BAR_HEIGHT)
            .frame(frame)
            .show(ctx, |ui| {
                if self.auto || self.tasks.sheet.active() {
                    ui.disable();
                }
                ui.horizontal(|ui| {
                    if icon(
                        ui,
                        Icon::Sidebar,
                        self.sidebar,
                        &format!("{}  C", l.folders()),
                    )
                    .clicked()
                    {
                        self.act(Action::Sidebar)
                    }
                    ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                        menu(ui, Icon::Settings, l.settings(), false, false, |ui| {
                            self.preferences(ui, l)
                        });
                        menu(ui, Icon::Editor, l.editor(), false, false, |ui| {
                            self.editor(ui, l)
                        });
                        self.archive_buttons(ui, false);
                        ui.separator();
                        self.breadcrumb(ui);
                    });
                });
            });
        if self.hud || !self.status.is_empty() {
            TopBottomPanel::top("feedback")
                .frame(frame)
                .show(ctx, |ui| {
                    if self.hud {
                        self.show_stats(ui, l)
                    }
                    if !self.status.is_empty() {
                        ui.horizontal(|ui| {
                            if icon(ui, Icon::Close, false, l.dismiss()).clicked() {
                                self.status.clear();
                            }
                            ui.add(
                                Label::new(RichText::new(&self.status).color(pal.status_warn))
                                    .truncate(),
                            )
                            .on_hover_text(&self.status);
                        });
                    }
                });
        }
    }

    pub fn footer(&mut self, ctx: &Context) {
        let l = self.lang();
        let frame = bar_frame(Palette::get(ctx));
        TopBottomPanel::bottom("browse")
            .exact_height(BAR_HEIGHT)
            .frame(frame)
            .show(ctx, |ui| {
                if self.auto || self.tasks.sheet.active() {
                    ui.disable();
                }
                ui.spacing_mut().item_spacing.x = 4.;
                ui.horizontal(|ui| {
                    self.browse(ui, l);
                    ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                        self.diagnostics(ui, l);
                        ui.separator();
                        if self.scanning() {
                            self.scan_status(ui);
                        } else {
                            self.readout(ui, l);
                        }
                    });
                });
            });
    }
    fn breadcrumb(&self, ui: &mut Ui) {
        let path = self
            .browse
            .selection
            .focus
            .map_or(self.settings.last.as_path(), |i| {
                self.browse.files[i].path.as_path()
            });
        let crumbs = path
            .components()
            .filter_map(|c| match c {
                std::path::Component::Normal(p) => Some(p.to_string_lossy()),
                _ => None,
            })
            .collect::<Vec<_>>();
        let w = ui.available_width();
        let mut label = crumbs.join("  ›  ");
        for j in 1..crumbs.len() {
            if ui
                .painter()
                .layout_no_wrap(
                    label.clone(),
                    FontId::proportional(13.),
                    ui.visuals().text_color(),
                )
                .size()
                .x
                <= w
            {
                break;
            }
            label = format!("…  ›  {}", crumbs[j..].join("  ›  "));
        }
        ui.add_sized(
            [w, 24.],
            Label::new(RichText::new(label).size(13.))
                .truncate()
                .halign(Align::Min),
        )
        .on_hover_text(path.display().to_string());
    }
    pub fn set_columns(&mut self, n: usize) {
        self.settings.columns = n;
        self.browse.scroll_to = Some(ScrollTo::Center);
        self.save();
    }
    fn browse(&mut self, ui: &mut Ui, l: Lang) {
        let grid = self.mode() == ViewMode::Grid;
        if icon(
            ui,
            Icon::Grid,
            grid,
            &format!(
                "{}  G{}",
                if grid { l.preview() } else { l.large() },
                if grid {
                    format!("  ·  {}", l.quick_look())
                } else {
                    String::new()
                }
            ),
        )
        .clicked()
        {
            self.close_quick_look();
            self.act(Action::Grid)
        }
        let grid = self.mode() == ViewMode::Grid;
        ui.scope(|ui| {
            ui.spacing_mut().item_spacing.x = 1.;
            for n in 1..=3 {
                let enabled = !grid && (n < 3 || ui.ctx().screen_rect().width() >= 950.);
                if ui
                    .add_enabled(
                        enabled,
                        Button::new(n.to_string())
                            .min_size(vec2(24., 24.))
                            .selected(!grid && n == self.strip_columns(ui.ctx())),
                    )
                    .clicked()
                {
                    self.set_columns(n);
                }
            }
        });
        ui.separator();
        let sort = format!("{} · {}", l.sort_by(), l.sort(self.browse.filter.sort));
        menu(
            ui,
            Icon::Sort,
            &sort,
            self.browse.filter.reverse || self.browse.filter.sort != Sort::Name,
            true,
            |ui| self.sort_menu(ui, l),
        );
        let filtered = self.browse.filter.rejected
            || self.browse.filter.ratings.contains(&true)
            || self.browse.filter.labels.contains(&true)
            || !self.browse.filter.text.is_empty();
        let r = menu(ui, Icon::Filter, l.filter(), filtered, true, |ui| {
            self.filter_menu(ui, l)
        });
        if filtered {
            ui.painter().circle_filled(
                r.rect.right_top() + vec2(-4., 4.),
                2.5,
                Palette::get(ui.ctx()).accent,
            );
        }
        menu(
            ui,
            Icon::Compare,
            &format!("{} / {}", l.find(), l.review()),
            self.scanning(),
            true,
            |ui| self.burst_tools(ui),
        );
    }
    fn diagnostics(&mut self, ui: &mut Ui, l: Lang) {
        if icon(ui, Icon::Stats, self.hud, l.stats()).clicked() {
            self.hud ^= true;
        }
        let quick = self.quick.is_open();
        let single =
            quick || (self.mode() == ViewMode::Preview && self.browse.selection.focus.is_some());
        let compare = !quick && self.mode() == ViewMode::PreviewCompare;
        ui.add_enabled_ui(single, |ui| {
            if icon(ui, Icon::Info, single && self.inspect, l.info()).clicked() {
                self.inspect ^= true;
            }
        });
        ui.add_enabled_ui(single || compare, |ui| {
            let zoom = if quick {
                self.quick.zoom
            } else if compare {
                self.review
                    .scale(self.browse.selection.focus.unwrap_or_default())
            } else if single {
                self.zoom
            } else {
                1.
            };
            let text = if zoom == 0. {
                "1:1".to_owned()
            } else if zoom == 1. {
                l.fit_view().to_owned()
            } else {
                format!("{zoom:.2}×")
            };
            let (r, res) = ui.allocate_exact_size(vec2(80., 28.), Sense::click());
            let style = ui.style().interact(&res);
            if res.hovered() {
                ui.painter().rect_filled(r, 5., style.weak_bg_fill);
            }
            icons::paint(
                ui.painter(),
                r.left_center() + vec2(13., 0.),
                Icon::Zoom,
                style.fg_stroke.color,
            );
            ui.painter().text(
                r.right_center() - vec2(4., 0.),
                Align2::RIGHT_CENTER,
                text,
                FontId::proportional(12.),
                style.fg_stroke.color,
            );
            if res.on_hover_text(format!("{}  Z", l.zoom())).clicked() {
                self.act(Action::Zoom)
            }
        });
        let (r, _) = ui.allocate_exact_size(vec2(16., 16.), Sense::hover());
        if (single || compare)
            && (self.decode.textures.uploading() || self.decode.pending.iter().any(|k| k.1 == FULL))
        {
            Spinner::new().paint_at(ui, r);
        }
    }
    fn readout(&self, ui: &mut Ui, l: Lang) {
        let total = self.browse.files.len();
        let count = self.browse.order.len();
        let selected = self.browse.selection.ids.len();
        let mut text = if count != total || selected > 1 {
            format!(
                "{count}/{total} {}  ·  {selected} {}",
                l.photos(),
                l.selected()
            )
        } else {
            let gb = self
                .browse
                .files
                .iter()
                .map(|p| p.size + p.companion_size)
                .sum::<u64>() as f64
                / 1e9;
            format!("{total} {}  ·  {gb:.2} GB", l.photos())
        };
        if self.mode() == ViewMode::Preview && selected == 1 {
            if let Some(i) = self.browse.selection.focus {
                let p = &self.browse.files[i];
                text += &format!("     {:.1} MB", p.size as f64 / 1e6);
                for part in [&p.info.resolution, &p.info.date] {
                    if !part.trim().is_empty() {
                        text.push_str("  |  ");
                        text.push_str(part);
                    }
                }
            }
        }
        ui.add_sized(
            [ui.available_width(), 24.],
            Label::new(
                RichText::new(&text)
                    .size(12.)
                    .color(Palette::get(ui.ctx()).text_secondary),
            )
            .truncate()
            .halign(Align::Center),
        )
        .on_hover_text(text);
    }
}
pub fn menu(
    ui: &mut Ui,
    glyph: Icon,
    title: &str,
    active: bool,
    above: bool,
    contents: impl FnOnce(&mut Ui),
) -> Response {
    let id = ui.next_auto_id().with("chrome-popup");
    let r = icon(
        ui,
        glyph,
        active || ui.memory(|m| m.is_popup_open(id)),
        title,
    );
    if r.clicked() {
        ui.memory_mut(|m| m.toggle_popup(id));
    }
    let direction = if above {
        AboveOrBelow::Above
    } else {
        AboveOrBelow::Below
    };
    popup::popup_above_or_below_widget(
        ui,
        id,
        &r,
        direction,
        popup::PopupCloseBehavior::CloseOnClickOutside,
        |ui| {
            ui.set_width(224.);
            ScrollArea::vertical()
                .max_height((ui.ctx().screen_rect().height() - 100.).max(120.))
                .show(ui, contents);
        },
    );
    r
}
