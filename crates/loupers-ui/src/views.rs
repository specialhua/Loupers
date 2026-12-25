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
pub(super) fn draw(p: &Painter, r: Rect, t: TextureHandle) {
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

pub enum NavTarget {
    Root(usize),
    Folder(PathBuf),
    SearchHit(PathBuf),
}

impl App {
    pub(crate) fn active_root_index(&self) -> Option<usize> {
        if self.settings.last.as_os_str().is_empty() {
            return None;
        }
        if let Some(exact) = self
            .settings
            .roots
            .iter()
            .position(|p| p == &self.settings.last)
        {
            return Some(exact);
        }
        self.settings
            .roots
            .iter()
            .enumerate()
            .filter(|(_, p)| self.settings.last.starts_with(p))
            .max_by_key(|(_, p)| p.components().count())
            .map(|(i, _)| i)
    }
    pub(crate) fn accept_root(&mut self, ctx: &Context, path: Option<PathBuf>) {
        if self.tasks.sheet.has_job() {
            return;
        }
        if let Some(p) = path {
            if !self.settings.roots.contains(&p) {
                self.settings.roots.push(p.clone());
                self.browse.lib.input.clear();
                self.browse.lib.root_states.insert(
                    p.clone(),
                    library::RootState {
                        kind: library::SourceKind::Folder,
                        volume: String::new(),
                        online: Some(true),
                    },
                );
                if let Some(w) = &mut self.browse.lib.watcher {
                    w.add(&p);
                }
                self.browse.lib.refresh(ctx, &self.settings.roots);
                self.browse.lib.probe_roots(ctx, &self.settings.roots);
                self.folder(p);
                return;
            }
        }
        self.status = self.lang().missing().into();
    }
    pub(crate) fn remove_root(&mut self, ctx: &Context, i: usize) {
        if i >= self.settings.roots.len() || self.tasks.sheet.has_job() {
            return;
        }
        let root = self.settings.roots.remove(i);
        self.settings.sources.retain(|s| s.path != root);
        self.browse.lib.root_states.remove(&root);
        if let Some(w) = &mut self.browse.lib.watcher {
            w.remove(&root)
        }
        self.browse.lib.children.clear();
        self.browse.lib.index.retain(|(_, p)| !p.starts_with(&root));
        self.browse.lib.refresh(ctx, &self.settings.roots);
        if self.settings.last == root || self.settings.last.starts_with(&root) {
            let fallback = self
                .settings
                .roots
                .iter()
                .find(|r| {
                    self.browse
                        .lib
                        .root_states
                        .get(*r)
                        .is_some_and(library::RootState::is_online)
                })
                .or_else(|| {
                    self.settings.roots.iter().find(|r| {
                        !self
                            .browse
                            .lib
                            .root_states
                            .get(*r)
                            .is_some_and(library::RootState::is_offline)
                    })
                })
                .or_else(|| self.settings.roots.first())
                .cloned()
                .unwrap_or_default();
            self.folder(fallback);
        }
        self.save();
    }
    pub(crate) fn navigate(&mut self, ctx: &Context, target: NavTarget) {
        if self.tasks.sheet.has_job() {
            return;
        }
        match target {
            NavTarget::Root(i) => {
                if let Some(root) = self.settings.roots.get(i).cloned() {
                    let was_offline = self
                        .browse
                        .lib
                        .root_states
                        .get(&root)
                        .is_some_and(library::RootState::is_offline);
                    self.folder(root);
                    if was_offline {
                        self.browse.lib.probe_roots(ctx, &self.settings.roots);
                    }
                }
            }
            NavTarget::Folder(p) => {
                self.folder(p);
            }
            NavTarget::SearchHit(p) => {
                if self
                    .browse
                    .lib
                    .children
                    .values()
                    .any(|dirs| dirs.contains(&p))
                {
                    self.folder(p);
                } else if let Some(parent) = p.parent() {
                    self.folder(parent.to_owned());
                    self.browse.loader.focus = Some(p);
                }
            }
        }
    }
    pub fn side(&mut self, ctx: &Context) {
        let pal = Palette::get(ctx);
        let l = self.lang();
        let mut go: Option<NavTarget> = None;
        let mut add = None;
        let mut remove = None;
        let mut refresh = false;
        let current = self.active_root_index();
        SidePanel::left("roots")
            .resizable(false)
            .exact_width(if ctx.screen_rect().width() < 940. {
                170.
            } else {
                184.
            })
            .frame(Frame::new().inner_margin(Margin::ZERO).fill(pal.sidebar_bg))
            .show(ctx, |ui| {
                if self.tasks.sheet.active() {
                    ui.disable();
                }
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
                                    TextEdit::singleline(&mut self.browse.lib.input)
                                        .desired_width(230.)
                                        .hint_text(l.folder()),
                                );
                                if ui.button(l.add()).clicked()
                                    || input.lost_focus()
                                        && ui.input(|i| i.key_pressed(eframe::egui::Key::Enter))
                                {
                                    add = Some(PathBuf::from(self.browse.lib.input.trim()));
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
                                if icon(ui, Icon::Refresh, false, l.refresh_sources()).clicked() {
                                    refresh = true;
                                }
                            });
                        });
                        ui.add_space(8.);
                        ui.add(
                            TextEdit::singleline(&mut self.browse.lib.search)
                                .desired_width(ui.available_width())
                                .hint_text(l.search()),
                        );
                        if !self.browse.lib.search.is_empty() {
                            ScrollArea::vertical()
                                .max_height(192.)
                                .id_salt("results")
                                .show(ui, |ui| {
                                    for path in self.browse.lib.matches() {
                                        if ui
                                            .selectable_label(
                                                false,
                                                path.file_name().unwrap().to_string_lossy(),
                                            )
                                            .on_hover_text(path.display().to_string())
                                            .clicked()
                                        {
                                            go = Some(NavTarget::SearchHit(path))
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
                                let fallback_state = library::RootState::default();
                                for (idx, p) in self.settings.roots.iter().enumerate() {
                                    ui.add_space(4.);
                                    let state = self
                                        .browse
                                        .lib
                                        .root_states
                                        .get(p)
                                        .unwrap_or(&fallback_state);
                                    library::root_tree(
                                        ui,
                                        idx,
                                        p,
                                        state,
                                        &self.settings.last,
                                        l,
                                        &mut self.browse.lib.children,
                                        &mut go,
                                    );
                                }
                            });
                    });
            });
        if refresh {
            self.browse.lib.children.clear();
            self.browse.lib.probe_roots(ctx, &self.settings.roots);
            self.browse.lib.refresh(ctx, &self.settings.roots);
        }
        if let Some(path) = add {
            self.add_root(ctx, path);
        }
        if let Some(i) = remove {
            self.remove_root(ctx, i);
        }
        if let Some(target) = go {
            self.navigate(ctx, target);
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
                if let Some(i) = self.browse.selection.focus {
                    if self.mode() == ViewMode::Preview {
                        self.review.hover = None;
                        self.single(ui, i)
                    } else {
                        Frame::new().inner_margin(8).show(ui, |ui| self.compare(ui));
                    }
                } else {
                    ui.centered_and_justified(|ui| {
                        ui.weak(if self.browse.order.is_empty() {
                            l.empty()
                        } else {
                            l.preview()
                        });
                    });
                }
            });
    }
    pub(super) fn single(&mut self, ui: &mut Ui, i: usize) {
        self.render_single(ui, i, false);
    }
    fn render_single(&mut self, ui: &mut Ui, i: usize, quick: bool) {
        let ctx = ui.ctx().clone();
        let pal = Palette::get(&ctx);
        let l = self.lang();
        let p = &self.browse.files[i];
        let id = self.browse.ids[i];
        let video = p.video;
        let loaded = self.decode.textures.full(id).map(|(v, _)| v);
        TopBottomPanel::bottom(if quick { "quick-readout" } else { "readout" })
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
            .decode
            .textures
            .get((id, PREVIEW))
            .or_else(|| self.decode.textures.get((id, THUMB)));
        let (zoom_val, pan_val) = if quick {
            (&mut self.quick.zoom, &mut self.quick.pan)
        } else {
            (&mut self.zoom, &mut self.pan)
        };
        let mut toggled = false;
        if response.double_clicked() {
            *zoom_val = if *zoom_val == 1. { 0. } else { 1. };
            *pan_val = Vec2::ZERO;
            toggled = true;
        }
        if quick && toggled {
            self.quick.ignore_scroll = true;
        }
        let full = self.decode.textures.full(id);
        let Some(s) = full
            .map(|v| v.0)
            .or_else(|| preview.as_ref().map(TextureHandle::size_vec2))
        else {
            self.source_badge(ui, r, i);
            return;
        };
        let base = fit(r, s);
        let zoom_cur = if quick { self.quick.zoom } else { self.zoom };
        let mut z = if zoom_cur == 0. {
            (s.x / base.width() / ctx.pixels_per_point()).max(1.)
        } else {
            zoom_cur
        };
        let (has_wheel, smooth_y, raw_y, pinch) = ctx.input(|i| {
            let wheel = i
                .events
                .iter()
                .any(|e| matches!(e, Event::MouseWheel { .. }));
            (
                wheel,
                i.smooth_scroll_delta.y,
                i.raw_scroll_delta.y,
                i.zoom_delta(),
            )
        });
        let mut scroll_y = smooth_y;
        if quick && self.quick.ignore_scroll {
            if has_wheel {
                self.quick.ignore_scroll = false;
                scroll_y = raw_y;
            } else if smooth_y.abs() < 0.01 {
                self.quick.ignore_scroll = false;
                scroll_y = 0.;
            } else {
                scroll_y = 0.;
            }
        }
        if response.hovered() && !toggled {
            let scale = (scroll_y * 0.005).exp() * pinch;
            if scale != 1. {
                z = (z * scale).clamp(1., 32.);
                if quick {
                    self.quick.zoom = z;
                } else {
                    self.zoom = z;
                }
            }
        }
        let pan_val = if quick {
            &mut self.quick.pan
        } else {
            &mut self.pan
        };
        // Normalized image coordinates keep the same point centered across source changes.
        let size = base.size() * z;
        *pan_val += response.drag_delta() / size;
        let limit = ((size - r.size()) * 0.5).max(Vec2::ZERO) / size;
        // A temporary thumbnail at 1:1 can be smaller than the viewport.
        // Clamp its drawing without losing the requested focus for the incoming detail.
        let visible_pan = pan_val.clamp(-limit, limit);
        if full.is_some() || !zoom::wants_detail(zoom_cur) || response.dragged() {
            *pan_val = visible_pan;
        }
        let dest = Rect::from_center_size(r.center() + visible_pan * size, size);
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
                let scrub = ui.interact(
                    map,
                    ui.id()
                        .with(if quick { "quick-zoom-map" } else { "zoom-map" }),
                    Sense::click_and_drag(),
                );
                if let Some(pt) = scrub.interact_pointer_pos() {
                    let next_pan = (map.center() - pt) / map.size();
                    if quick {
                        self.quick.pan = next_pan;
                    } else {
                        self.pan = next_pan;
                    }
                }
            }
        }
        self.source_badge(ui, r, i);
    }
    pub fn quick_look(&mut self, ctx: &Context, viewport: Rect) {
        let Some(i) = self.quick.photo else {
            return;
        };
        if i >= self.browse.files.len() || self.mode() != ViewMode::Grid {
            self.close_quick_look();
            return;
        }
        let pal = Palette::get(ctx);
        let l = self.lang();
        let pos = self.browse.order.iter().position(|&x| x == i);
        let Some(pos) = pos else {
            self.close_quick_look();
            return;
        };
        let total = self.browse.order.len();
        let name = self.browse.files[i].name();
        let card = viewport.shrink2(vec2(
            (viewport.width() * 0.035).clamp(12., 32.),
            (viewport.height() * 0.035).clamp(10., 24.),
        ));
        let mut close = false;
        let mut step = 0isize;
        Area::new(Id::new("quick-look"))
            .order(Order::Middle)
            .fixed_pos(viewport.min)
            .interactable(true)
            .show(ctx, |ui| {
                ui.expand_to_include_rect(viewport);
                ui.set_clip_rect(viewport);
                let scrim = ui.interact(
                    viewport,
                    ui.id().with("quick-scrim"),
                    Sense::click_and_drag(),
                );
                let backdrop = Color32::from_rgba_unmultiplied(
                    pal.canvas_bg.r(),
                    pal.canvas_bg.g(),
                    pal.canvas_bg.b(),
                    224,
                );
                ui.painter().rect_filled(viewport, 0., backdrop);
                if scrim.clicked()
                    && scrim
                        .interact_pointer_pos()
                        .is_some_and(|pt| !card.contains(pt))
                {
                    close = true;
                }
                ui.painter().rect_filled(card, 8., pal.canvas_bg);
                ui.painter().rect_stroke(
                    card,
                    8.,
                    Stroke::new(1_f32, pal.border),
                    StrokeKind::Outside,
                );
                let inner = card.shrink(1.);
                ui.scope_builder(UiBuilder::new().max_rect(inner), |ui| {
                    ui.set_clip_rect(inner);
                    if self.tasks.sheet.active() {
                        ui.disable();
                    }
                    TopBottomPanel::top("quick-header")
                        .exact_height(36.)
                        .frame(
                            Frame::new()
                                .fill(pal.bar_bg)
                                .inner_margin(Margin::symmetric(12, 4)),
                        )
                        .show_inside(ui, |ui| {
                            ui.horizontal(|ui| {
                                ui.add(
                                    Label::new(RichText::new(&name).strong().size(13.)).truncate(),
                                )
                                .on_hover_text(&name);
                                ui.label(
                                    RichText::new(format!("{} / {}", pos + 1, total))
                                        .size(12.)
                                        .color(pal.text_secondary),
                                );
                                ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                                    if icon(ui, Icon::Close, false, l.close_quick()).clicked() {
                                        close = true;
                                    }
                                    if ui
                                        .add_enabled_ui(pos + 1 < total, |ui| {
                                            icon(ui, Icon::Next, false, l.next())
                                        })
                                        .inner
                                        .clicked()
                                    {
                                        step = 1;
                                    }
                                    if ui
                                        .add_enabled_ui(pos > 0, |ui| {
                                            icon(ui, Icon::Prev, false, l.previous())
                                        })
                                        .inner
                                        .clicked()
                                    {
                                        step = -1;
                                    }
                                });
                            });
                        });
                    self.render_single(ui, i, true);
                });
            });
        if close {
            self.close_quick_look();
        } else if step != 0 {
            self.step_quick_look(step);
        }
    }
    pub fn grid(&mut self, ctx: &Context, offset: Option<f32>) -> bool {
        let pal = Palette::get(ctx);
        let l = self.lang();
        CentralPanel::default()
            .frame(Frame::new().fill(pal.grid_bg).inner_margin(6))
            .show(ctx, |ui| {
                if self.browse.order.is_empty() {
                    self.plan(ctx, vec![], vec![]);
                    ui.centered_and_justified(|ui| {
                        ui.weak(if self.browse.files.is_empty() {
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
                self.decode
                    .textures
                    .reserve_grid(slots.min(self.browse.order.len()));
                let mut rows = vec![];
                let mut groups = vec![];
                let mut y = 0.;
                let mut start = 0;
                let mut target = None;
                let height = ui.available_height();
                let salt = (if strip { "strip" } else { "grid" }, &self.settings.last);
                let request = self.browse.scroll_to.take();
                let focus = self.browse.selection.focus.filter(|_| request.is_some());
                while start < self.browse.order.len() {
                    let mut end = self.browse.order.len();
                    if self.browse.filter.sort == Sort::Capture {
                        let day = self.browse.files[self.browse.order[start]].day();
                        end = start + 1;
                        while end < self.browse.order.len()
                            && day == self.browse.files[self.browse.order[end]].day()
                        {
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
                        if focus.is_some_and(|id| self.browse.order[a..b].contains(&id)) {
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
                if !self.quick.is_open() && self.grid_ignore_scroll {
                    let (has_wheel, smooth_sq) = ctx.input(|i| {
                        let wheel = i
                            .events
                            .iter()
                            .any(|e| matches!(e, Event::MouseWheel { .. }));
                        (wheel, i.smooth_scroll_delta.length_sq())
                    });
                    if has_wheel {
                        self.grid_ignore_scroll = false;
                        ctx.input_mut(|i| i.smooth_scroll_delta = i.raw_scroll_delta);
                    } else if smooth_sq < 1e-4 {
                        self.grid_ignore_scroll = false;
                    } else {
                        ctx.input_mut(|i| {
                            i.smooth_scroll_delta = Vec2::ZERO;
                            i.raw_scroll_delta = Vec2::ZERO;
                        });
                    }
                }
                let mut area = ScrollArea::vertical()
                    .auto_shrink([false, false])
                    .enable_scrolling(self.bench.is_none() && !self.quick.is_open())
                    .id_salt(salt);
                let mut minimap = None;
                if groups.len() > 1 {
                    let r = ui.available_rect_before_wrap();
                    let strip = Rect::from_min_max(pos2(r.max.x - 10., r.min.y), r.max);
                    if !self.quick.is_open() {
                        let resp =
                            ui.interact(strip, ui.id().with("dates"), Sense::click_and_drag());
                        if let Some(p) = resp.interact_pointer_pos() {
                            target = Some((p.y - strip.top()) / strip.height() * y - height * 0.5)
                        }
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
                            .flat_map(|&(_, s, e)| self.browse.order[s..e].iter().copied())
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
                            let i = self.browse.order[n];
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
        let id = self.browse.ids[i];
        let resp = ui.interact(r, ui.id().with(id), Sense::click());
        let p = &self.browse.files[i];
        let paint = ui.painter_at(r);
        let bg = if self.browse.selection.ids.contains(&i) {
            pal.card_selected
        } else if resp.hovered() {
            pal.card_hover
        } else {
            pal.card_bg
        };
        paint.rect_filled(r, 4., bg);
        if self.browse.selection.focus == Some(i) {
            paint.rect_stroke(r, 4., Stroke::new(1_f32, pal.accent), StrokeKind::Inside);
        }
        let mut image = r.shrink(6.);
        image.max.y -= 36.;
        if let Some(t) = self.decode.textures.get((id, THUMB)) {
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
            if self.browse.selection.ids.contains(&i) {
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
        if self.bench.is_some() || self.quick.is_open() {
            return;
        }
        if resp.double_clicked() && self.mode() == ViewMode::Grid {
            self.select(i, Modifiers::NONE);
            self.act(Action::Grid);
        } else if resp.clicked() {
            self.select(i, ui.input(|i| i.modifiers))
        }
        if resp.secondary_clicked() && !self.browse.selection.ids.contains(&i) {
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
