use super::*;

#[derive(Default, PartialEq, Clone, Copy)]
pub(super) enum Screen {
    #[default]
    Overview,
    Preview,
    Compare,
}

#[derive(Default, PartialEq, Clone, Copy)]
pub(super) enum Filter {
    #[default]
    All,
    New,
    Reviewed,
    Starred,
    Rejected,
}

impl Filter {
    fn label(self, l: Lang) -> &'static str {
        match self {
            Self::All => l.all_groups(),
            Self::New => l.unreviewed(),
            Self::Reviewed => l.reviewed(),
            Self::Starred => l.starred(),
            Self::Rejected => l.all_rejected(),
        }
    }
}

#[derive(Default)]
pub(super) struct Board {
    pub(super) screen: Screen,
    pub(super) filter: Filter,
    pub(super) advance: bool,
    kept: HashSet<usize>,
    // Consume watcher echoes only for rendered files just written in this review.
    rendered_writes: HashSet<usize>,
    pending: Option<usize>,
    columns: usize,
    row_height: f32,
    scrub: Option<(usize, f64)>,
    detail: Option<usize>,
    #[cfg(test)]
    column_buttons: [Option<Rect>; 6],
    offset: f32,
    reveal: bool,
    #[cfg(test)]
    test_card: Option<Rect>,
    #[cfg(test)]
    test_jump: Option<Rect>,
}

impl Review {
    pub(crate) fn burst(&self) -> bool {
        self.open && !self.manual
    }
    pub(crate) fn overview(&self) -> bool {
        self.burst() && self.board.screen == Screen::Overview
    }
    pub(crate) fn previewing(&self) -> bool {
        self.burst() && self.board.screen == Screen::Preview
    }
    pub(crate) fn scrub_detail(&self) -> Option<usize> {
        self.board.detail.filter(|_| self.overview())
    }
    pub(crate) fn burst_cols(&self) -> usize {
        if self.overview() {
            self.board.columns.max(1)
        } else if self.previewing() {
            1
        } else {
            2
        }
    }
    pub(crate) fn begin_keep(&mut self, focus: Option<usize>) {
        if self.burst() {
            self.board.pending = focus;
        }
    }
    pub(crate) fn record_write(&mut self, i: usize) {
        if self.burst() {
            self.board.rendered_writes.insert(i);
        }
    }
    pub(crate) fn take_write(&mut self, i: usize) -> bool {
        self.burst() && self.board.rendered_writes.remove(&i)
    }
    pub(crate) fn keeping(&self) -> bool {
        self.board.pending.is_some()
    }
}

impl App {
    fn cover(&self, index: usize) -> usize {
        let group = &self.review.groups[index];
        // Graph puts its seed first. Retain that order on ties.
        *group
            .iter()
            .min_by_key(|&&i| {
                let p = &self.browse.files[i];
                (
                    self.decode.failed.contains(&(self.browse.ids[i], THUMB)),
                    p.rejected,
                    !self.review.board.kept.contains(&i),
                    std::cmp::Reverse(p.marks.rating.max(0)),
                )
            })
            .unwrap()
    }

    fn progress(&self, index: usize) -> Filter {
        let group = &self.review.groups[index];
        if group.iter().all(|&i| self.browse.files[i].rejected) {
            Filter::Rejected
        } else if group.iter().any(|&i| {
            let p = &self.browse.files[i];
            self.review.board.kept.contains(&i)
                || p.rejected
                || p.marks.rating > 0
                || !p.marks.label.is_empty()
        }) {
            Filter::Reviewed
        } else {
            Filter::New
        }
    }

    fn matches_group(&self, k: usize) -> bool {
        match self.review.board.filter {
            Filter::All => true,
            Filter::Starred => self.review.groups[k]
                .iter()
                .any(|&i| self.browse.files[i].marks.rating > 0),
            Filter::Reviewed => self.progress(k) != Filter::New,
            filter => self.progress(k) == filter,
        }
    }

    fn focus_frame(&mut self, pos: usize) {
        let i = self.review.group()[pos];
        self.browse.selection.focus = Some(i);
        self.set_page(pos / 4);
        self.browse.selection.focus = Some(i);
        self.browse.selection.anchor = Some(i);
        if self.review.overview() {
            self.browse.selection.ids.insert(i);
        }
    }

    fn jump_group(&mut self, index: usize, focus: Option<usize>) {
        self.review.index = index;
        let group = self.review.group();
        let i = focus.unwrap_or_else(|| self.cover(index));
        let pos = group.iter().position(|&x| x == i).unwrap_or(0);
        self.focus_frame(pos);
        self.review.board.reveal = true;
    }

    pub(super) fn restore_group(&mut self, focus: Option<usize>) {
        let groups = &self.review.groups;
        if groups.is_empty() {
            self.review.board.screen = Screen::Overview;
            self.review.hover = None;
            self.ctx.request_repaint();
            return;
        }
        let target = focus.and_then(|i| groups.iter().position(|g| g.contains(&i)));
        // Group numbers can shift substantially when earlier groups split or vanish.
        let index = target
            .or_else(|| {
                let i = focus?;
                (0..groups.len()).min_by_key(|&k| groups[k].iter().map(|&j| j.abs_diff(i)).min())
            })
            .unwrap_or_else(|| self.review.index.min(groups.len() - 1));
        if !self.matches_group(index) {
            self.review.board.filter = Filter::All;
        }
        self.jump_group(index, target.and(focus));
    }

    pub(super) fn show_screen(&mut self, screen: Screen) {
        if self.review.group().is_empty() {
            return;
        }
        let pos = self
            .browse
            .selection
            .focus
            .and_then(|i| self.review.group().iter().position(|&j| j == i))
            .unwrap_or(0);
        self.review.board.scrub = None;
        self.review.board.detail = None;
        self.review.board.screen = screen;
        self.focus_frame(pos);
    }

    pub(super) fn step_burst(&mut self, delta: isize) {
        let n = self.review.groups.len();
        for d in 1..=n {
            let k =
                (self.review.index as isize + delta * d as isize).rem_euclid(n as isize) as usize;
            if self.matches_group(k) {
                self.jump_group(k, None);
                return;
            }
        }
        self.show_screen(Screen::Overview);
    }

    pub(crate) fn finish_keep(&mut self, success: bool) {
        let Some(i) = self.review.board.pending.take() else {
            return;
        };
        if !success
            || !self.review.burst()
            || !self.review.group().contains(&i)
            || !self
                .review
                .group()
                .iter()
                .all(|&j| self.browse.files[j].rejected == (j != i))
        {
            return;
        }
        let r = &mut self.review;
        for j in &r.groups[r.index] {
            r.board.kept.remove(j);
        }
        r.board.kept.insert(i);
        if r.board.advance {
            self.step_burst(1);
        }
    }

    fn frame_pos(&self) -> usize {
        self.review
            .group()
            .iter()
            .position(|&i| Some(i) == self.browse.selection.focus)
            .unwrap_or(0)
    }

    pub(crate) fn burst_action(&mut self, action: Action) -> bool {
        use Action::*;
        let overview = self.review.overview();
        match action {
            EscapeReview if overview => self.toggle_review(),
            EscapeReview | Grid if !overview => self.show_screen(Screen::Overview),
            QuickLook if self.review.previewing() => self.show_screen(Screen::Overview),
            QuickLook | Grid | Open
                if overview
                    && (self.review.group().is_empty()
                        || !self.matches_group(self.review.index)) => {}
            QuickLook if overview => self.show_screen(Screen::Preview),
            Grid | Open
                if !self.review.group().is_empty() && (overview || self.review.previewing()) =>
            {
                self.show_screen(Screen::Compare)
            }
            Move(delta) if overview => {
                let list = self.filtered_groups();
                if let Ok(pos) = list.binary_search(&self.review.index) {
                    self.jump_group(
                        list[pos.saturating_add_signed(delta).min(list.len() - 1)],
                        None,
                    );
                }
            }
            Move(delta) => {
                let pos = self
                    .frame_pos()
                    .saturating_add_signed(delta)
                    .min(self.review.group().len() - 1);
                self.focus_frame(pos);
            }
            Prev | Next | Review => return false,
            _ if overview || (self.review.previewing() && action == Keep) => {}
            _ => return false,
        }
        true
    }

    fn jump_input(&mut self, ui: &mut Ui, number: &mut usize, n: usize) -> bool {
        let jump = ui.add(
            DragValue::new(number)
                .range(1..=n)
                .update_while_editing(false),
        );
        #[cfg(test)]
        {
            self.review.board.test_jump = Some(jump.rect);
        }
        jump.changed()
    }

    pub(super) fn group_controls(&mut self, ui: &mut Ui) {
        let l = self.lang();
        let n = self.review.groups.len();
        if !self.review.overview() && icon(ui, Icon::Grid, false, l.overview()).clicked() {
            self.show_screen(Screen::Overview);
        }
        if n == 0 {
            return;
        }
        ui.strong(l.group());
        let mut number = self.review.index + 1;
        if self.jump_input(ui, &mut number, n) {
            if !self.matches_group(number - 1) {
                self.review.board.filter = Filter::All;
            }
            self.jump_group(number - 1, None);
        }
        ui.label(format!(
            "/ {n}  ·  {} {}",
            self.review.group().len(),
            l.photos()
        ));
    }

    pub(super) fn frame_jump(&mut self, ui: &mut Ui) {
        let n = self.review.group().len();
        let mut number = self.frame_pos() + 1;
        ui.label(self.lang().frame_number());
        if self.jump_input(ui, &mut number, n) {
            self.focus_frame(number - 1);
        }
        ui.label(format!("/ {n}"));
    }

    fn filtered_groups(&self) -> Vec<usize> {
        (0..self.review.groups.len())
            .filter(|&i| self.matches_group(i))
            .collect()
    }
}

impl Board {
    fn layout(&mut self, cols: usize, row: f32, height: f32, pos: usize, count: usize) {
        if self.reveal {
            let top = (pos / cols) as f32 * row;
            self.offset = self.offset.min(top).max(top + row - height);
            self.reveal = false;
        } else if self.columns > 0 && (self.columns != cols || self.row_height != row) {
            // Preserve a visible selection, or the middle row after scrolling away from it.
            let center = (pos / self.columns) as f32 * self.row_height + self.row_height * 0.5;
            let anchor = if (self.offset..self.offset + height).contains(&center) {
                pos
            } else {
                (((self.offset + height * 0.5) / self.row_height) as usize * self.columns)
                    .min(count - 1)
            };
            self.offset = (anchor / cols) as f32 * row + (row - height) * 0.5;
        }
        self.offset = self
            .offset
            .clamp(0., (count.div_ceil(cols) as f32 * row - height).max(0.));
        self.columns = cols;
        self.row_height = row;
    }

    fn update_scrub(&mut self, ctx: &Context, photo: Option<usize>) {
        self.detail = None;
        let Some(i) = photo else {
            self.scrub = None;
            return;
        };
        let now = ctx.input(|input| input.time);
        let start = self.scrub.filter(|&(p, _)| p == i).map_or(now, |(_, t)| t);
        self.scrub = Some((i, start));
        let remaining = 0.10 - (now - start);
        if remaining > 0. {
            ctx.request_repaint_after(std::time::Duration::from_secs_f64(remaining));
        } else {
            self.detail = Some(i);
        }
    }
}

fn scrub(x: f32, n: usize) -> usize {
    ((x.clamp(0., 1.) * n as f32) as usize).min(n - 1)
}

impl App {
    pub(super) fn draw_overview(&mut self, ctx: &Context) {
        let l = self.lang();
        TopBottomPanel::bottom("burst-filter").show(ctx, |ui| {
            if self.tasks.sheet.active() {
                ui.disable();
            }
            ui.horizontal_wrapped(|ui| {
                for f in [
                    Filter::All,
                    Filter::New,
                    Filter::Reviewed,
                    Filter::Starred,
                    Filter::Rejected,
                ] {
                    if ui
                        .selectable_value(&mut self.review.board.filter, f, f.label(l))
                        .changed()
                    {
                        self.review.board.reveal = true;
                    }
                }
                ui.separator();
                ui.label(l.burst_columns());
                ui.scope(|ui| {
                    ui.spacing_mut().item_spacing.x = 2.;
                    for n in 0..=5 {
                        let label = if n == 0 {
                            l.auto_columns().to_owned()
                        } else {
                            n.to_string()
                        };
                        let button = ui.add(
                            Button::new(label)
                                .min_size(vec2(24., 24.))
                                .selected(self.settings.burst_columns == n),
                        );
                        #[cfg(test)]
                        {
                            self.review.board.column_buttons[n] = Some(button.rect);
                        }
                        if button.clicked() {
                            self.settings.burst_columns = n;
                            self.save();
                        }
                    }
                });
            });
            ui.weak(l.burst_help());
        });
        let list = self.filtered_groups();
        let mut visible = vec![];
        let mut near = vec![];
        let mut hovered = None;
        CentralPanel::default().show(ctx, |ui| {
            if self.tasks.sheet.active() {
                ui.disable();
            }
            if list.is_empty() {
                ui.centered_and_justified(|ui| {
                    ui.label(if self.review.groups.is_empty() {
                        l.no_groups()
                    } else {
                        l.empty_filter()
                    })
                });
                return;
            }
            let pos = list.binary_search(&self.review.index).unwrap_or_else(|p| {
                let p = p.min(list.len() - 1);
                self.jump_group(list[p], None);
                p
            });
            let width = ui.available_width() - 16.;
            let cols = match self.settings.burst_columns {
                n @ 1..=5 => n,
                _ => ((width / 220.).floor() as usize).clamp(1, 5),
            };
            let height = ui.available_height();
            // Allow a 3:2 frame plus the card margins and two metadata lines.
            let row_height = ((width / cols as f32 - 24.) * (2. / 3.) + 67.)
                .round()
                .clamp(140., height.max(140.));
            let board = &mut self.review.board;
            board.layout(cols, row_height, height, pos, list.len());
            let rows = list.len().div_ceil(cols);
            let result = ScrollArea::vertical()
                .id_salt("burst-board")
                .vertical_scroll_offset(board.offset)
                .show_viewport(ui, |ui, viewport| {
                    let origin = ui.min_rect().min;
                    let width = ui.available_width() / cols as f32;
                    // Painted cards do not allocate layout space. Give wheel hit testing
                    // the full content width as well as the virtual row height.
                    ui.set_min_size(vec2(ui.available_width(), rows as f32 * row_height));
                    let start = (viewport.min.y / row_height).floor() as usize;
                    let end = ((viewport.max.y / row_height).ceil() as usize).min(rows);
                    let range = start.saturating_sub(1) * cols..((end + 1) * cols).min(list.len());
                    self.decode.textures.reserve_grid(range.len() + 3);
                    for slot in range {
                        let k = list[slot];
                        let row = slot / cols;
                        if !(start..end).contains(&row) {
                            near.push(self.cover(k));
                            continue;
                        }
                        let r = Rect::from_min_size(
                            origin + vec2((slot % cols) as f32 * width, row as f32 * row_height),
                            vec2(width, row_height),
                        )
                        .shrink(5.);
                        if let Some(photo) = self.group_card(ui, k, r, &mut visible, &mut near) {
                            if cols <= 3 && r.width() * ctx.pixels_per_point() > 256. {
                                hovered = Some(photo);
                            }
                        }
                    }
                });
            self.review.board.offset = result.state.offset.y;
        });
        self.review.board.update_scrub(ctx, hovered);
        self.plan(ctx, visible, near);
    }

    fn group_card(
        &mut self,
        ui: &mut Ui,
        k: usize,
        r: Rect,
        visible: &mut Vec<usize>,
        near: &mut Vec<usize>,
    ) -> Option<usize> {
        let pal = Palette::get(ui.ctx());
        let l = self.lang();
        #[cfg(test)]
        if self.review.index == k {
            self.review.board.test_card = Some(r);
        }
        let response = ui.interact(r, ui.id().with(("burst", k)), Sense::click());
        let cover = self.cover(k);
        let group = &self.review.groups[k];
        let n = group.len();
        let mut image = r.shrink(7.);
        image.max.y -= 43.;
        let position = response
            .hover_pos()
            .filter(|p| image.contains(*p))
            .map(|p| scrub((p.x - image.left()) / image.width(), n));
        let photo = position.map_or(cover, |pos| group[pos]);
        visible.push(cover);
        if let Some(pos) = position {
            if photo != cover {
                visible.push(photo);
            }
            for &j in &group[pos.saturating_sub(1)..(pos + 2).min(n)] {
                if j != cover && j != photo {
                    near.push(j);
                }
            }
        }
        let paint = ui.painter_at(r);
        paint.rect_filled(
            r,
            5.,
            if response.hovered() {
                pal.card_hover
            } else {
                pal.card_bg
            },
        );
        if self.review.index == k {
            paint.rect_stroke(r, 5., Stroke::new(2_f32, pal.accent), StrokeKind::Inside);
        }
        paint.rect_filled(image, 3., pal.canvas_bg);
        if let Some(t) = self
            .decode
            .textures
            .get((self.browse.ids[photo], PREVIEW))
            .or_else(|| {
                self.decode
                    .textures
                    .get((self.browse.ids[photo], DecodeTier::Preview1024))
            })
            .or_else(|| self.decode.textures.get((self.browse.ids[photo], THUMB)))
            .or_else(|| self.decode.textures.get((self.browse.ids[cover], THUMB)))
        {
            views::draw(&paint, image, t);
        }
        let badge = position.map_or_else(|| format!("× {n}"), |pos| format!("{} / {n}", pos + 1));
        let galley = paint.layout_no_wrap(badge, FontId::proportional(12.), pal.badge_fg);
        let tag = Rect::from_min_size(
            image.right_top() + vec2(-galley.size().x - 17., 6.),
            galley.size() + vec2(10., 6.),
        );
        paint.rect_filled(tag, 4., pal.badge_bg);
        paint.galley(tag.min + vec2(5., 3.), galley, pal.badge_fg);
        let status = self.progress(k);
        let y = image.bottom() + 14.;
        paint.text(
            pos2(image.left(), y),
            Align2::LEFT_CENTER,
            format!("#{}", k + 1),
            FontId::proportional(14.),
            pal.text_primary,
        );
        paint.text(
            pos2(image.right(), y),
            Align2::RIGHT_CENTER,
            status.label(l),
            FontId::proportional(13.),
            match status {
                Filter::Rejected => pal.status_error,
                Filter::Reviewed => pal.accent,
                _ => pal.text_secondary,
            },
        );
        let p = &self.browse.files[photo];
        paint.text(
            pos2(image.left(), y + 19.),
            Align2::LEFT_CENTER,
            if p.info.date.is_empty() {
                l.undated()
            } else {
                &p.info.date
            },
            FontId::proportional(12.),
            pal.text_secondary,
        );
        if p.marks.rating > 0 {
            icons::star(&paint, pos2(image.right() - 8., y + 19.), 6., pal.rating);
        }
        if response.clicked() || response.double_clicked() {
            self.jump_group(k, Some(cover));
            // A pointer click may be on a partially visible row. Leave it exactly there.
            self.review.board.reveal = false;
            if response.double_clicked() {
                self.show_screen(Screen::Compare);
            }
        }
        position.map(|_| photo)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use eframe::egui::Key as K;

    fn fixture(count: usize) -> (tempfile::TempDir, App) {
        let tmp = tempfile::tempdir().unwrap();
        let jpeg = loupers_media::fixtures::jpeg(7, 1);
        for i in 0..count {
            fs::write(tmp.path().join(format!("{i}.jpg")), &jpeg).unwrap();
        }
        let app = App::create(
            Context::default(),
            Settings {
                last: tmp.path().into(),
                language: LangSetting::En,
                ..Default::default()
            },
            Pool::new(1, || {}),
            Arc::default(),
            true,
            None,
            false,
            FontDefinitions::default(),
        );
        (tmp, app)
    }

    fn render(a: &mut App, events: Vec<Event>) {
        let ctx = a.ctx.clone();
        let _ = ctx.run(
            RawInput {
                screen_rect: Some(Rect::from_min_size(Pos2::ZERO, vec2(1040., 760.))),
                events,
                ..Default::default()
            },
            |ctx| {
                a.shortcuts(ctx);
                a.drain(ctx);
                a.overlay(ctx);
            },
        );
    }

    fn key(a: &mut App, key: K) {
        render(
            a,
            [true, false]
                .map(|pressed| Event::Key {
                    key,
                    physical_key: None,
                    pressed,
                    repeat: false,
                    modifiers: Modifiers::NONE,
                })
                .to_vec(),
        );
    }

    fn click(a: &mut App, pos: Pos2) {
        render(a, vec![Event::PointerMoved(pos)]);
        for pressed in [true, false] {
            render(
                a,
                vec![Event::PointerButton {
                    pos,
                    button: PointerButton::Primary,
                    pressed,
                    modifiers: Modifiers::NONE,
                }],
            );
        }
    }

    fn number(a: &mut App, n: usize) {
        let pos = a.review.board.test_jump.unwrap().center();
        click(a, pos);
        render(a, vec![Event::Text(n.to_string())]);
        key(a, K::Enter);
        render(a, vec![]);
    }

    #[test]
    fn direct_number_entry_and_double_click() {
        let (_tmp, mut a) = fixture(8);
        let mut graph = Graph::new(8);
        graph.link(0, 1, 0.8);
        for i in 3..8 {
            graph.link(2, i, 0.8);
        }
        a.review.graph = Some(graph);
        a.regroup(75);
        render(&mut a, vec![]);
        number(&mut a, 2);
        assert!(a.review.overview());
        assert_eq!(a.review.index, 1);
        let pt = a.review.board.test_card.unwrap().center();
        click(&mut a, pt);
        click(&mut a, pt);
        render(&mut a, vec![]);
        assert_eq!(a.tiles(), [2, 3, 4, 5]);
        number(&mut a, 6);
        assert_eq!(a.browse.selection.focus, Some(7));
        assert_eq!(a.tiles(), [6, 7]);
        a.regroup(90);
        assert!(a.review.overview());
        key(&mut a, K::Enter);
        assert!(a.tiles().is_empty());
        a.regroup(75);
        assert_eq!(a.browse.selection.focus, Some(7));
    }

    #[test]
    fn column_controls_resize_cards_and_refine_only_the_hovered_frame() {
        let (_tmp, mut a) = fixture(1);
        a.settings.columns = 2;
        a.browse.files.resize(200, a.browse.files[0].clone());
        a.browse.ids = (1..=200).collect();
        let mut graph = Graph::new(200);
        for i in (0..200).step_by(2) {
            graph.link(i, i + 1, 1.);
        }
        a.review.graph = Some(graph);
        a.regroup(75);
        render(&mut a, vec![]);
        a.jump_group(60, None);
        render(&mut a, vec![]);
        let mut previous = Vec2::ZERO;
        for n in (1..=5).rev() {
            let point = a.review.board.column_buttons[n].unwrap().center();
            click(&mut a, point);
            a.review.board.test_card = None;
            render(&mut a, vec![]);
            assert_eq!(a.settings.burst_columns, n);
            assert_eq!(a.review.burst_cols(), n);
            assert_eq!(a.settings.columns, 2);
            let card = a.review.board.test_card.unwrap();
            assert!(card.width() > previous.x && card.height() > previous.y);
            assert!(card.center().y > 0. && card.center().y < 760.);
            previous = card.size();
            let target = pos2(card.right() - 20., card.center().y);
            render(&mut a, vec![Event::PointerMoved(target)]);
            assert_eq!(a.review.scrub_detail(), None);
            for _ in 0..10 {
                render(&mut a, vec![]);
            }
            assert_eq!(a.review.scrub_detail(), (n <= 3).then_some(121));
            assert!(a.decode.pending.iter().all(|k| k.1 != FULL));
            assert_eq!(a.browse.selection.focus, Some(120));
        }
        let deadline = Instant::now() + std::time::Duration::from_secs(3);
        while !a
            .decode
            .textures
            .has((a.browse.ids[121], DecodeTier::Preview1024))
        {
            assert!(
                Instant::now() < deadline,
                "pending {:?}, failed {:?}, hover {:?}, thumb {}",
                a.decode.pending,
                a.decode.failed,
                a.review.scrub_detail(),
                a.decode.textures.has((a.browse.ids[121], THUMB))
            );
            render(&mut a, vec![]);
        }
        render(&mut a, vec![Event::PointerGone]);
        assert_eq!(a.review.scrub_detail(), None);
        let saved: Settings =
            serde_json::from_slice(&serde_json::to_vec(&a.settings).unwrap()).unwrap();
        assert_eq!(saved.burst_columns, 1);
        let old: Settings = serde_json::from_str(r#"{"columns":3}"#).unwrap();
        assert_eq!(old.burst_columns, 0);
        let point = a.review.board.column_buttons[0].unwrap().center();
        click(&mut a, point);
        assert_eq!(a.review.burst_cols(), 4);
    }

    #[test]
    fn wheel_scrolls_over_cards_without_moving_focus() {
        let (_tmp, mut a) = fixture(1);
        a.browse.files.resize(200, a.browse.files[0].clone());
        a.browse.ids = (1..=200).collect();
        let mut graph = Graph::new(200);
        for i in (0..200).step_by(2) {
            graph.link(i, i + 1, 1.);
        }
        a.review.graph = Some(graph);
        a.regroup(75);
        render(&mut a, vec![]);
        let focus = a.browse.selection.focus;
        for (x, unit) in [(100., MouseWheelUnit::Line), (900., MouseWheelUnit::Point)] {
            render(&mut a, vec![Event::PointerMoved(pos2(x, 280.))]);
            let before = a.review.board.offset;
            render(
                &mut a,
                vec![Event::MouseWheel {
                    unit,
                    delta: vec2(0., -6.),
                    modifiers: Modifiers::NONE,
                }],
            );
            assert!(
                a.review.board.offset > before,
                "wheel over x={x} did not scroll"
            );
            assert_eq!(a.browse.selection.focus, focus);
            assert!(a.decode.pending.iter().all(|k| k.1 == THUMB));
        }
    }

    #[test]
    fn thousand_groups_keyboard_scrub_keep_and_regroup() {
        let (_tmp, mut a) = fixture(1);
        a.browse.files.resize(6000, a.browse.files[0].clone());
        a.browse.ids = (1..=6000).collect();
        let mut graph = Graph::new(6000);
        for seed in (0..6000).step_by(6) {
            for j in 1..6 {
                graph.link(seed, seed + j, if j == 5 { 0.8 } else { 0.95 });
            }
        }
        a.review.graph = Some(graph);
        a.regroup(75);
        render(&mut a, vec![]);
        assert_eq!(a.review.groups.len(), 1000);
        number(&mut a, 901);
        assert_eq!(a.review.index, 900);
        render(&mut a, vec![]);
        assert!(a.review.board.offset > 40000.);
        assert!(a.decode.pending.len() < 40 && a.decode.pending.iter().all(|k| k.1 == THUMB));
        let offset = a.review.board.offset;
        let focus = a.browse.selection.focus;
        let card = a.review.board.test_card.unwrap();
        let pt = pos2(card.right() - 16., card.center().y);
        render(&mut a, vec![Event::PointerMoved(pt)]);
        assert!(
            a.decode.pending.contains(&(a.browse.ids[5405], THUMB))
                || a.decode.textures.has((a.browse.ids[5405], THUMB))
        );
        assert_eq!(a.browse.selection.focus, focus);
        assert_eq!(a.cover(900), 5400);
        assert!(a.decode.pending.iter().all(|k| k.1 == THUMB));
        render(&mut a, vec![Event::PointerGone]);
        key(&mut a, K::ArrowRight);
        assert_eq!(a.review.index, 901);
        key(&mut a, K::ArrowLeft);
        key(&mut a, K::Space);
        assert_eq!(a.tiles(), [5400]);
        key(&mut a, K::Escape);
        key(&mut a, K::Enter);
        for _ in 0..5 {
            key(&mut a, K::ArrowRight);
        }
        assert_eq!(a.tiles(), [5404, 5405]);
        key(&mut a, K::K);
        key(&mut a, K::Escape);
        assert!(a.review.overview());
        assert_eq!(a.review.board.offset, offset);
        assert_eq!(a.browse.selection.focus, Some(5405));
        assert_eq!(a.cover(900), 5405);
        assert!(a.browse.files[5400..5405].iter().all(|p| p.rejected));
        assert!(a.progress(900) == Filter::Reviewed);
        assert!(a.decode.textures.peak <= textures::CAP);
        key(&mut a, K::G);
        assert_eq!(a.tiles(), [5404, 5405]);
        key(&mut a, K::CloseBracket);
        assert_eq!(a.review.index, 901);
        key(&mut a, K::OpenBracket);
        key(&mut a, K::G);
        a.regroup(65);
        assert_eq!(a.browse.selection.focus, Some(5405));
        a.regroup(90);
        // Frames 5404 and 5406 are equally near. Prefer the earlier group.
        assert_eq!(a.review.index, 900);
        assert_eq!(a.browse.selection.focus, Some(5400));
        assert!(a.progress(900) == Filter::Rejected);
        a.review.board.filter = Filter::Rejected;
        assert_eq!(a.filtered_groups(), [900]);
    }

    #[test]
    fn covers_filters_and_advance() {
        let (_tmp, mut a) = fixture(6);
        let mut graph = Graph::new(6);
        graph.link(1, 0, 1.);
        graph.link(1, 2, 1.);
        graph.link(3, 4, 1.);
        graph.link(3, 5, 1.);
        graph.link(1, 3, 0.6);
        a.review.graph = Some(graph);
        a.regroup(75);
        assert_eq!(a.cover(0), 1);
        a.browse.files[0].marks.rating = 5;
        assert_eq!(a.cover(0), 0);
        a.decode.failed.insert((a.browse.ids[0], THUMB));
        assert_eq!(a.cover(0), 1);
        a.decode.failed.clear();
        a.review.board.filter = Filter::Starred;
        assert_eq!(a.filtered_groups(), [0]);
        a.review.board.filter = Filter::New;
        assert_eq!(a.filtered_groups(), [1]);
        a.review.board.filter = Filter::All;
        a.jump_group(0, Some(2));
        a.act(Action::Open);
        a.review.board.advance = true;
        a.act(Action::Keep);
        assert_eq!(a.review.index, 1);
        a.browse.files[0].rejected = false;
        assert_eq!(a.cover(0), 2);
        a.regroup(50);
        assert_eq!(a.browse.selection.focus, Some(3));
        a.regroup(75);
        assert_eq!(a.review.index, 1);
    }

    #[test]
    fn persisted_keep_waits_for_success_and_reports_partial_failure() {
        let (_tmp, mut a) = fixture(6);
        let mut graph = Graph::new(6);
        for j in 1..4 {
            graph.link(0, j, 1.);
        }
        graph.link(4, 5, 1.);
        a.review.graph = Some(graph);
        a.regroup(75);
        a.act(Action::Open);
        a.review.board.advance = true;
        a.settings.persist_reject = true;
        let original = a.browse.files[2].path.clone();
        a.browse.files[2].path.set_file_name("missing.jpg");
        for retry in [false, true] {
            a.act(Action::Keep);
            assert!(a.tasks.sheet.has_job());
            assert_eq!(a.review.index, 0);
            let ctx = a.ctx.clone();
            let deadline = Instant::now() + std::time::Duration::from_secs(5);
            while a.tasks.sheet.has_job() {
                assert!(Instant::now() < deadline);
                let _ = ctx.run(Default::default(), |ctx| {
                    a.poll_active_job(ctx);
                });
                std::thread::yield_now();
            }
            assert!(!a.review.keeping());
            assert!(a.browse.files[1].rejected && a.browse.files[3].rejected);
            assert_eq!(a.browse.files[2].rejected, retry);
            assert_eq!(a.review.index, usize::from(retry));
            if !retry {
                assert!(a.status.contains(a.lang().failed_count()), "{}", a.status);
                assert!(a.review.board.kept.is_empty());
                a.browse.files[2].path = original.clone();
            }
        }
        let changes: Vec<_> = a.browse.files[1..4]
            .iter()
            .map(|p| p.path.clone())
            .collect();
        a.apply_scan(scan(_tmp.path()).unwrap(), &changes);
        assert!(a.review.burst());
        assert_eq!(a.review.index, 1);
    }
}
