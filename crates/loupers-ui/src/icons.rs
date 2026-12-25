use super::*;

#[derive(Clone, Copy)]
pub enum Icon {
    Grid,
    Down,
    Sidebar,
    Sort,
    Filter,
    Compare,
    Zoom,
    Info,
    Stats,
    Prev,
    Next,
    Close,
    Add,
    Remove,
    More,
    Settings,
    Editor,
    Copy,
    Rename,
    Sync,
    Refresh,
}

pub fn button(ui: &mut Ui, icon: Icon, active: bool, title: &str) -> Response {
    let (r, res) = ui.allocate_exact_size(vec2(28., 28.), Sense::click());
    res.widget_info(|| WidgetInfo::selected(WidgetType::Button, ui.is_enabled(), active, title));
    let style = ui.style().interact_selectable(&res, active);
    if active || res.hovered() || res.is_pointer_button_down_on() {
        ui.painter().rect_filled(r, 5., style.weak_bg_fill);
    }
    let color = if active {
        Palette::get(ui.ctx()).accent
    } else {
        style.fg_stroke.color
    };
    paint(ui.painter(), r.center(), icon, color);
    res.on_hover_text(title)
}

// Draw on a 16 pt grid, snapping stroke centers to physical pixels.
pub fn paint(p: &Painter, center: Pos2, icon: Icon, color: Color32) {
    let scale = p.ctx().pixels_per_point();
    let pixels = (1.5 * scale).round().max(1.);
    let snap = |v: f32| ((v * scale - pixels / 2.).round() + pixels / 2.) / scale;
    let pt = |x: f32, y: f32| pos2(snap(center.x + x - 8.), snap(center.y + y - 8.));
    let stroke = Stroke::new(pixels / scale, color);
    let line = |points: &[(f32, f32)]| {
        p.add(Shape::line(
            points.iter().map(|&(x, y)| pt(x, y)).collect(),
            stroke,
        ));
    };
    let rect = |x, y, w, h| {
        p.rect_stroke(
            Rect::from_min_max(pt(x, y), pt(x + w, y + h)),
            1.,
            stroke,
            StrokeKind::Middle,
        );
    };
    use Icon::*;
    match icon {
        Down => line(&[(4., 6.), (8., 10.), (12., 6.)]),
        Grid => {
            for y in [3., 8., 13.] {
                for x in [3., 8., 13.] {
                    p.rect_filled(
                        Rect::from_center_size(pt(x, y), Vec2::splat(3.)),
                        0.5,
                        color,
                    );
                }
            }
        }
        Sidebar => {
            rect(1., 2., 14., 12.);
            line(&[(6., 2.), (6., 14.)]);
        }
        Sort => {
            line(&[(1., 5.), (4., 2.), (7., 5.)]);
            line(&[(4., 2.), (4., 14.)]);
            line(&[(9., 11.), (12., 14.), (15., 11.)]);
            line(&[(12., 2.), (12., 14.)]);
        }
        Filter => line(&[
            (1., 2.),
            (15., 2.),
            (10., 8.),
            (10., 13.),
            (6., 15.),
            (6., 8.),
            (1., 2.),
        ]),
        Compare => {
            rect(1., 2., 6., 12.);
            rect(10., 2., 5., 12.);
        }
        Zoom => {
            p.circle_stroke(pt(6.5, 6.5), 5., stroke);
            line(&[(10., 10.), (15., 15.)]);
        }
        Info => {
            p.circle_stroke(pt(8., 8.), 7., stroke);
            p.circle_filled(pt(8., 5.), 1., color);
            line(&[(8., 8.), (8., 12.)]);
        }
        Stats => line(&[
            (0., 9.),
            (4., 9.),
            (6., 2.),
            (10., 14.),
            (12., 7.),
            (16., 7.),
        ]),
        Prev => line(&[(11., 2.), (5., 8.), (11., 14.)]),
        Next => line(&[(5., 2.), (11., 8.), (5., 14.)]),
        Close => {
            line(&[(3., 3.), (13., 13.)]);
            line(&[(3., 13.), (13., 3.)]);
        }
        Add | Remove => {
            line(&[(2., 8.), (14., 8.)]);
            if matches!(icon, Add) {
                line(&[(8., 2.), (8., 14.)]);
            }
        }
        More => {
            for x in [3., 8., 13.] {
                p.circle_filled(pt(x, 8.), 1.3, color);
            }
        }
        Settings => {
            p.circle_stroke(pt(8., 8.), 5., stroke);
            p.circle_stroke(pt(8., 8.), 2., stroke);
            for i in 0..8 {
                let d = Vec2::angled(i as f32 * std::f32::consts::FRAC_PI_4);
                p.line_segment([center + d * 5., center + d * 7.5], stroke);
            }
        }
        Editor => {
            line(&[(7., 2.), (2., 2.), (2., 14.), (14., 14.), (14., 9.)]);
            line(&[(7., 9.), (14., 2.), (9., 2.)]);
            line(&[(14., 2.), (14., 7.)]);
        }
        Copy => {
            rect(5., 5., 9., 10.);
            line(&[(2., 11.), (2., 1.), (11., 1.)]);
        }
        Rename => line(&[
            (2., 14.),
            (3., 10.),
            (12., 1.),
            (15., 4.),
            (6., 13.),
            (2., 14.),
        ]),
        Sync => {
            line(&[(1., 6.), (4., 3.), (14., 3.), (11., 1.)]);
            line(&[(15., 10.), (12., 13.), (2., 13.), (5., 15.)]);
        }
        Refresh => {
            line(&[(3., 6.), (3., 3.), (12., 3.), (14., 6.)]);
            line(&[(12., 1.), (14., 4.), (11., 5.)]);
            line(&[(13., 10.), (13., 13.), (4., 13.), (2., 10.)]);
            line(&[(4., 15.), (2., 12.), (5., 11.)]);
        }
    }
}

pub fn star(p: &Painter, center: Pos2, r: f32, color: Color32) {
    let tip = |i: i32| {
        center
            + Vec2::angled((i as f32 - 2.5) * std::f32::consts::PI / 5.)
                * r
                * if i % 2 == 0 { 1. } else { 0.46 }
    };
    for i in 0..10 {
        p.add(Shape::convex_polygon(
            vec![center, tip(i), tip(i + 1)],
            color,
            Stroke::NONE,
        ));
    }
}
