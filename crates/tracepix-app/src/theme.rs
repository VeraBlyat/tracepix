//! TracePix brand theme (see branding/BRAND.md) applied to gpui-component.

use gpui_kit::component::{ActiveTheme as _, Theme, ThemeMode, ThemeRegistry};
use gpui_kit::*;

const THEME_JSON: &str = include_str!("theme.json");

/// Registers the TracePix light/dark themes and activates the one matching the OS.
pub fn install(window: Option<&mut Window>, cx: &mut App) {
    if let Err(err) = ThemeRegistry::global_mut(cx).load_themes_from_str(THEME_JSON) {
        eprintln!("TracePix theme failed to load: {err:#}");
        return;
    }
    let themes = ThemeRegistry::global(cx).themes().clone();
    let (Some(light), Some(dark)) = (themes.get("TracePix Light"), themes.get("TracePix Dark")) else {
        return;
    };
    let (light, dark) = (light.clone(), dark.clone());
    Theme::update(cx, |t| {
        t.light_theme = light;
        t.dark_theme = dark;
    });
    let appearance = window
        .as_ref()
        .map(|w| w.appearance())
        .unwrap_or_else(|| cx.window_appearance());
    let mode = match std::env::var("TRACEPIX_THEME").as_deref() {
        Ok("dark") => ThemeMode::Dark,
        Ok("light") => ThemeMode::Light,
        _ => appearance.into(),
    };
    Theme::change(mode, None, cx);
}

pub fn toggle(cx: &mut App) {
    let mode = if cx.theme().is_dark() { ThemeMode::Light } else { ThemeMode::Dark };
    Theme::change(mode, None, cx);
}

/// Brand colours that gpui-component has no slot for.
#[derive(Clone, Copy)]
pub struct Pal {
    pub dark: bool,
    pub surface: Hsla,
    pub surface_2: Hsla,
    pub stage: Hsla,
    pub stage_dot: Hsla,
    pub ink: Hsla,
    pub muted: Hsla,
    pub subtle: Hsla,
    pub border: Hsla,
    pub accent: Hsla,
    pub accent_soft: Hsla,
    pub accent_ink: Hsla,
    pub paper: Hsla,
    pub warn_bg: Hsla,
    pub warn_border: Hsla,
    pub warn_ink: Hsla,
    pub danger: Hsla,
    pub danger_bg: Hsla,
    pub success: Hsla,
}

fn hex(v: u32) -> Hsla {
    rgb(v).into()
}
fn hexa(v: u32, a: f32) -> Hsla {
    let mut c: Hsla = rgb(v).into();
    c.a = a;
    c
}

impl Pal {
    pub fn get(cx: &App) -> Pal {
        if cx.theme().is_dark() { Self::dark() } else { Self::light() }
    }

    pub fn light() -> Pal {
        Pal {
            dark: false,
            surface: hex(0xFFFFFF),
            surface_2: hex(0xF7F8FA),
            stage: hex(0xEBEDF1),
            stage_dot: hexa(0x171A21, 0.10),
            ink: hex(0x171A21),
            muted: hex(0x5F6673),
            subtle: hex(0x8C93A0),
            border: hex(0xDFE2E8),
            accent: hex(0xFF5A36),
            accent_soft: hexa(0xFF5A36, 0.10),
            accent_ink: hex(0xC8401C),
            paper: hex(0xFFFFFF),
            warn_bg: hex(0xFFF6E0),
            warn_border: hex(0xF1D58C),
            warn_ink: hex(0x7A5200),
            danger: hex(0xD2333F),
            danger_bg: hex(0xFDECEC),
            success: hex(0x1F9D6B),
        }
    }

    pub fn dark() -> Pal {
        Pal {
            dark: true,
            surface: hex(0x171A21),
            surface_2: hex(0x1B1F27),
            stage: hex(0x12141A),
            stage_dot: hexa(0xFFFFFF, 0.07),
            ink: hex(0xE9EBEF),
            muted: hex(0x9AA1AE),
            subtle: hex(0x6E7584),
            border: hex(0x2A2F3A),
            accent: hex(0xFF6A47),
            accent_soft: hexa(0xFF6A47, 0.14),
            accent_ink: hex(0xFF8A6B),
            paper: hex(0xFFFFFF),
            warn_bg: hex(0x2E2614),
            warn_border: hex(0x5A4517),
            warn_ink: hex(0xF0C46A),
            danger: hex(0xE0464F),
            danger_bg: hex(0x2E171A),
            success: hex(0x2BB07D),
        }
    }
}
