use super::*;
use actions::Action;
const COLORS: [Color32; 5] = [
    Color32::from_rgb(241, 96, 95),
    Color32::from_rgb(242, 196, 76),
    Color32::from_rgb(70, 194, 138),
    Color32::from_rgb(87, 161, 249),
    Color32::from_rgb(177, 130, 232),
];
const ACCENT: Color32 = Color32::from_rgb(99, 197, 224);
fn uv() -> Rect {
    Rect::from_min_max(Pos2::ZERO, pos2(1., 1.))
}
fn fit(r: Rect, s: Vec2) -> Rect {
    Rect::from_center_size(r.center(), s * (r.width() / s.x).min(r.height() / s.y))
}
fn draw(p: &Painter, r: Rect, t: TextureHandle) {
    p.image(t.id(), fit(r, t.size_vec2()), uv(), Color32::WHITE);
}
impl App {
    pub fn toolbar(&mut self, ctx: &Context) {
        let l = self.lang();
        TopBottomPanel::top("tools").show(ctx,|ui|{
ui.add_space(5.);ui.horizontal_wrapped(|ui|{
if ui.selectable_label(self.sidebar,l.folders()).clicked(){self.act(Action::Sidebar)}
if ui.button(if self.settings.compact{l.large()}else{l.compact()}).clicked(){self.act(Action::Grid)}
ui.separator();
let mut dirty=false;
ui.menu_button(l.filter(),|ui|{
for n in 0..5{dirty|=ui.checkbox(&mut self.filter.ratings[n],format!("{} {}",n+1,l.star())).changed()}
ui.separator();for(n,label)in l.colors().iter().enumerate(){dirty|=ui.checkbox(&mut self.filter.labels[n],*label).changed()}
dirty|=ui.checkbox(&mut self.filter.rejected,l.rejected()).changed();
if ui.button(l.clear()).clicked(){self.filter.ratings=[false;5];self.filter.labels=[false;5];self.filter.rejected=false;dirty=true}});
ui.menu_button(l.sort(self.filter.sort),|ui|{
for mode in [Sort::Name,Sort::Capture,Sort::Modified,Sort::Rating,Sort::Size]{dirty|=ui.radio_value(&mut self.filter.sort,mode,l.sort(mode)).changed()}
dirty|=ui.checkbox(&mut self.filter.reverse,l.reverse()).changed();});
dirty|=ui.add(TextEdit::singleline(&mut self.filter.text).desired_width(118.).hint_text(l.filename())).changed();
if dirty{self.reorder()}
ui.weak(format!("{} / {}    {} {}",self.order.len(),self.files.len(),self.selection.ids.len(),l.selected()));
ui.menu_button(l.settings(),|ui|{
 let mut changed=false;
 for (key,label) in [(LangSetting::Auto,"Auto"),(LangSetting::En,"English"),(LangSetting::ZhHans,"简体中文")]{
 changed|=ui.radio_value(&mut self.settings.language,key,label).changed();
 }
 ui.separator();
 for (set,name) in [(LabelSet::Lightroom,"Lightroom"),(LabelSet::Bridge,"Bridge")]{
 changed|=ui.radio_value(&mut self.settings.label_set,set,name).changed();
 }
 changed|=ui.checkbox(&mut self.settings.persist_reject,l.persist()).changed();
 if changed{self.ensure_fonts();self.save();ctx.request_repaint()}
 });

ui.menu_button(l.editor(),|ui|{
let mut changed=ui.radio_value(&mut self.settings.editor,None,l.system()).changed();for e in &self.editors{let name=Path::new(e).file_stem().unwrap().to_string_lossy();changed|=ui.radio_value(&mut self.settings.editor,Some(e.clone()),name).changed()}
if changed{self.save()}
if ui.button(l.open()).clicked(){self.act(Action::Open)}
});
ui.toggle_value(&mut self.hud,l.stats());});
ui.add_space(4.);
if self.hud{let q=self.pool.queue.counts();let p=|v|bench::percentile(self.times.iter().copied().collect(),v);
ui.monospace(format!("{:.0} fps    p95 {:.2} ms    RSS {:.1} MB    {} {:.1} MB    {} {}    {} {}    {} {}",1000./p(0.5).max(0.1),p(0.95),Host.process_rss_bytes().unwrap_or(0)as f64/1e6,l.grid(),self.textures.bytes as f64/1e6,l.active(),q.active,l.cancelled(),q.cancelled_before_decode,l.errors(),self.failed.len()));}
if !self.status.is_empty(){ui.horizontal(|ui|{ui.colored_label(Color32::LIGHT_YELLOW,&self.status);if ui.small_button(l.dismiss()).clicked(){self.status.clear()}});}
});
    }
    pub fn side(&mut self, ctx: &Context) {
        let l = self.lang();
        let mut go = None;
        let mut add = None;
        let mut remove = None;
        SidePanel::left("roots")
            .default_width(194.)
            .width_range(156.0..=350.)
            .show(ctx, |ui| {
                ui.add_space(12.);
                ui.heading("LOUPERS");
                ui.add_space(14.);
                ui.add(TextEdit::singleline(&mut self.lib.search).hint_text(l.search()));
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
                ui.add_space(8.);
                ui.horizontal(|ui| {
                    ui.weak(l.library());
                    if ui.small_button(l.addroot()).clicked() {
                        add = loupers_platform::pick()
                    }
                });
                ui.horizontal(|ui| {
                    ui.add(
                        TextEdit::singleline(&mut self.lib.input)
                            .desired_width(ui.available_width() - 42.)
                            .hint_text(l.folder()),
                    );
                    if ui.small_button(l.add()).clicked() {
                        add = Some(PathBuf::from(self.lib.input.trim()))
                    }
                });
                ScrollArea::both().id_salt("tree").show(ui, |ui| {
                    for (i, p) in self.settings.roots.iter().enumerate() {
                        ui.separator();
                        ui.horizontal_top(|ui| {
                            if ui.small_button("−").on_hover_text(l.remove()).clicked() {
                                remove = Some(i)
                            }
                            ui.vertical(|ui| {
                                library::tree(
                                    ui,
                                    p,
                                    &self.settings.last,
                                    &mut self.lib.children,
                                    &mut go,
                                )
                            });
                        });
                    }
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
                    self.scroll_to = true
                }
            }
        }
    }
    pub fn preview(&mut self, ctx: &Context, i: usize) {
        let l = self.lang();
        let w = ctx.available_rect().width();
        let width = if self.settings.compact {
            (w - 310.).max(w * 0.45)
        } else {
            w * 0.40
        };
        SidePanel::right("viewer")
            .resizable(false)
            .exact_width(width)
            .show(ctx, |ui| {
                let p = &self.files[i];
                let id = self.ids[i];
                let title = p.name();
                let info = p.info.clone();
                let size = p.size;
                let video = p.video;
                ui.horizontal(|ui| {
                    if ui.button("×").clicked() {
                        self.selection = Selection::default();
                        self.zoom = 1.
                    }
                    ui.label(RichText::new(title).strong());
                });
                ui.allocate_ui_with_layout(
                    ui.available_size(),
                    Layout::bottom_up(Align::Min),
                    |ui| {
                        if self.inspect {
                            ui.label(format!(
                                "{}\n{}\n{}    {}    {:.2} MB",
                                info.camera,
                                info.lens,
                                info.date,
                                info.resolution,
                                size as f64 / 1e6
                            ));
                        }
                        ui.horizontal_wrapped(|ui| {
                            ui.toggle_value(&mut self.inspect, "EXIF");
                            ui.weak(&info.exposure);
                        });
                        ui.horizontal(|ui| {
                            for n in 1..=5 {
                                if ui
                                    .selectable_label(self.files[i].marks.rating >= n, "★")
                                    .clicked()
                                {
                                    self.context_action = Some(Action::Rate(n))
                                }
                            }
                            ui.separator();
                            for (n, col) in COLORS.iter().enumerate() {
                                if ui.small_button(RichText::new("●").color(*col)).clicked() {
                                    self.context_action = Some(Action::Label(Some(n)))
                                }
                            }
                            if ui.selectable_label(self.files[i].rejected, "X").clicked() {
                                self.context_action = Some(Action::Reject)
                            }
                        });
                        let (r, response) =
                            ui.allocate_exact_size(ui.available_size(), Sense::click_and_drag());
                        let painter = ui.painter_at(r);
                        painter.rect_filled(r, 0., Color32::from_gray(12));
                        if video {
                            painter.text(
                                r.center(),
                                Align2::CENTER_CENTER,
                                l.video(),
                                FontId::proportional(14.),
                                Color32::GRAY,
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
                            let scale = ctx.input(|i| {
                                (i.smooth_scroll_delta.y * 0.005).exp() * i.zoom_delta()
                            });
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
                                painter.rect_stroke(
                                    part,
                                    0.,
                                    Stroke::new(1_f32, ACCENT),
                                    StrokeKind::Inside,
                                );
                                let scrub = ui.interact(
                                    map,
                                    ui.id().with("zoom-map"),
                                    Sense::click_and_drag(),
                                );
                                if let Some(pt) = scrub.interact_pointer_pos() {
                                    self.pan = (map.center() - pt) / map.size() * dest.size()
                                }
                            }
                        }
                    },
                );
            });
    }
    pub fn grid(&mut self, ctx: &Context, offset: Option<f32>) -> bool {
        let l = self.lang();
        CentralPanel::default()
            .frame(Frame::new().fill(Color32::from_gray(18)).inner_margin(6))
            .show(ctx, |ui| {
                if self.order.is_empty() {
                    ui.centered_and_justified(|ui| {
                        ui.weak(if self.files.is_empty() {
                            l.empty()
                        } else {
                            l.none()
                        })
                    });
                    return true;
                }
                let max = ((ui.available_height() / 144.).ceil() as usize) + 4;
                self.cols = (((ui.available_width() - 20.) / 146.).floor().max(1.) as usize)
                    .min((64 / max).max(1));
                if self.settings.compact {
                    self.cols = self.cols.min(3)
                }
                let mut rows = vec![];
                let mut groups = vec![];
                let mut y = 0.;
                let mut start = 0;
                let mut target = None;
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
                        if self.scroll_to
                            && self
                                .selection
                                .focus
                                .is_some_and(|id| self.order[a..b].contains(&id))
                        {
                            target = Some(y + 72. - ui.available_height() * 0.5)
                        }
                        rows.push((y, a, b));
                        y += 144.;
                    }
                    start = end
                }
                self.scroll_to = false;
                let height = ui.available_height();
                let mut area = ScrollArea::vertical()
                    .auto_shrink([false, false])
                    .id_salt(&self.settings.last);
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
                    let a = rows.partition_point(|&(r, _, _)| r + 144. <= vp.min.y);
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
                                ACCENT,
                            );
                        }
                    }
                    let width = (ui.available_width() - 8.) / self.cols as f32;
                    for &(top, s, e) in &rows[a..b] {
                        for n in s..e {
                            let i = self.order[n];
                            let cell = Rect::from_min_size(
                                origin + vec2((n - s) as f32 * width, top),
                                vec2(width, 144.),
                            )
                            .shrink(3.);
                            self.cell(ui, i, cell);
                        }
                    }
                    b == rows.len()
                });
                if let Some(r) = minimap {
                    let painter = ui.painter();
                    painter.rect_filled(r, 3., Color32::from_gray(45));
                    for (top, _) in &groups {
                        let pt = r.min + vec2(0., *top / y * r.height());
                        painter.line_segment(
                            [pt, pt + vec2(r.width(), 0.)],
                            Stroke::new(1_f32, Color32::GRAY),
                        );
                    }
                    let thumb = Rect::from_min_size(
                        r.min + vec2(0., result.state.offset.y / y * r.height()),
                        vec2(r.width(), (height / y * r.height()).max(5.)),
                    );
                    painter.rect_filled(thumb.intersect(r), 2., ACCENT);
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
        let l = self.lang();
        let id = self.ids[i];
        let resp = ui.interact(r, ui.id().with(id), Sense::click());
        let p = &self.files[i];
        let paint = ui.painter_at(r);
        let bg = if self.selection.ids.contains(&i) {
            Color32::from_rgb(54, 91, 111)
        } else if resp.hovered() {
            Color32::from_gray(55)
        } else {
            Color32::from_gray(31)
        };
        paint.rect_filled(r, 4., bg);
        if self.selection.focus == Some(i) {
            paint.rect_stroke(r, 4., Stroke::new(1_f32, ACCENT), StrokeKind::Inside);
        }
        let mut image = r.shrink(6.);
        image.max.y -= 24.;
        if let Some(t) = self.textures.get((id, THUMB)) {
            draw(&paint, image, t)
        } else {
            paint.rect_filled(image.shrink(5.), 3., Color32::from_gray(38));
            if p.video {
                paint.text(
                    image.center(),
                    Align2::CENTER_CENTER,
                    l.movie(),
                    FontId::proportional(12.),
                    Color32::GRAY,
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
                .map(|p| format!("RAW +{}", ext(p).to_uppercase()))
                .unwrap_or("RAW".into());
            let badge_rect = Rect::from_min_size(image.min, vec2(66., 16.));
            paint.rect_filled(badge_rect, 2., Color32::from_black_alpha(160));
            paint.text(
                badge_rect.center(),
                Align2::CENTER_CENTER,
                badge,
                FontId::proportional(10.),
                Color32::WHITE,
            );
        }
        for n in 0..p.marks.rating.max(0) {
            paint.circle_filled(
                image.left_bottom() + vec2(5. + n as f32 * 8., 5.),
                2.5,
                Color32::GOLD,
            );
        }
        paint.text(
            r.center_bottom() - vec2(0., 6.),
            Align2::CENTER_BOTTOM,
            p.name(),
            FontId::proportional(11.),
            Color32::LIGHT_GRAY,
        );
        if p.rejected {
            paint.rect_filled(r, 4., Color32::from_black_alpha(155));
            paint.text(
                r.center(),
                Align2::CENTER_CENTER,
                "X",
                FontId::proportional(22.),
                COLORS[0],
            );
        }
        if resp.clicked() {
            self.select(i, ui.input(|i| i.modifiers))
        }
        if resp.secondary_clicked() && !self.selection.ids.contains(&i) {
            self.select(i, Modifiers::NONE)
        }
        resp.context_menu(|ui| {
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
