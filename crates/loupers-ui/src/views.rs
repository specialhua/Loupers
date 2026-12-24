use super::*;
use actions::Action;
pub const COLORS: [Color32; 5] = [
    Color32::from_rgb(241, 96, 95),
    Color32::from_rgb(242, 196, 76),
    Color32::from_rgb(70, 194, 138),
    Color32::from_rgb(87, 161, 249),
    Color32::from_rgb(177, 130, 232),
];
pub fn uv() -> Rect {
    Rect::from_min_max(Pos2::ZERO, pos2(1., 1.))
}
pub fn fit(r: Rect, s: Vec2) -> Rect {
    Rect::from_center_size(r.center(), s * (r.width() / s.x).min(r.height() / s.y))
}
fn draw(p: &Painter, r: Rect, t: TextureHandle) {
    p.image(t.id(), fit(r, t.size_vec2()), uv(), Color32::WHITE);
}
fn marks(ui: &mut Ui, p: &Photo, act: &mut Option<Action>) {
    let pal = Palette::get(ui.ctx());
    ui.spacing_mut().item_spacing.x = 3.;
    for n in 1..=5 {
        let (r, res) = ui.allocate_exact_size(vec2(15., 18.), Sense::click());
        icons::star(
            ui.painter(),
            r.center(),
            7.,
            if p.marks.rating >= n || res.hovered() {
                pal.rating
            } else {
                pal.border
            },
        );
        if res.clicked() {
            *act = Some(Action::Rate(n))
        }
    }
    ui.separator();
    for (n, col) in COLORS.iter().enumerate() {
        let (r, response) = ui.allocate_exact_size(vec2(14., 18.), Sense::click());
        ui.painter().circle_filled(r.center(), 4.5, *col);
        if color(&p.marks.label) == Some(n) || response.hovered() {
            ui.painter()
                .circle_stroke(r.center(), 6.5, Stroke::new(1_f32, *col));
        }
        if response.clicked() {
            *act = Some(Action::Label(Some(n)))
        }
    }
    if ui
        .selectable_label(p.rejected, RichText::new("X").color(pal.status_error))
        .clicked()
    {
        *act = Some(Action::Reject)
    }
}
fn exif_bar(ui: &mut Ui, p: &Photo, act: &mut Option<Action>) {
    let info = &p.info;
    let join = |a: &str, b: &str| {
        [a, b]
            .into_iter()
            .filter(|s| !s.is_empty())
            .collect::<Vec<_>>()
            .join("    ")
    };
    let first = join(&info.aperture, &info.iso);
    let second = join(&info.shutter, &info.ev);
    let exposure = !first.is_empty() || !second.is_empty();
    let optics = !info.camera.is_empty() || !info.lens.is_empty() || !info.focal.is_empty();
    let pal = Palette::get(ui.ctx());
    // Reserve the entire rating cluster before allocating text. Narrow previews
    // keep the same controls right-aligned on their own row.
    const MARKS: f32 = 224.;
    let width = ui.available_width();
    let stacked = width < MARKS + if exposure && optics { 315. } else { 168. };
    let metadata_width = if stacked { width } else { width - MARKS - 8. };
    let mut controls = |ui: &mut Ui| {
        ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
            ui.allocate_ui_with_layout(
                vec2(MARKS, 22.),
                Layout::left_to_right(Align::Center),
                |ui| marks(ui, p, act),
            );
        });
    };
    let metadata = |ui: &mut Ui| {
        if exposure {
            let w = if optics {
                (metadata_width * 0.4).min(178.)
            } else {
                metadata_width
            };
            ui.allocate_ui_with_layout(vec2(w, 40.), Layout::top_down(Align::Min), |ui| {
                if !first.is_empty() {
                    ui.add(Label::new(RichText::new(&first).strong().size(14.)).truncate())
                        .on_hover_text(&first);
                }
                if !second.is_empty() {
                    ui.add(Label::new(&second).truncate())
                        .on_hover_text(&second);
                }
            });
        }
        if exposure && optics {
            ui.separator();
        }
        if optics {
            ui.allocate_ui_with_layout(
                vec2(ui.available_width(), 40.),
                Layout::top_down(Align::Min),
                |ui| {
                    if !info.camera.is_empty() {
                        ui.add(
                            Label::new(RichText::new(&info.camera).strong().size(14.)).truncate(),
                        )
                        .on_hover_text(&info.camera);
                    }
                    if !info.lens.is_empty() || !info.focal.is_empty() {
                        ui.horizontal(|ui| {
                            let pill = ui.painter().layout_no_wrap(
                                info.focal.clone(),
                                FontId::proportional(11.),
                                pal.text_primary,
                            );
                            if !info.lens.is_empty() {
                                let reserve = if info.focal.is_empty() {
                                    0.
                                } else {
                                    pill.size().x + 12. + ui.spacing().item_spacing.x
                                };
                                let max = (ui.available_width() - reserve).max(0.);
                                ui.scope(|ui| {
                                    ui.set_max_width(max);
                                    ui.add(
                                        Label::new(
                                            RichText::new(&info.lens).color(pal.text_secondary),
                                        )
                                        .truncate(),
                                    )
                                    .on_hover_text(&info.lens);
                                });
                            }
                            if !info.focal.is_empty() {
                                let (rect, _) = ui.allocate_exact_size(
                                    vec2(pill.size().x + 12., 18.),
                                    Sense::hover(),
                                );
                                ui.painter().rect_filled(rect, 9., pal.card_hover);
                                ui.painter().galley(
                                    rect.center() - pill.size() * 0.5,
                                    pill,
                                    pal.text_primary,
                                );
                            }
                        });
                    }
                },
            );
        }
    };
    if !exposure && !optics {
        ui.horizontal(controls);
    } else if stacked {
        ui.horizontal(metadata);
        ui.horizontal(controls);
    } else {
        ui.horizontal(|ui| {
            ui.allocate_ui_with_layout(
                vec2(metadata_width, 40.),
                Layout::left_to_right(Align::Center),
                metadata,
            );
            controls(ui);
        });
    }
}

impl App {
    pub fn side(&mut self, ctx: &Context) {
        let pal = Palette::get(ctx);
        let l = self.lang();
        let mut go = None;
        let mut add = None;
        let mut remove = None;
        SidePanel::left("roots")
            .resizable(false)
            .exact_width(if ctx.screen_rect().width() < 940. {
                170.
            } else {
                184.
            })
            .frame(Frame::new().inner_margin(Margin::ZERO).fill(pal.sidebar_bg))
            .show(ctx, |ui| {
                let count = self.settings.roots.len();
                TopBottomPanel::bottom("sources")
                    .exact_height(chrome::BAR_HEIGHT)
                    .frame(chrome::bar_frame(pal))
                    .show_inside(ui, |ui| {
                        ui.horizontal(|ui| {
                            ui.spacing_mut().item_spacing.x = 1.;
                            if icon(ui, Icon::Add, false, l.addroot()).clicked() && !self.auto {
                                add = loupers_platform::pick()
                            }
                            let current = self
                                .settings
                                .roots
                                .iter()
                                .enumerate()
                                .filter(|(_, p)| self.settings.last.starts_with(p))
                                .max_by_key(|(_, p)| p.components().count())
                                .map(|(i, _)| i);
                            if ui
                                .add_enabled_ui(current.is_some(), |ui| {
                                    icon(ui, Icon::Remove, false, l.remove())
                                })
                                .inner
                                .clicked()
                            {
                                remove = current
                            }
                            chrome::menu(ui, Icon::More, l.path(), false, true, |ui| {
                                ui.label(l.path());
                                let input = ui.add(
                                    TextEdit::singleline(&mut self.lib.input)
                                        .desired_width(230.)
                                        .hint_text(l.folder()),
                                );
                                if ui.button(l.add()).clicked()
                                    || input.lost_focus()
                                        && ui.input(|i| i.key_pressed(eframe::egui::Key::Enter))
                                {
                                    add = Some(PathBuf::from(self.lib.input.trim()));
                                    ui.memory_mut(|m| m.close_popup())
                                }
                            });
                            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                                let sources = format!(
                                    "{count} {}",
                                    if count == 1 { l.source() } else { l.sources() }
                                );
                                ui.add(
                                    Label::new(RichText::new(&sources).color(pal.text_secondary))
                                        .truncate(),
                                )
                                .on_hover_text(sources);
                            });
                        });
                    });
                Frame::new()
                    .inner_margin(Margin::symmetric(12, 10))
                    .show(ui, |ui| {
                        ui.horizontal(|ui| {
                            ui.label(RichText::new("LOUPERS").strong().size(14.));
                            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                                if icon(ui, Icon::Prev, false, l.folders()).clicked() {
                                    self.sidebar = false
                                }
                            });
                        });
                        ui.add_space(8.);
                        ui.add(
                            TextEdit::singleline(&mut self.lib.search)
                                .desired_width(ui.available_width())
                                .hint_text(l.search()),
                        );
                        if !self.lib.search.is_empty() {
                            ScrollArea::vertical()
                                .max_height(192.)
                                .id_salt("results")
                                .show(ui, |ui| {
                                    for path in self.lib.matches() {
                                        if ui
                                            .selectable_label(
                                                false,
                                                path.file_name().unwrap().to_string_lossy(),
                                            )
                                            .on_hover_text(path.display().to_string())
                                            .clicked()
                                        {
                                            go = Some(path)
                                        }
                                    }
                                });
                        }
                        ui.add_space(12.);
                        ui.label(RichText::new(l.library()).small().weak().strong());
                        ScrollArea::both()
                            .id_salt("tree")
                            .auto_shrink([false, false])
                            .show(ui, |ui| {
                                for p in &self.settings.roots {
                                    ui.add_space(4.);
                                    library::tree(
                                        ui,
                                        p,
                                        &self.settings.last,
                                        &mut self.lib.children,
                                        &mut go,
                                    );
                                }
                            });
                    });
            });
        if self.auto {
            return;
        }
        if let Some(path) = add {
            if let Ok(p) = path.canonicalize() {
                if p.is_dir() && !self.settings.roots.contains(&p) {
                    self.settings.roots.push(p.clone());
                    self.lib.input.clear();
                    if let Some(w) = &mut self.lib.watcher {
                        if let Err(e) = w.add(&p) {
                            self.status = e.to_string()
                        }
                    }
                    self.lib.refresh(ctx, &self.settings.roots);
                    go = Some(p)
                }
            } else {
                self.status = l.missing().into()
            }
        }
        if let Some(i) = remove {
            let root = self.settings.roots.remove(i);
            if let Some(w) = &mut self.lib.watcher {
                w.remove(&root)
            }
            self.lib.children.clear();
            self.lib.index.retain(|(_, p)| !p.starts_with(&root));
            self.lib.refresh(ctx, &self.settings.roots);
            if self.settings.last.starts_with(&root) {
                self.folder(self.settings.roots.first().cloned().unwrap_or_default())
            }
            self.save()
        }
        if let Some(p) = go {
            if p.is_dir() {
                self.folder(p)
            } else if let Some(parent) = p.parent() {
                self.folder(parent.to_owned());
                if let Some(i) = self
                    .files
                    .iter()
                    .position(|f| f.path == p || f.companions.contains(&p))
                {
                    self.select(i, Modifiers::NONE);
                    self.scroll_to = Some(ScrollTo::Center)
                }
            }
        }
    }
    pub fn strip_columns(&self, ctx: &Context) -> usize {
        let width = ctx.screen_rect().width();
        let n = match self.settings.columns {
            1..=3 => self.settings.columns,
            _ if width >= 1200. => 3,
            _ => 2,
        };
        if width < 950. {
            n.min(2)
        } else {
            n
        }
    }
    pub fn viewer(&mut self, ctx: &Context) {
        let pal = Palette::get(ctx);
        let l = self.lang();
        let available = ctx.available_rect().width();
        let n = self.strip_columns(ctx);
        let strip = if n == 3 { 340. } else { 246. };
        let width = (available - strip).clamp(available * 0.55, available * 0.68);
        SidePanel::right("studio")
            .resizable(false)
            .exact_width(width)
            .frame(Frame::new().fill(pal.canvas_bg))
            .show(ctx, |ui| {
                if let Some(i) = self.selection.focus {
                    if self.mode() == ViewMode::Preview {
                        self.review.hover = None;
                        self.single(ui, i)
                    } else {
                        Frame::new().inner_margin(8).show(ui, |ui| self.compare(ui));
                    }
                } else {
                    ui.centered_and_justified(|ui| {
                        ui.weak(if self.order.is_empty() {
                            l.empty()
                        } else {
                            l.preview()
                        });
                    });
                }
            });
    }
    pub(super) fn single(&mut self, ui: &mut Ui, i: usize) {
        let ctx = ui.ctx().clone();
        let pal = Palette::get(&ctx);
        let l = self.lang();
        let p = &self.files[i];
        let id = self.ids[i];
        let video = p.video;
        let loaded = self.textures.full(id).map(|(v, _)| v);
        TopBottomPanel::bottom("readout")
            .default_height(62.)
            .frame(
                Frame::new()
                    .fill(pal.bar_bg)
                    .inner_margin(Margin::symmetric(14, 9)),
            )
            .show_inside(ui, |ui| {
                exif_bar(ui, p, &mut self.context_action);
                if self.inspect {
                    if let Some(s) = loaded {
                        ui.weak(format!("{}    {:.0} × {:.0}", l.detail(), s.x, s.y));
                    }
                    let path = p.path.display().to_string();
                    ui.add(Label::new(RichText::new(&path).weak()).truncate())
                        .on_hover_text(path);
                }
            });
        let (r, response) = ui.allocate_exact_size(ui.available_size(), Sense::click_and_drag());
        let painter = ui.painter_at(r);
        painter.rect_filled(r, 0., pal.canvas_bg);
        if video {
            painter.text(
                r.center(),
                Align2::CENTER_CENTER,
                l.video(),
                FontId::proportional(14.),
                pal.text_secondary,
            );
            return;
        }
        let preview = self
            .textures
            .get((id, PREVIEW))
            .or_else(|| self.textures.get((id, THUMB)));
        if response.double_clicked() {
            self.zoom = if self.zoom == 1. { 0. } else { 1. };
            self.pan = Vec2::ZERO
        }
        let full = self.textures.full(id);
        let Some(s) = full
            .map(|v| v.0)
            .or_else(|| preview.as_ref().map(TextureHandle::size_vec2))
        else {
            return;
        };
        let base = fit(r, s);
        let mut z = if self.zoom == 0. {
            (s.x / base.width() / ctx.pixels_per_point()).max(1.)
        } else {
            self.zoom
        };
        if response.hovered() {
            let scale = ctx.input(|i| (i.smooth_scroll_delta.y * 0.005).exp() * i.zoom_delta());
            if scale != 1. {
                z = (z * scale).clamp(1., 32.);
                self.zoom = z
            }
        }
        self.pan += response.drag_delta();
        let limit = ((base.size() * z - r.size()) * 0.5).max(Vec2::ZERO);
        self.pan = self.pan.clamp(-limit, limit);
        let dest = Rect::from_center_size(r.center() + self.pan, base.size() * z);
        if let Some((_, tiles)) = full {
            for (part, tex) in tiles {
                let tile = Rect::from_min_size(
                    dest.min + dest.size() * part.min.to_vec2(),
                    dest.size() * part.size(),
                );
                if tile.intersects(r) {
                    painter.image(tex.id(), tile, uv(), Color32::WHITE);
                }
            }
        } else if let Some(t) = &preview {
            draw(&painter, dest, t.clone())
        }
        if z > 1. {
            if let Some(t) = preview {
                let map = fit(
                    Rect::from_min_size(r.min + vec2(10., 10.), vec2(118., 90.)),
                    s,
                );
                draw(&painter, map, t);
                let visible = r.intersect(dest);
                let part = Rect::from_min_size(
                    map.min + (visible.min - dest.min) / dest.size() * map.size(),
                    visible.size() / dest.size() * map.size(),
                );
                painter.rect_stroke(part, 0., Stroke::new(1_f32, pal.accent), StrokeKind::Inside);
                let scrub = ui.interact(map, ui.id().with("zoom-map"), Sense::click_and_drag());
                if let Some(pt) = scrub.interact_pointer_pos() {
                    self.pan = (map.center() - pt) / map.size() * dest.size()
                }
            }
        }
    }
    pub fn grid(&mut self, ctx: &Context, offset: Option<f32>) -> bool {
        let pal = Palette::get(ctx);
        let l = self.lang();
        CentralPanel::default()
            .frame(Frame::new().fill(pal.grid_bg).inner_margin(6))
            .show(ctx, |ui| {
                if self.order.is_empty() {
                    self.plan(ctx, vec![], vec![]);
                    ui.centered_and_justified(|ui| {
                        ui.weak(if self.files.is_empty() {
                            l.empty()
                        } else {
                            l.none()
                        })
                    });
                    return true;
                }

                let strip = self.mode() != ViewMode::Grid;
                self.cols = if self.bench.is_some() {
                    4
                } else if strip {
                    self.strip_columns(ctx)
                } else {
                    ((ui.available_width() - 16.) / 162.).floor().max(1.) as usize
                };
                let row_h = if strip && self.cols == 3 {
                    124.
                } else if strip && self.cols == 1 {
                    194.
                } else {
                    144.
                };
                // One partially visible row plus one prefetched row on either side.
                let slots = self.cols * ((ui.available_height() / row_h).ceil() as usize + 3);
                self.textures.reserve_grid(slots.min(self.order.len()));
                let mut rows = vec![];
                let mut groups = vec![];
                let mut y = 0.;
                let mut start = 0;
                let mut target = None;
                let height = ui.available_height();
                let salt = (if strip { "strip" } else { "grid" }, &self.settings.last);
                let request = self.scroll_to.take();
                let focus = self.selection.focus.filter(|_| request.is_some());
                while start < self.order.len() {
                    let mut end = self.order.len();
                    if self.filter.sort == Sort::Capture {
                        let day = self.files[self.order[start]].day();
                        end = start + 1;
                        while end < self.order.len() && day == self.files[self.order[end]].day() {
                            end += 1
                        }
                        groups.push((
                            y,
                            if day == "Undated" { l.undated() } else { day }.to_string(),
                        ));
                        y += 28.;
                    }
                    for a in (start..end).step_by(self.cols) {
                        let b = (a + self.cols).min(end);
                        if focus.is_some_and(|id| self.order[a..b].contains(&id)) {
                            target = match request {
                                Some(ScrollTo::Center) => Some(y + (row_h - height) * 0.5),
                                Some(ScrollTo::Reveal) => {
                                    // ScrollArea::id_salt hashes its salt before make_persistent_id.
                                    let id = ui.make_persistent_id(Id::new(salt));
                                    let top = scroll_area::State::load(ctx, id)
                                        .unwrap_or_default()
                                        .offset
                                        .y;
                                    if y + row_h > top + height {
                                        Some(y + row_h - height)
                                    } else if y < top {
                                        Some(y)
                                    } else {
                                        None
                                    }
                                }
                                None => None,
                            }
                        }
                        rows.push((y, a, b));
                        y += row_h;
                    }
                    start = end
                }
                let mut area = ScrollArea::vertical()
                    .auto_shrink([false, false])
                    .enable_scrolling(self.bench.is_none())
                    .id_salt(salt);
                let mut minimap = None;
                if groups.len() > 1 {
                    let r = ui.available_rect_before_wrap();
                    let strip = Rect::from_min_max(pos2(r.max.x - 10., r.min.y), r.max);
                    let resp = ui.interact(strip, ui.id().with("dates"), Sense::click_and_drag());
                    if let Some(p) = resp.interact_pointer_pos() {
                        target = Some((p.y - strip.top()) / strip.height() * y - height * 0.5)
                    }
                    minimap = Some(strip);
                    area = area.max_width(r.width() - 14.)
                }
                if let Some(val) = offset.or(target) {
                    area = area.vertical_scroll_offset(val.clamp(0., (y - height).max(0.)))
                }
                let result = area.show_viewport(ui, |ui, vp| {
                    ui.set_min_size(vec2(ui.available_width(), y));
                    let origin = ui.max_rect().min;
                    let a = rows.partition_point(|&(r, _, _)| r + row_h <= vp.min.y);
                    let b = rows.partition_point(|&(r, _, _)| r < vp.max.y);
                    let ids = |slice: &[(f32, usize, usize)]| {
                        slice
                            .iter()
                            .flat_map(|&(_, s, e)| self.order[s..e].iter().copied())
                            .collect::<Vec<_>>()
                    };
                    let visible = ids(&rows[a..b]);
                    let mut near = ids(&rows[b..(b + 1).min(rows.len())]);
                    near.extend(ids(&rows[a.saturating_sub(1)..a]));
                    self.plan(ctx, visible, near);
                    for (top, name) in &groups {
                        if *top + 28. >= vp.min.y && *top < vp.max.y {
                            ui.painter().text(
                                origin + vec2(6., *top + 14.),
                                Align2::LEFT_CENTER,
                                name,
                                FontId::proportional(13.),
                                pal.accent,
                            );
                        }
                    }
                    let width = (ui.available_width() - 8.) / self.cols as f32;
                    for &(top, s, e) in &rows[a..b] {
                        for n in s..e {
                            let i = self.order[n];
                            let cell = Rect::from_min_size(
                                origin + vec2((n - s) as f32 * width, top),
                                vec2(width, row_h),
                            )
                            .shrink(3.);
                            self.cell(ui, i, cell);
                        }
                    }
                    b == rows.len()
                });
                if let Some(r) = minimap {
                    let painter = ui.painter();
                    painter.rect_filled(r, 3., pal.border);
                    for (top, _) in &groups {
                        let pt = r.min + vec2(0., *top / y * r.height());
                        painter.line_segment(
                            [pt, pt + vec2(r.width(), 0.)],
                            Stroke::new(1_f32, pal.text_secondary),
                        );
                    }
                    let thumb = Rect::from_min_size(
                        r.min + vec2(0., result.state.offset.y / y * r.height()),
                        vec2(r.width(), (height / y * r.height()).max(5.)),
                    );
                    painter.rect_filled(thumb.intersect(r), 2., pal.accent);
                }
                #[cfg(test)]
                {
                    self.grid_offset = result.state.offset.y;
                }
                result.inner
            })
            .inner
    }
    fn cell(&mut self, ui: &mut Ui, i: usize, r: Rect) {
        let pal = Palette::get(ui.ctx());
        let l = self.lang();
        let id = self.ids[i];
        let resp = ui.interact(r, ui.id().with(id), Sense::click());
        let p = &self.files[i];
        let paint = ui.painter_at(r);
        let bg = if self.selection.ids.contains(&i) {
            pal.card_selected
        } else if resp.hovered() {
            pal.card_hover
        } else {
            pal.card_bg
        };
        paint.rect_filled(r, 4., bg);
        if self.selection.focus == Some(i) {
            paint.rect_stroke(r, 4., Stroke::new(1_f32, pal.accent), StrokeKind::Inside);
        }
        let mut image = r.shrink(6.);
        image.max.y -= 36.;
        if let Some(t) = self.textures.get((id, THUMB)) {
            draw(&paint, image, t)
        } else {
            paint.rect_filled(image.shrink(5.), 3., pal.card_placeholder);
            if p.video {
                paint.text(
                    image.center(),
                    Align2::CENTER_CENTER,
                    l.movie(),
                    FontId::proportional(12.),
                    pal.text_secondary,
                );
            }
        }
        let label = LABELS.iter().position(|&v| v == p.marks.label);
        if let Some(n) = label {
            paint.rect_filled(
                Rect::from_min_size(r.left_bottom() - vec2(-4., 3.), vec2(r.width() - 8., 2.)),
                1.,
                COLORS[n],
            );
        }
        if p.raw {
            let badge = p
                .companions
                .first()
                .map(|p| format!("+{}", ext(p).to_uppercase()))
                .unwrap_or("RAW".into());
            let badge_rect = Rect::from_min_size(image.right_top() - vec2(42., 0.), vec2(42., 16.));
            paint.rect_filled(badge_rect, 8., pal.badge_bg);
            paint.text(
                badge_rect.center(),
                Align2::CENTER_CENTER,
                badge,
                FontId::proportional(10.),
                pal.badge_fg,
            );
        }

        let rating = p.marks.rating.clamp(0, 5) as usize;
        if rating > 0 {
            for n in 0..5 {
                icons::star(
                    &paint,
                    r.center_bottom() + vec2((n as f32 - 2.) * 12., -11.),
                    5.5,
                    if n < rating { pal.rating } else { pal.border },
                );
            }
        }
        let mut name = p.name();
        if name.chars().count() > 15 && r.width() < 125. {
            name = format!(
                "{}…{}",
                name.chars().take(6).collect::<String>(),
                name.chars()
                    .skip(name.chars().count() - 6)
                    .collect::<String>()
            )
        }
        paint.text(
            r.center_bottom() - vec2(0., if rating > 0 { 19. } else { 12. }),
            Align2::CENTER_BOTTOM,
            name,
            FontId::proportional(11.),
            if self.selection.ids.contains(&i) {
                pal.text_on_selected
            } else {
                pal.text_primary
            },
        );
        if p.rejected {
            paint.rect_filled(r, 4., pal.reject_scrim);
            paint.text(
                r.center(),
                Align2::CENTER_CENTER,
                "X",
                FontId::proportional(22.),
                COLORS[0],
            );
        }
        if self.bench.is_some() {
            return;
        }
        if resp.double_clicked() && self.mode() == ViewMode::Grid {
            self.select(i, Modifiers::NONE);
            self.act(Action::Grid);
        } else if resp.clicked() {
            self.select(i, ui.input(|i| i.modifiers))
        }
        if resp.secondary_clicked() && !self.selection.ids.contains(&i) {
            self.select(i, Modifiers::NONE)
        }
        resp.context_menu(|ui| {
            if !self.auto {
                self.archive_buttons(ui, true);
                ui.separator();
            }
            for (label, a) in [
                (l.edit(), Action::Open),
                (l.approve(), Action::Label(Some(2))),
                (l.reject(), Action::Reject),
                (l.stars(), Action::Rate(0)),
                (l.label(), Action::Label(None)),
                (l.trash(), Action::Trash),
                (l.trash_all(), Action::TrashRejected),
                (l.undo(), Action::Undo),
            ] {
                if ui.button(label).clicked() {
                    self.context_action = Some(a);
                    ui.close_menu();
                }
            }
        });
    }
}
