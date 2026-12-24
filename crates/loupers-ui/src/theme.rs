use super::*;

#[derive(Clone, Copy, Default, PartialEq, serde::Serialize, serde::Deserialize)]
pub enum ThemeSetting {
    #[default]
    Auto,
    Dark,
    Light,
}
impl ThemeSetting {
    pub fn apply(self, ctx: &Context) {
        ctx.set_theme(match self {
            Self::Auto => ThemePreference::System,
            Self::Dark => ThemePreference::Dark,
            Self::Light => ThemePreference::Light,
        });
        ctx.request_repaint();
    }
}

#[derive(Clone, Copy)]
pub struct Palette {
    pub window_bg: Color32,
    pub sidebar_bg: Color32,
    pub bar_bg: Color32,
    pub grid_bg: Color32,
    pub canvas_bg: Color32,
    pub card_bg: Color32,
    pub card_hover: Color32,
    pub card_selected: Color32,
    pub card_placeholder: Color32,
    pub accent: Color32,
    pub border: Color32,
    pub text_primary: Color32,
    pub text_secondary: Color32,
    pub text_on_selected: Color32,
    pub status_warn: Color32,
    pub status_error: Color32,
    pub badge_bg: Color32,
    pub badge_fg: Color32,
    pub reject_scrim: Color32,
    pub rating: Color32,
}
impl Palette {
    pub fn get(ctx: &Context) -> Self {
        Self::new(ctx.style().visuals.dark_mode)
    }
    fn new(dark: bool) -> Self {
        let gray = |d, l| Color32::from_gray(if dark { d } else { l });
        let rgb = Color32::from_rgb;
        Self {
            window_bg: gray(26, 246),
            sidebar_bg: gray(29, 243),
            bar_bg: gray(33, 249),
            grid_bg: gray(18, 226),
            canvas_bg: gray(15, 235),
            card_bg: gray(31, 255),
            card_hover: gray(52, 242),
            card_placeholder: gray(42, 213),
            card_selected: if dark {
                rgb(35, 70, 111)
            } else {
                rgb(207, 228, 253)
            },
            accent: if dark {
                rgb(105, 175, 255)
            } else {
                rgb(18, 94, 180)
            },
            border: gray(62, 210),
            text_primary: gray(238, 34),
            text_secondary: gray(180, 85),
            text_on_selected: gray(255, 24),
            status_warn: if dark {
                rgb(255, 212, 123)
            } else {
                rgb(134, 75, 0)
            },
            status_error: if dark {
                rgb(255, 133, 130)
            } else {
                rgb(177, 29, 34)
            },
            badge_bg: Color32::from_black_alpha(185),
            badge_fg: Color32::WHITE,
            reject_scrim: Color32::from_black_alpha(190),
            rating: if dark { Color32::GOLD } else { rgb(147, 92, 0) },
        }
    }
}
pub fn install(ctx: &Context, setting: ThemeSetting, auto: bool) {
    for (theme, mut v) in [
        (Theme::Dark, Visuals::dark()),
        (Theme::Light, Visuals::light()),
    ] {
        let p = Palette::new(v.dark_mode);
        v.panel_fill = p.window_bg;
        v.window_fill = p.bar_bg;
        v.window_stroke = Stroke::new(1_f32, p.border);
        v.selection.bg_fill = p.card_selected;
        v.selection.stroke = Stroke::new(1_f32, p.accent);
        v.widgets.noninteractive.fg_stroke.color = p.text_primary;
        v.warn_fg_color = p.status_warn;
        v.error_fg_color = p.status_error;
        ctx.set_visuals_of(theme, v);
    }
    ctx.all_styles_mut(|s| s.spacing.item_spacing = vec2(6., 5.));
    if auto { ThemeSetting::Dark } else { setting }.apply(ctx);
}

#[test]
fn follow_system_and_override() {
    let ctx = Context::default();
    let old: Settings = serde_json::from_str(r#"{"strip":false}"#).unwrap();
    assert!(old.theme == ThemeSetting::Auto && !old.compact);
    install(&ctx, old.theme, false);
    for (setting, system, dark) in [
        (ThemeSetting::Auto, Theme::Light, false),
        (ThemeSetting::Auto, Theme::Dark, true),
        (ThemeSetting::Light, Theme::Dark, false),
        (ThemeSetting::Dark, Theme::Light, true),
        (ThemeSetting::Auto, Theme::Light, false),
    ] {
        setting.apply(&ctx);
        let _ = ctx.run(
            RawInput {
                system_theme: Some(system),
                ..Default::default()
            },
            |ctx| {
                let p = Palette::get(ctx);
                assert_eq!(ctx.style().visuals.dark_mode, dark);
                assert_eq!(p.canvas_bg, Color32::from_gray(if dark { 15 } else { 235 }));
                assert_eq!(ctx.style().visuals.panel_fill, p.window_bg);
            },
        );
    }
    install(&ctx, ThemeSetting::Light, true);
    assert!(ctx.style().visuals.dark_mode);
}
