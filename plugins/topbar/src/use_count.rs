//! Launch counts and last-used stamps, shared with the search card.

use super::*;

/// Launches of the app called `name` (lower case). Shared with the search card, which counts its launches too.
pub(super) fn uses(name: &str) -> u32 {
    winrust_common::usage::count(name)
}

/// Counts one launch of the shortcut at `path` (by file name, so the same app pinned and in Start counts together).
pub(super) fn bump(path: &str) {
    bump_name(&std::path::Path::new(path).file_stem().unwrap_or_default().to_string_lossy());
}

/// Counts one launch of the app called `name` (Start search ranks by it).
pub(super) fn bump_name(name: &str) {
    let name = name.to_lowercase();
    winrust_common::usage::bump(&name); // on top of what the search card counted since
    stamp(&name);
    RECENT_GEN.fetch_add(1, Relaxed); // also when the stamp was too fresh to write: the count changed
}

/// When each app was last used, unix seconds, by the name its launches are counted under (topbar-recent.txt): Start's
/// recent apps in the macOS style.
static RECENT: Mutex<Option<HashMap<String, u64>>> = Mutex::new(None);
/// Goes up whenever a use is counted or stamped: Start orders its list again.
pub(super) static RECENT_GEN: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);

fn unix_now() -> u64 {
    std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map_or(0, |d| d.as_secs())
}

pub(super) fn last_used(name: &str) -> u64 {
    RECENT
        .lock()
        .unwrap()
        .get_or_insert_with(|| std::fs::read_to_string(appdata_file("topbar-recent.txt")).unwrap_or_default().lines().filter_map(|l| l.rsplit_once('\t')).filter_map(|(k, n)| Some((k.to_string(), n.parse().ok()?))).collect())
        .get(name)
        .copied()
        .unwrap_or(0)
}

/// The app called `name` (lower case) was used now. One it was stamped for in the last 20 seconds is left alone, so
/// going back and forth between two windows does not write a file each time.
pub(super) fn stamp(name: &str) {
    let (was, now) = (last_used(name), unix_now()); // loads the file first
    if name.is_empty() || now.saturating_sub(was) < 20 {
        return;
    }
    let mut g = RECENT.lock().unwrap();
    let m = g.as_mut().unwrap();
    m.insert(name.to_string(), now);
    // the newest 200 are plenty for a list of a dozen
    if m.len() > 240 {
        let mut all: Vec<(String, u64)> = m.drain().collect();
        all.sort_by(|a, b| b.1.cmp(&a.1));
        all.truncate(200);
        m.extend(all);
    }
    let _ = std::fs::write(appdata_file("topbar-recent.txt"), m.iter().map(|(k, n)| format!("{k}\t{n}\n")).collect::<String>());
    RECENT_GEN.fetch_add(1, Relaxed);
}

/// The app in front counts as used now, however it was started (the macOS style's recent apps). Once a second: only
/// a change of the window in front does any work.
pub(super) unsafe fn note_front() {
    thread_local! { static FRONT: Cell<isize> = const { Cell::new(0) }; }
    if !mac() {
        return;
    }
    let w = GetForegroundWindow();
    if w.is_null() || FRONT.replace(w as isize) == w as isize {
        return;
    }
    let mut pid = 0;
    GetWindowThreadProcessId(w, &mut pid);
    if pid == windows_sys::Win32::System::Threading::GetCurrentProcessId() {
        return; // the bar's own panels
    }
    let exe = exe_of(w);
    if !exe.is_empty() {
        stamp(&mac::real_name(&exe, w, "").to_lowercase());
    }
}

pub(super) fn lnk_uses(lnk: &std::path::Path) -> u32 {
    uses(&lnk.file_stem().unwrap_or_default().to_string_lossy().to_lowercase())
}

pub(super) fn wide(s: &str) -> Vec<u16> {
    s.encode_utf16().chain([0]).collect()
}
