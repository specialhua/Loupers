use super::*;
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Action {
    Review,
    Keep,
    Prev,
    Next,
    EscapeReview,
    Rate(i8),
    Label(Option<usize>),
    Reject,
    Trash,
    TrashRejected,
    Undo,
    Open,
    SelectAll,
    Grid,
    QuickLook,
    Sidebar,
    Zoom,
    Move(isize),
    FilterRating(usize),
    FilterColor(usize),
    FilterRejected,
}
use Action::*;
fn binding(k: KeyCode, m: Modifiers, cols: usize) -> Option<Action> {
    use KeyCode::*;
    let num = [Num1, Num2, Num3, Num4, Num5, Num6, Num7, Num8, Num9, Num0]
        .iter()
        .position(|&key| key == k);
    if m.command {
        return match k {
            A => Some(SelectAll),
            Z => Some(Undo),
            Backspace | Delete => Some(Trash),
            Num0 => Some(Rate(0)),
            _ => None,
        };
    }
    if let Some(n) = num {
        return Some(match (m.alt, n < 5) {
            (true, true) => FilterRating(n),
            (true, false) => FilterColor(n - 5),
            (false, true) => Rate(n as i8 + 1),
            _ => Label(Some(n - 5)),
        });
    }
    if m.alt {
        return (k == X).then_some(FilterRejected);
    }
    Some(match k {
        R => Review,
        K => Keep,
        OpenBracket => Prev,
        CloseBracket => Next,
        Escape => EscapeReview,
        ArrowUp => Move(-(cols as isize)),
        ArrowDown => Move(cols as isize),
        ArrowLeft => Move(-1),
        ArrowRight => Move(1),
        A => Label(Some(2)),
        X | Backspace | Delete => Reject,
        Minus => Label(None),
        G => Grid,
        Space if !m.shift && !m.ctrl => QuickLook,
        C => Sidebar,
        Z => Zoom,
        Enter => Open,
        _ => return None,
    })
}
use eframe::egui::Key as KeyCode;
impl App {
    pub fn shortcuts(&mut self, ctx: &Context) {
        if self.tasks.sheet.active()
            || ctx.wants_keyboard_input()
            || ctx.memory(|m| m.any_popup_open())
        {
            return;
        }
        let cols = if self.review.burst() {
            self.review.burst_cols()
        } else if self.quick.is_open() {
            0
        } else {
            self.cols
        };
        let list = ctx.input(|i| {
            i.events
                .iter()
                .filter_map(|e| {
                    if let Event::Key {
                        key,
                        physical_key,
                        modifiers,
                        pressed: true,
                        repeat,
                        ..
                    } = e
                    {
                        let a = binding(*key, *modifiers, cols)
                            .or_else(|| binding((*physical_key)?, *modifiers, cols))?;
                        (!repeat || matches!(a, Move(d) if d != 0)).then_some(a)
                    } else {
                        None
                    }
                })
                .collect::<Vec<_>>()
        });
        for a in list {
            self.act(a)
        }
    }
    pub fn select(&mut self, i: usize, m: Modifiers) {
        self.review.hover = None;
        self.browse
            .selection
            .click(&self.browse.order, i, m.command, m.shift);
        self.zoom = 1.;
        self.pan = Vec2::ZERO;
        self.ctx.request_repaint()
    }
    pub fn act(&mut self, action: Action) {
        if self.tasks.sheet.has_job() {
            return;
        }
        if let Some(photo) = self.quick.photo {
            match action {
                QuickLook | EscapeReview => {
                    self.close_quick_look();
                    return;
                }
                Move(delta) if delta == -1 || delta == 1 => {
                    self.step_quick_look(delta);
                    return;
                }
                Zoom => {
                    self.quick.zoom = if self.quick.zoom == 1. { 0. } else { 1. };
                    self.quick.pan = Vec2::ZERO;
                    self.quick.ignore_scroll = true;
                    self.ctx.request_repaint();
                    return;
                }
                Rate(_) | Label(_) | Reject => {
                    self.apply_action(action, vec![photo]);
                    return;
                }
                _ => return,
            }
        }
        if self.review.burst() && self.burst_action(action) {
            return;
        }
        if action == QuickLook {
            if self.mode() == ViewMode::Grid {
                self.open_quick_look();
            }
            return;
        }
        if self.review.open
            && !matches!(
                action,
                Rate(_) | Label(_) | Reject | Zoom | Review | Prev | Next | Keep | EscapeReview
            )
        {
            return;
        }
        match action {
            Review => return self.toggle_review(),
            EscapeReview if self.review.open => return self.toggle_review(),
            Prev | Next if self.review.open => {
                return self.group_step(if action == Prev { -1 } else { 1 })
            }
            Keep if self.review.open => {
                let focus = self.browse.selection.focus;
                if !focus.is_some_and(|i| self.review.group().contains(&i)) {
                    return;
                }
                let targets = self
                    .review
                    .group()
                    .iter()
                    .copied()
                    .filter(|&i| self.browse.files[i].rejected == (Some(i) == focus))
                    .collect();
                self.review.begin_keep(focus);
                self.apply_action(Reject, targets);
                if !self.tasks.sheet.has_job() {
                    self.finish_keep(true);
                }
                return;
            }
            Keep | Prev | Next | EscapeReview => return,
            _ => {}
        }
        if action == Zoom && self.mode() == ViewMode::Grid {
            return;
        }
        let hover = self.review.hover.filter(|i| self.tiles().contains(i));
        let tile = hover.or_else(|| {
            self.review
                .open
                .then_some(self.browse.selection.focus)
                .flatten()
        });
        if action == Zoom && !self.tiles().is_empty() {
            if let Some(i) = tile.or(self.browse.selection.focus) {
                self.review.zoom(i)
            }
            return;
        }
        let targets: Vec<usize> = self
            .browse
            .order
            .iter()
            .filter(|i| self.browse.selection.ids.contains(i))
            .copied()
            .collect();
        let targets = if matches!(action, Rate(_) | Label(_) | Reject) {
            tile.map(|i| vec![i]).unwrap_or(targets)
        } else {
            targets
        };
        self.apply_action(action, targets)
    }
    fn apply_action(&mut self, action: Action, mut targets: Vec<usize>) {
        if self.read_only
            && matches!(
                action,
                Trash | Undo | TrashRejected | Rate(_) | Label(_) | Open
            )
        {
            self.status = self.lang().readonly().into();
            return;
        }
        match action {
            Keep | Prev | Next | Review | EscapeReview | QuickLook => unreachable!(),
            Move(delta) => {
                if self.browse.order.is_empty() {
                    return;
                }
                let pos = self
                    .browse
                    .selection
                    .focus
                    .and_then(|id| self.browse.order.iter().position(|&x| x == id))
                    .map(|p| {
                        p.saturating_add_signed(delta)
                            .min(self.browse.order.len() - 1)
                    })
                    .unwrap_or(0);
                self.select(self.browse.order[pos], Modifiers::NONE);
                self.browse.scroll_to = Some(ScrollTo::Reveal)
            }
            SelectAll => self.browse.selection.all(&self.browse.order),
            Sidebar => self.sidebar = !self.sidebar,
            Grid => {
                self.close_quick_look();
                self.settings.compact = !self.settings.compact;
                self.review.hover = None;
                if self.mode() == ViewMode::Grid {
                    self.decode.textures.release_full(&[]);
                    self.decode.debounce.retain(&[]);
                }
                self.ctx.request_repaint();
                self.browse.scroll_to = Some(ScrollTo::Center);
                self.save()
            }
            Zoom => {
                self.zoom = if self.zoom == 1. { 0. } else { 1. };
                self.pan = Vec2::ZERO
            }
            FilterRejected => self.browse.filter.rejected ^= true,
            FilterRating(i) => self.browse.filter.ratings[i] ^= true,
            FilterColor(i) => self.browse.filter.labels[i] ^= true,
            Reject if !self.settings.persist_reject || self.read_only => {
                for i in targets {
                    self.browse.files[i].rejected ^= true
                }
            }
            Rate(_) | Label(_) | Reject => {
                if targets.is_empty() {
                    return;
                }
                let lang = self.lang();
                let clear = targets.iter().all(|&i| match action {
                    Rate(r) => self.browse.files[i].marks.rating == r,
                    Label(n) => color(&self.browse.files[i].marks.label) == n,
                    _ => false,
                });
                let op = match action {
                    Rate(r) => sheet::XmpOp::Rate(if clear { 0 } else { r }),
                    Reject => sheet::XmpOp::Reject,
                    Label(idx) => sheet::XmpOp::Label(
                        idx.filter(|_| !clear)
                            .map(|i| LABELS[i].to_string())
                            .unwrap_or_default(),
                    ),
                    _ => unreachable!(),
                };
                let items: Vec<_> = targets
                    .iter()
                    .map(|&i| sheet::XmpItem {
                        index: i,
                        path: self.browse.files[i].path.clone(),
                        rejected: self.browse.files[i].rejected,
                        prev_rating: self.browse.files[i].marks.rating,
                    })
                    .collect();
                if items.len() == 1 && !self.review.keeping() {
                    let i = targets[0];
                    match sheet::write_photo_xmp(&items[0], &op, self.settings.label_set) {
                        Ok(entry) => {
                            let seq = self.browse.lib.next_xmp_seq();
                            self.tasks.photo_write_seq.insert(entry.path, seq);
                            let p = &mut self.browse.files[i];
                            if !p.raw {
                                self.review.record_write(i);
                            }
                            p.marks = entry.marks;
                            p.rejected = entry.rejected;
                            if let Some(size) = entry.size {
                                p.size = size;
                            }
                            if let Some(modified) = entry.modified {
                                p.modified = Some(modified);
                            }
                        }
                        Err(e) => {
                            self.status = format!(
                                "{} • {} • {e}",
                                lang.failed(),
                                self.browse.files[i].name()
                            );
                        }
                    }
                } else {
                    self.start_batch_xmp(items, op);
                    return;
                }
            }
            Open => {
                let paths = targets
                    .iter()
                    .map(|&i| self.browse.files[i].path.clone())
                    .collect::<Vec<_>>();
                if let Err(e) = loupers_platform::open(&paths, self.settings.editor.as_deref()) {
                    self.status = e
                }
            }
            Trash | TrashRejected => {
                if action == TrashRejected {
                    targets = self
                        .browse
                        .files
                        .iter()
                        .enumerate()
                        .filter_map(|(i, p)| p.rejected.then_some(i))
                        .collect()
                }
                if targets.is_empty() {
                    return;
                }
                let files = targets
                    .into_iter()
                    .map(|i| self.browse.files[i].clone())
                    .collect();
                self.start_trash(files, None);
            }
            Undo => {
                if let Some(batch) = self.tasks.undo.pop() {
                    self.start_trash(vec![], Some(batch))
                }
            }
        }
        if matches!(action, FilterRejected | FilterRating(_) | FilterColor(_)) {
            self.browse.scroll_to = Some(ScrollTo::Center);
        }
        self.reorder();
        self.ctx.request_repaint()
    }
}
#[test]
fn shortcuts() {
    let plain = Modifiers::NONE;
    let command = Modifiers::COMMAND;
    let opt = Modifiers::ALT;
    for (i, k) in [
        KeyCode::Num1,
        KeyCode::Num2,
        KeyCode::Num3,
        KeyCode::Num4,
        KeyCode::Num5,
        KeyCode::Num6,
        KeyCode::Num7,
        KeyCode::Num8,
        KeyCode::Num9,
        KeyCode::Num0,
    ]
    .into_iter()
    .enumerate()
    {
        assert_eq!(
            binding(k, plain, 4),
            Some(if i < 5 {
                Rate(i as i8 + 1)
            } else {
                Label(Some(i - 5))
            })
        );
        assert_eq!(
            binding(k, opt, 4),
            Some(if i < 5 {
                FilterRating(i)
            } else {
                FilterColor(i - 5)
            })
        )
    }
    for (k, m, a) in [
        (KeyCode::A, plain, Label(Some(2))),
        (KeyCode::X, plain, Reject),
        (KeyCode::X, opt, FilterRejected),
        (KeyCode::Backspace, command, Trash),
        (KeyCode::Z, command, Undo),
        (KeyCode::Num0, command, Rate(0)),
        (KeyCode::A, command, SelectAll),
        (KeyCode::Space, plain, QuickLook),
    ] {
        assert_eq!(binding(k, m, 3), Some(a))
    }
    assert_eq!(binding(KeyCode::Space, command, 3), None);
    assert_eq!(binding(KeyCode::Space, opt, 3), None);
    assert_eq!(binding(KeyCode::Space, Modifiers::SHIFT, 3), None);
}
