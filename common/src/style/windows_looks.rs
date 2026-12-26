//! Follow Windows with a pair of saved looks or built-in styles. With nothing chosen at all (no `style.txt`, or an
//! empty one, and no pair in `windows-looks.txt`) the pair is Windows 11 light/dark: that is the default look, so a
//! fresh install and a reset land on Windows' own appearance. Any explicit choice wins over the default: a style
//! named in `style.txt` (Normal included), a pair (even an incomplete one) in `windows-looks.txt`, and the user's
//! colours in `colors.txt`, which are laid over whichever look is showing (see `palette::custom_colors`).
use super::{Style, Theme, read_file, themes};
use std::{
    io,
    sync::{
        LazyLock, Mutex,
        atomic::{AtomicU32, Ordering::Relaxed},
    },
};

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct WindowsLooks {
    pub light: String,
    pub dark: String,
}

impl WindowsLooks {
    /// Saved look names cannot contain tabs (the delimiter in themes.txt).
    pub fn builtin_key(style: Style) -> String {
        format!("\t{}", style.name())
    }

    pub fn builtin_style(key: &str) -> Option<Style> {
        let id = key.strip_prefix('\t')?;
        super::ALL.iter().copied().find(|s| s.name() == id)
    }

    fn parse(text: &str) -> Self {
        let mut result = Self::default();
        for (key, name) in text.lines().filter_map(|line| line.split_once('=')) {
            match key {
                "light" => result.light = name.into(),
                "dark" => result.dark = name.into(),
                _ => {}
            }
        }
        result
    }
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) struct Look {
    pub style: Style,
    pub colors: [u32; 7],
    pub opacity: u8,
}

impl From<&Theme> for Look {
    fn from(value: &Theme) -> Self {
        Self { style: value.style, colors: value.colors, opacity: value.opacity }
    }
}

/// What Windows itself is set to, as last read. The registry is read when a program starts, when Windows announces an
/// appearance change (`refresh_windows_look`), and when the shared-settings cache expires (`style::reload` and the
/// stale check in `bar_style`) — never while drawing, which only loads these atomics.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub struct WindowsAppearance {
    /// The default app mode (`AppsUseLightTheme`): what the shared look follows.
    pub apps_light: bool,
    /// The default Windows mode (`SystemUsesLightTheme`): the taskbar/Start surface, which Windows lets differ from
    /// the app mode. Kept apart here so the bar can follow it without dragging the app windows along.
    pub system_light: bool,
    /// Transparency effects (`EnableTransparency`); on unless Windows says off.
    pub transparency: bool,
    /// A contrast theme is on: its colours are the user's, not ours.
    pub high_contrast: bool,
    /// The accent colour as COLORREF, when Windows has one recorded.
    pub accent: Option<u32>,
}

static APPEARANCE: AtomicU32 = AtomicU32::new(0); // packed flags; bit 4 = read at least once
static ACCENT: AtomicU32 = AtomicU32::new(u32::MAX); // COLORREF, MAX = none recorded

fn pack(a: &WindowsAppearance) -> u32 {
    a.apps_light as u32 | (a.system_light as u32) << 1 | (a.transparency as u32) << 2 | (a.high_contrast as u32) << 3 | 1 << 4
}

fn unpack(v: u32, accent: u32) -> WindowsAppearance {
    WindowsAppearance {
        apps_light: v & 1 != 0,
        system_light: v & 2 != 0,
        transparency: v & 4 != 0,
        high_contrast: v & 8 != 0,
        accent: (accent != u32::MAX).then_some(accent),
    }
}

const PERSONALIZE: &str = r"HKCU\Software\Microsoft\Windows\CurrentVersion\Themes\Personalize";

fn read_appearance() -> WindowsAppearance {
    let apps = crate::reg::get_dword(PERSONALIZE, "AppsUseLightTheme").unwrap_or(1) != 0;
    WindowsAppearance {
        apps_light: apps,
        // a machine that never split the modes has no system value: it goes with the app mode
        system_light: crate::reg::get_dword(PERSONALIZE, "SystemUsesLightTheme").map_or(apps, |v| v != 0),
        transparency: crate::reg::get_dword(PERSONALIZE, "EnableTransparency").unwrap_or(1) != 0,
        high_contrast: super::high_contrast(),
        // DWM's AccentColor is 0xAABBGGRR, so its low three bytes are already a COLORREF; the Explorer accent menu
        // keeps the same colour when DWM has none recorded
        accent: crate::reg::get_dword(r"HKCU\Software\Microsoft\Windows\DWM", "AccentColor")
            .or_else(|| crate::reg::get_dword(r"HKCU\Software\Microsoft\Windows\CurrentVersion\Explorer\Accent", "AccentColorMenu"))
            .map(|v| v & 0x00FF_FFFF),
    }
}

/// Re-reads Windows' appearance into the cache; true when anything changed.
pub(super) fn refresh_appearance() -> bool {
    let next = read_appearance();
    let packed = pack(&next);
    let accent = next.accent.unwrap_or(u32::MAX);
    let flags_changed = APPEARANCE.swap(packed, Relaxed) != packed;
    ACCENT.swap(accent, Relaxed) != accent || flags_changed
}

/// Windows' appearance as last read (read once here when nobody has yet).
pub fn windows_appearance() -> WindowsAppearance {
    if APPEARANCE.load(Relaxed) & (1 << 4) == 0 {
        refresh_appearance();
    }
    unpack(APPEARANCE.load(Relaxed), ACCENT.load(Relaxed))
}

#[derive(Default)]
struct Selection {
    pair: Option<[Look; 2]>,
    light: bool,
    by_default: bool, // the Windows 11 pair nobody chose: it is simply what an unset look means now
}

impl Selection {
    fn read() -> Self {
        refresh_appearance();
        let chosen = if std::env::var_os("WINRUST_STYLE").is_some() {
            None // a process's existing preview override takes priority
        } else {
            pair_for(&windows_looks(), read_file("style.txt").as_deref(), &themes(), super::bar::opacity_of(read_file("bar-opacity.txt").as_deref()))
        };
        let (pair, by_default) = match chosen {
            Some((pair, by_default)) => (Some(pair), by_default),
            None => (None, false),
        };
        Self { light: pair.is_some() && windows_is_light(), pair, by_default }
    }

    fn active(&self) -> Option<Look> {
        self.pair.map(|pair| pair[usize::from(!self.light)])
    }
}

static STATE: LazyLock<Mutex<Selection>> = LazyLock::new(|| Mutex::new(Selection::read()));

pub fn windows_looks() -> WindowsLooks {
    let text = read_file("windows-looks.txt").unwrap_or_default();
    WindowsLooks::parse(&text)
}

fn find_pair(names: &WindowsLooks, themes: &[Theme]) -> Option<[Look; 2]> {
    let find = |name: &str| match WindowsLooks::builtin_style(name) {
        Some(style) => Some(Look { style, colors: [u32::MAX; 7], opacity: 100 }),
        None => themes.iter().find(|t| t.name == name).map(Look::from),
    };
    Some([find(names.light.as_str())?, find(names.dark.as_str())?])
}

/// The pair to show, and whether it is the unchosen default. A pair the user started choosing (either side named)
/// is theirs even while incomplete; a named style is theirs even when it is Normal. Only nothing chosen at all
/// falls to Windows 11 light/dark, at the bar opacity the user set.
fn pair_for(names: &WindowsLooks, style_text: Option<&str>, themes: &[Theme], opacity: u8) -> Option<([Look; 2], bool)> {
    if !names.light.is_empty() || !names.dark.is_empty() {
        return find_pair(names, themes).map(|pair| (pair, false));
    }
    if style_text.is_some_and(|s| !s.trim().is_empty()) {
        return None;
    }
    let look = |style| Look { style, colors: [u32::MAX; 7], opacity };
    Some(([look(Style::Win11Light), look(Style::Win11Dark)], true))
}

pub(super) fn windows_is_light() -> bool {
    windows_appearance().apps_light
}

pub(super) fn active() -> Option<Look> {
    STATE.lock().unwrap().active()
}

pub fn following_windows() -> bool {
    active().is_some()
}

/// Following Windows only because nothing was chosen: the settings window says so instead of showing an empty pair.
pub fn following_windows_by_default() -> bool {
    let state = STATE.lock().unwrap();
    state.by_default && state.pair.is_some()
}

pub(super) fn reload() -> bool {
    let next = Selection::read();
    let mut state = STATE.lock().unwrap();
    let changed = state.active() != next.active() || state.by_default != next.by_default;
    *state = next;
    changed
}

/// Update the effective look on a Windows appearance notification: whether this program looks different now. No settings are written.
pub fn refresh_windows_look() -> bool {
    let shared = refresh_shared();
    super::own::refresh().unwrap_or(shared)
}

fn refresh_shared() -> bool {
    let appearance_changed = refresh_appearance();
    let mut state = STATE.lock().unwrap();
    let before = state.active();
    if state.pair.is_some() {
        state.light = windows_is_light();
    }
    // an accent, transparency or contrast change repaints even when light/dark stayed put
    appearance_changed || state.active() != before
}

fn save(names: &WindowsLooks) -> io::Result<()> {
    super::write_file("windows-looks.txt", &format!("light={}\ndark={}\n", names.light, names.dark))
}

pub fn set_windows_looks(names: &WindowsLooks) -> io::Result<()> {
    save(names)?;
    reload();
    super::broadcast();
    Ok(())
}

/// The chosen pair goes away (a manual style, colour or opacity change). What shows next is read again from the
/// files: an explicit style stays, and nothing chosen lands back on the Windows 11 default pair.
pub(super) fn clear() {
    if windows_looks() != WindowsLooks::default() {
        let _ = save(&WindowsLooks::default());
    }
    *STATE.lock().unwrap() = Selection::read();
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn builtins_need_no_saved_looks_and_can_pair_with_one() {
        let day = WindowsLooks::builtin_key(Style::Win11Light);
        let night = WindowsLooks::builtin_key(Style::Win11Dark);
        let names = WindowsLooks::parse(&format!("light={day}\ndark={night}\n"));
        let pair = find_pair(&names, &[]).unwrap();
        assert!(pair[0].style == Style::Win11Light && pair[1].style == Style::Win11Dark);
        let saved = Theme { name: "night".into(), style: Style::Road, colors: [42; 7], opacity: 74 };
        let mixed = WindowsLooks { dark: saved.name.clone(), ..names };
        let pair = find_pair(&mixed, &[saved]).unwrap();
        assert_eq!(pair[1].opacity, 74);
        assert_eq!(pair[0].colors, [u32::MAX; 7]);
    }

    #[test]
    fn switches_between_named_looks_and_requires_both_to_exist() {
        let themes = [
            Theme { name: "Day = ivory".into(), style: Style::Road, colors: [1; 7], opacity: 100 },
            Theme { name: "Night = ink".into(), style: Style::Dock, colors: [2; 7], opacity: 85 },
        ];
        let names = WindowsLooks::parse("light=Day = ivory\r\ndark=Night = ink\r\n");
        let pair = find_pair(&names, &themes).unwrap();
        assert_eq!(Selection { pair: Some(pair), light: true, by_default: false }.active().unwrap().colors, [1; 7]);
        assert_eq!(Selection { pair: Some(pair), light: false, by_default: false }.active().unwrap().opacity, 85);
        assert!(find_pair(&names, &themes[..1]).is_none());
        assert!(find_pair(&WindowsLooks::default(), &themes).is_none());
    }

    #[test]
    fn nothing_chosen_follows_windows_11_and_every_explicit_choice_wins() {
        let unset = WindowsLooks::default();
        // no style.txt, an empty one and a whitespace one are all "nothing chosen"
        for style_text in [None, Some(""), Some(" \r\n")] {
            let (pair, by_default) = pair_for(&unset, style_text, &[], 70).unwrap();
            assert!(by_default && pair[0].style == Style::Win11Light && pair[1].style == Style::Win11Dark);
            assert_eq!(pair[0].opacity, 70); // the bar opacity the user set still applies
        }
        // an explicit Normal (or any named style, or a hand edit) is a choice, not an absence of one
        for style_text in [Some("normal"), Some(" Normal\r\n"), Some("ruby"), Some("neon")] {
            assert!(pair_for(&unset, style_text, &[], 100).is_none(), "{style_text:?}");
        }
        // a pair being chosen, even half of it or one whose look was deleted, is not overridden by the default
        let half = WindowsLooks { light: WindowsLooks::builtin_key(Style::Road), dark: String::new() };
        assert!(pair_for(&half, None, &[], 100).is_none());
        let gone = WindowsLooks { light: "gone".into(), dark: "also gone".into() };
        assert!(pair_for(&gone, None, &[], 100).is_none());
        // a complete chosen pair is followed as chosen, not marked as the default
        let chosen = WindowsLooks { light: WindowsLooks::builtin_key(Style::Road), dark: WindowsLooks::builtin_key(Style::Dock) };
        let (pair, by_default) = pair_for(&chosen, None, &[], 70).unwrap();
        assert!(!by_default && pair[0].style == Style::Road && pair[0].opacity == 100);
    }

    #[test]
    fn appearance_packs_and_unpacks() {
        let a = WindowsAppearance { apps_light: true, system_light: false, transparency: true, high_contrast: false, accent: Some(0x00D47800) };
        assert_eq!(unpack(pack(&a), a.accent.unwrap()), a);
        let none = WindowsAppearance { accent: None, ..a };
        assert_eq!(unpack(pack(&none), u32::MAX), none);
    }
}
