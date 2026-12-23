use super::*;
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Action {
    Rate(i8),
    Label(Option<usize>),
    Reject,
    Trash,
    TrashRejected,
    Undo,
    Open,
    SelectAll,
    Grid,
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
        ArrowUp => Move(-(cols as isize)),
        ArrowDown => Move(cols as isize),
        ArrowLeft => Move(-1),
        ArrowRight => Move(1),
        A => Label(Some(2)),
        X | Backspace | Delete => Reject,
        Minus => Label(None),
        G => Grid,
        C => Sidebar,
        Z => Zoom,
        Enter => Open,
        _ => return None,
    })
}
use eframe::egui::Key as KeyCode;
impl App {
    pub fn shortcuts(&mut self, ctx: &Context) {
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
                        let a = binding(*key, *modifiers, self.cols)
                            .or_else(|| binding((*physical_key)?, *modifiers, self.cols))?;
                        (!repeat || matches!(a, Move(_))).then_some(a)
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
        self.selection.click(&self.order, i, m.command, m.shift);
        self.zoom = 1.;
        self.pan = Vec2::ZERO;
        self.ctx.request_repaint()
    }
    pub fn act(&mut self, action: Action) {
        let mut targets: Vec<usize> = self
            .order
            .iter()
            .filter(|i| self.selection.ids.contains(i))
            .copied()
            .collect();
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
            Move(delta) => {
                if self.order.is_empty() {
                    return;
                }
                let pos = self
                    .selection
                    .focus
                    .and_then(|id| self.order.iter().position(|&x| x == id))
                    .map(|p| p.saturating_add_signed(delta).min(self.order.len() - 1))
                    .unwrap_or(0);
                self.select(self.order[pos], Modifiers::NONE);
                self.scroll_to = true
            }
            SelectAll => self.selection.all(&self.order),
            Sidebar => self.sidebar = !self.sidebar,
            Grid => {
                self.settings.compact = !self.settings.compact;
                self.scroll_to = true;
                self.save()
            }
            Zoom => {
                self.zoom = if self.zoom == 1. { 0. } else { 1. };
                self.pan = Vec2::ZERO
            }
            FilterRejected => self.filter.rejected ^= true,
            FilterRating(i) => self.filter.ratings[i] ^= true,
            FilterColor(i) => self.filter.labels[i] ^= true,
            Reject if !self.settings.persist_reject || self.read_only => {
                for i in targets {
                    self.files[i].rejected ^= true
                }
            }
            Rate(_) | Label(_) | Reject => {
                let lang = self.lang();
                let clear = targets.iter().all(|&i| match action {
                    Rate(r) => self.files[i].marks.rating == r,
                    Label(n) => color(&self.files[i].marks.label) == n,
                    _ => false,
                });
                for i in targets {
                    let p = &mut self.files[i];
                    let result = (|| {
                        let mut marks = xmp::read(&p.path, &Host)?;
                        match action {
                            Rate(r) => marks.rating = if clear { 0 } else { r },
                            Reject => marks.rating = if p.rejected { 0 } else { -1 },
                            Label(idx) => {
                                marks.label = idx
                                    .filter(|_| !clear)
                                    .map(|i| LABELS[i].to_string())
                                    .unwrap_or_default()
                            }
                            _ => unreachable!(),
                        }
                        let mut out = marks.clone();
                        if self.settings.label_set == LabelSet::Bridge {
                            if let Some(n) = color(&marks.label) {
                                out.label = BRIDGE[n].into()
                            }
                        }
                        xmp::write(&p.path, &out, &Host)?;
                        if matches!(action, Reject) || marks.rating == -1 || p.marks.rating == -1 {
                            p.rejected = marks.rating == -1
                        }
                        p.marks = marks;
                        Ok::<(), String>(())
                    })();
                    if let Err(e) = result {
                        self.status = format!("{} • {} • {e}", lang.failed(), p.name());
                        break;
                    }
                }
            }
            Open => {
                let paths = targets
                    .iter()
                    .map(|&i| self.files[i].path.clone())
                    .collect::<Vec<_>>();
                if let Err(e) = loupers_platform::open(&paths, self.settings.editor.as_deref()) {
                    self.status = e
                }
            }
            Trash | TrashRejected => {
                if action == TrashRejected {
                    targets = self
                        .files
                        .iter()
                        .enumerate()
                        .filter_map(|(i, p)| p.rejected.then_some(i))
                        .collect()
                }
                if targets.is_empty() {
                    return;
                }
                let paths = targets
                    .iter()
                    .flat_map(|&i| self.files[i].bundle())
                    .collect();
                match loupers_platform::trash(paths) {
                    Ok(b) => {
                        self.undo.push(b);
                        self.reload(&[]);
                        self.status = self.lang().trashed().into()
                    }
                    Err(e) => self.status = e,
                }
            }
            Undo => {
                if let Some(batch) = self.undo.last_mut() {
                    match batch.restore() {
                        Ok(()) => {
                            self.undo.pop();
                            self.reload(&[]);
                            self.status = self.lang().restored().into()
                        }
                        Err(e) => self.status = e,
                    }
                }
            }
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
    ] {
        assert_eq!(binding(k, m, 3), Some(a))
    }
}
