//! The installer's colours: Windows 11 light or dark with Windows' accent, read once when the window opens.
//! `style::pal()` is not used here: it follows the style chosen for the WinRust programs (and `colors.txt`
//! over it), while the installer follows Windows itself, so its surfaces are the Windows 11 values below.
use super::*;
use std::sync::OnceLock;

/// One ground's colours, as COLORREF (0x00BBGGRR) like the rest of the window.
#[derive(Clone, Copy)]
pub(crate) struct Theme {
    pub(crate) light: bool,
    pub(crate) surface: u32, // the desktop picture and the title bar
    pub(crate) card: u32,    // a component window, a dialog, the language list
    pub(crate) card2: u32,   // the footer, a not chosen component, a group inside a dialog
    pub(crate) text: u32,
    pub(crate) dim: u32, // secondary text
    pub(crate) line: u32,
    pub(crate) hover: u32,
    pub(crate) accent: u32,      // a fill: the primary button, a chosen caption, the switch
    pub(crate) accent_text: u32, // the same accent where it is read as text or a glyph on `surface`/`card`
    pub(crate) on_accent: u32,   // text and ticks on `accent`
    pub(crate) warn: u32,
    pub(crate) bad: u32,
}

/// The theme of this run. The first call settles whose appearance it is: UAC may have been answered with
/// another administrator's password, and then this process's HKCU is that account's, so `init()` first aims
/// per-user keys at the signed-in user (`WINRUST_SID`, see install/session.rs). When that fails, or a value
/// is missing, `windows_appearance` falls back to light with no accent, and the defaults below apply.
/// Nothing here runs while drawing: paint only loads the settled copy.
pub(crate) fn theme() -> &'static Theme {
    static THEME: OnceLock<Theme> = OnceLock::new();
    THEME.get_or_init(|| {
        let _ = init();
        let a = winrust_common::style::windows_appearance();
        if a.high_contrast { contrast_theme() } else { build(a.apps_light, a.accent) }
    })
}

/// Windows 11's surfaces for the ground, with Windows' accent moved until it reads there (the move WinUI
/// makes with its Dark1/Light shades, as in common's `readable_accent`). No accent recorded: the default
/// blue of the ground. Status colours are WinUI's SystemFillColorSuccess/Caution/Critical for the ground,
/// the values common's `good()`/`warn()`/`bad()` return, keyed to Windows here instead of the chosen style.
fn build(light: bool, accent: Option<u32>) -> Theme {
    let (surface, card, card2, text, dim, line, hover, blue) = if light {
        (rgb(243, 243, 243), rgb(255, 255, 255), rgb(249, 249, 249), rgb(27, 27, 27), rgb(93, 93, 93), rgb(229, 229, 229), rgb(234, 234, 234), rgb(0, 103, 192))
    } else {
        (rgb(32, 32, 32), rgb(43, 43, 43), rgb(39, 39, 39), rgb(255, 255, 255), rgb(200, 200, 200), rgb(58, 58, 58), rgb(51, 51, 51), rgb(76, 194, 255))
    };
    let accent = readable(accent.unwrap_or(blue), surface, light);
    Theme {
        light,
        surface,
        card,
        card2,
        text,
        dim,
        line,
        hover,
        accent,
        accent_text: accent,
        on_accent: on_color(accent),
        warn: if light { rgb(157, 93, 0) } else { rgb(252, 225, 0) },
        bad: if light { rgb(196, 43, 28) } else { rgb(255, 153, 164) },
    }
}

/// A contrast theme is on: its colours are the user's, so the system colours stand in for the surfaces.
fn contrast_theme() -> Theme {
    let sys = |i: i32| unsafe { GetSysColor(i) };
    let (surface, text) = (sys(5), sys(8)); // COLOR_WINDOW, COLOR_WINDOWTEXT
    let light = luminance(surface) > 0.5;
    let mut t = build(light, None);
    t.surface = surface;
    t.card = surface;
    t.card2 = sys(15); // COLOR_BTNFACE
    t.text = text;
    t.dim = sys(17); // COLOR_GRAYTEXT
    t.line = text;
    t.hover = sys(15);
    t.accent = sys(13); // COLOR_HIGHLIGHT
    t.accent_text = sys(13);
    t.on_accent = sys(14); // COLOR_HIGHLIGHTTEXT
    t
}

/// `base` moved toward black on the light ground, toward white on the dark one, until it reads on `surface`.
fn readable(base: u32, surface: u32, light: bool) -> u32 {
    let toward = if light { rgb(0, 0, 0) } else { rgb(255, 255, 255) };
    let mut c = base;
    for _ in 0..24 {
        if contrast(c, surface) >= 4.5 {
            break;
        }
        c = lerp(c, toward, 0.12);
    }
    c
}

/// Text on a filled colour: near-black or white, whichever reads better on it.
pub(crate) fn on_color(fill: u32) -> u32 {
    let (dark, white) = (rgb(27, 27, 27), rgb(255, 255, 255));
    if contrast(dark, fill) >= contrast(white, fill) { dark } else { white }
}

fn luminance(c: u32) -> f32 {
    let ch = |s: u32| {
        let v = ((c >> s) & 255) as f32 / 255.0;
        if v <= 0.04045 { v / 12.92 } else { ((v + 0.055) / 1.055).powf(2.4) }
    };
    0.2126 * ch(0) + 0.7152 * ch(8) + 0.0722 * ch(16)
}

/// WCAG contrast ratio between two COLORREFs, 1.0..=21.0.
fn contrast(a: u32, b: u32) -> f32 {
    let (x, y) = (luminance(a), luminance(b));
    (x.max(y) + 0.05) / (x.min(y) + 0.05)
}

/// The window frame in the theme's ground: dark or light title bar, caption = the desktop's surface, its
/// text and border in the theme's colours, corners rounded 8 px (Windows 11; ignored on Windows 10).
pub(crate) unsafe fn frame(hwnd: HWND) {
    let t = theme();
    for (attr, v) in [(20, !t.light as u32), (35, t.surface), (36, t.text), (34, t.line), (33, 2)] {
        DwmSetWindowAttribute(hwnd, attr, &v as *const u32 as *const _, 4);
    }
}
