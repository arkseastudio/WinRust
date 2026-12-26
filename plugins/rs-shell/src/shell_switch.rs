//! `--enable` / `--disable`: rs-shell as this user's shell (HKCU Winlogon\Shell), and back.
//!
//! `--enable` first saves the Shell value it replaces, so `--disable` puts that exact value back: a user who
//! had another shell (or no Shell value at all) gets it back, not a plain delete that lands on Explorer.
//! The save lives with rs-shell's other switches (`ReplaceExplorer`, `NativeDesktop`) in
//! `HKCU\Software\rs-shell`: `PreviousShell` (the old text), `PreviousShellType` (1 = REG_SZ, 2 =
//! REG_EXPAND_SZ, so an expandable value comes back expandable) and `PreviousShellAbsent` = 1 when there
//! was no value to save. No save at all means an install from before saving existed; `--disable` then
//! deletes Shell, as it always did. The decisions are pure functions below; the registry work is around them.

use crate::NO_WINDOW;
use crate::shell::find_exe;
use std::{os::windows::process::CommandExt, process::Command};
use winrust_common::reg;

const WINLOGON: &str = r"HKCU\Software\Microsoft\Windows NT\CurrentVersion\Winlogon";
const KEY: &str = r"HKCU\Software\rs-shell";
const PREV: &str = "PreviousShell";
const PREV_ABSENT: &str = "PreviousShellAbsent";
const PREV_TYPE: &str = "PreviousShellType";
const REG_SZ: u32 = 1;
const REG_EXPAND_SZ: u32 = 2;

/// What Winlogon\Shell held before `--enable`. `NotSaved` is not `Absent`: it is "nothing was saved"
/// (an older install), which `--disable` treats the old way; `Absent` was saved on purpose.
#[derive(Debug, PartialEq)]
enum Previous {
    NotSaved,
    Absent,
    Value(String, u32),
}

/// What `--disable` should do.
#[derive(Debug, PartialEq)]
enum Disable {
    /// Delete Shell: back to the default (Explorer), as a legacy `--disable` always did.
    Delete,
    /// Write the saved value back, with its original type.
    Restore(String, u32),
    /// Shell already says what the save says; only the save is left to remove.
    ClearOnly,
    /// Shell is neither us nor the saved value: somebody else changed it. Touch nothing.
    Conflict,
}

/// The exe part of a Shell command: quotes and arguments dropped (`"C:\a b\x.exe" /s` -> `C:\a b\x.exe`).
fn exe_part(cmd: &str) -> &str {
    let cmd = cmd.trim();
    if let Some(rest) = cmd.strip_prefix('"') {
        return rest.split('"').next().unwrap_or(rest);
    }
    match cmd.to_ascii_lowercase().find(".exe") {
        Some(i) => &cmd[..i + 4],
        None => cmd,
    }
}

/// True when a Shell value already means rs-shell: this exe, or another copy of it. Another copy counts,
/// so `--enable` from a moved install never saves rs-shell itself as the "previous" shell to restore.
fn is_self(value: &str, exe: &str) -> bool {
    let norm = |s: &str| exe_part(s).replace('/', "\\").to_lowercase();
    let (value, exe) = (norm(value), norm(exe));
    value == exe || value.rsplit('\\').next() == Some("rs-shell.exe")
}

fn same_value(a: &str, b: &str) -> bool {
    a.trim().to_lowercase() == b.trim().to_lowercase()
}

/// What `--enable` must save before writing Shell, or None to leave the save alone: Shell already is
/// rs-shell, so the save from the first `--enable` is still the one to restore (idempotent).
fn enable_save(current: Option<(&str, u32)>, exe: &str) -> Option<Previous> {
    match current {
        Some((value, _)) if is_self(value, exe) => None,
        Some((value, ty)) => Some(Previous::Value(value.to_string(), ty)),
        None => Some(Previous::Absent),
    }
}

/// What `--disable` should do, given the Shell value now and what `--enable` saved.
fn disable_plan(current: Option<&str>, saved: &Previous, exe: &str) -> Disable {
    let ours = current.is_some_and(|v| is_self(v, exe));
    match saved {
        // Nothing saved (older install): the old behaviour, unless Shell is somebody else's now.
        Previous::NotSaved => if current.is_none() || ours { Disable::Delete } else { Disable::Conflict },
        Previous::Absent => match current {
            None => Disable::ClearOnly,
            Some(_) if ours => Disable::Delete,
            Some(_) => Disable::Conflict,
        },
        Previous::Value(value, ty) => match current {
            Some(_) if ours => Disable::Restore(value.clone(), *ty),
            Some(now) if same_value(now, value) => Disable::ClearOnly,
            _ => Disable::Conflict,
        },
    }
}

/// The Shell value now, with its type; None when there is no value, Err when it is not text
/// (a value we could not save and put back, so neither switch may overwrite it).
fn current_shell() -> Result<Option<(String, u32)>, ()> {
    for (name, ty, data) in reg::values(WINLOGON) {
        if name.eq_ignore_ascii_case("Shell") {
            return reg::text(ty, &data).map(|v| Some((v, ty))).ok_or(());
        }
    }
    Ok(None)
}

fn read_saved() -> Previous {
    // `PreviousShell` wins over the absent flag: a save interrupted between the two writes still reads
    // as the value it had just stored.
    if let Some(value) = reg::get_text(KEY, PREV) {
        let ty = reg::get_dword(KEY, PREV_TYPE).filter(|t| *t == REG_EXPAND_SZ).unwrap_or(REG_SZ);
        Previous::Value(value, ty)
    } else if reg::get_dword(KEY, PREV_ABSENT) == Some(1) {
        Previous::Absent
    } else {
        Previous::NotSaved
    }
}

fn write_saved(saved: &Previous) -> bool {
    match saved {
        Previous::Value(value, ty) => {
            reg::set_text(KEY, PREV, value) && reg::set_dword(KEY, PREV_TYPE, *ty) && reg::delete_value(KEY, PREV_ABSENT)
        }
        Previous::Absent => reg::delete_value(KEY, PREV) && reg::delete_value(KEY, PREV_TYPE) && reg::set_dword(KEY, PREV_ABSENT, 1),
        Previous::NotSaved => true,
    }
}

fn clear_saved() -> bool {
    reg::delete_value(KEY, PREV) && reg::delete_value(KEY, PREV_TYPE) && reg::delete_value(KEY, PREV_ABSENT)
}

/// Writes Winlogon\Shell. REG_EXPAND_SZ goes through reg.exe: `reg::set_text` writes REG_SZ only, and
/// turning an expandable old value into a plain one would stop its %VARS% from expanding.
fn set_shell(value: &str, ty: u32) -> bool {
    if ty != REG_EXPAND_SZ {
        return reg::set_text(WINLOGON, "Shell", value);
    }
    let args = reg::user_args(&["add", WINLOGON, "/v", "Shell", "/t", "REG_EXPAND_SZ", "/d", value, "/f"]);
    Command::new("reg").args(&args).creation_flags(NO_WINDOW).status().is_ok_and(|s| s.success())
}

fn not_text() -> i32 {
    eprintln!("{}", winrust_common::t!("not changed: the current Shell value is not text, so it cannot be saved or compared; nothing changed", "not changed: the current Shell value is not text, so it cannot be saved or compared; nothing changed", tw: "未做變更：目前的 Shell 值不是文字，無法儲存或比對；未做任何變更。", uk: "нічого не змінено: поточне значення Shell не є текстом, тому його неможливо зберегти чи порівняти; нічого не змінено", es: "sin cambios: el valor actual de Shell no es texto, así que no se puede guardar ni comparar; no se cambió nada"));
    1
}

fn write_failed() -> i32 {
    eprintln!("{}", winrust_common::t!("failed to change the Shell value", "failed to change the Shell value", tw: "無法變更 Shell 值", uk: "не вдалося змінити значення Shell", es: "no se pudo cambiar el valor Shell"));
    1
}

/// `rs-shell --enable`: this user's shell from the next sign-in, the replaced value saved first.
pub(crate) fn enable() -> i32 {
    let exe = std::env::current_exe().unwrap_or_default();
    if !find_exe("topbar.exe").exists() {
        eprintln!("{}", winrust_common::tf!("refusing: topbar.exe is not next to {} (no bar = no way to launch anything)", "refusing: topbar.exe is not next to {} (no bar = no way to launch anything)", tw: "無法啟用：在 {} 所在的資料夾中找不到 topbar.exe。若沒有工作列，就無法啟動程式。", uk: "відхилено: topbar.exe не знайдено поруч із {} (без панелі неможливо нічого запустити)", es: "rechazado: topbar.exe no está junto a {} (sin barra no hay forma de iniciar nada)", exe.display()));
        return 1;
    }
    let exe = exe.to_string_lossy().into_owned();
    let current = match current_shell() {
        Ok(current) => current,
        Err(()) => return not_text(),
    };
    // Save first: if that fails, Shell is still untouched. Already rs-shell saves nothing (idempotent),
    // but Shell is still rewritten, so a moved copy points at itself again.
    let save = enable_save(current.as_ref().map(|(v, ty)| (v.as_str(), *ty)), &exe);
    if let Some(previous) = &save {
        if !write_saved(previous) {
            eprintln!("{}", winrust_common::t!("refusing: could not save the current shell value, so nothing was changed", "refusing: could not save the current shell value, so nothing was changed", tw: "無法啟用：無法儲存目前的桌面介面值，因此未做任何變更。", uk: "відхилено: не вдалося зберегти поточне значення оболонки, тому нічого не змінено", es: "rechazado: no se pudo guardar el valor actual del shell, así que no se cambió nada"));
            return 1;
        }
    }
    if !set_shell(&exe, REG_SZ) {
        if save.is_some() {
            clear_saved(); // not enabled after all: no save to restore from
        }
        return write_failed();
    }
    println!("{}", winrust_common::tf!("done: you get rs-shell instead of explorer at the next sign-in.\nundo: rs-shell --disable   (or: reg delete \"{WINLOGON}\" /v Shell /f)", "done: you get rs-shell instead of explorer at the next sign-in.\nundo: rs-shell --disable   (or: reg delete \"{WINLOGON}\" /v Shell /f)", tw: "已完成。下次登入時，將以 rs-shell 取代檔案總管。\n若要還原，請執行 rs-shell --disable（或 reg delete \"{WINLOGON}\" /v Shell /f）", uk: "готово: під час наступного входу замість explorer запуститься rs-shell.\nскасувати: rs-shell --disable   (або: reg delete \"{WINLOGON}\" /v Shell /f)", es: "hecho: al iniciar sesión la próxima vez tendrás rs-shell en lugar de explorer.\ndeshacer: rs-shell --disable   (o: reg delete \"{WINLOGON}\" /v Shell /f)"));
    0
}

/// `rs-shell --disable`: the shell `--enable` replaced comes back; see `disable_plan` for the cases.
pub(crate) fn disable() -> i32 {
    let exe = std::env::current_exe().unwrap_or_default().to_string_lossy().into_owned();
    let current = match current_shell() {
        Ok(current) => current.map(|(v, _)| v),
        Err(()) => return not_text(),
    };
    let saved = read_saved();
    let plan = disable_plan(current.as_deref(), &saved, &exe);
    if plan == Disable::Conflict {
        let no_value = winrust_common::t!("(no Shell value)", "(no Shell value)", tw: "（沒有 Shell 值）", uk: "(немає значення Shell)", es: "(sin valor Shell)");
        let saved_text = match &saved {
            Previous::Value(value, _) => value.as_str(),
            Previous::Absent => no_value,
            Previous::NotSaved => winrust_common::t!("(nothing saved)", "(nothing saved)", tw: "（未儲存任何值）", uk: "(нічого не збережено)", es: "(nada guardado)"),
        };
        eprintln!("{}", winrust_common::tf!("not changed: the current shell is {}, which is neither rs-shell nor the saved previous shell ({}); leaving it as it is", "not changed: the current shell is {}, which is neither rs-shell nor the saved previous shell ({}); leaving it as it is", tw: "未做變更：目前的桌面介面是 {}，既不是 rs-shell，也不是已儲存的先前桌面介面（{}）；保持原樣。", uk: "нічого не змінено: поточна оболонка — {}, це не rs-shell і не збережена попередня оболонка ({}); залишаю як є", es: "sin cambios: el shell actual es {}, que no es rs-shell ni el shell anterior guardado ({}); se deja como está", current.as_deref().unwrap_or(no_value), saved_text));
        return 1;
    }
    // Put Shell back first and only then drop the save: a failed write keeps the save for a retry.
    let written = match &plan {
        Disable::Delete => reg::delete_value(WINLOGON, "Shell"),
        Disable::Restore(value, ty) => set_shell(value, *ty),
        Disable::ClearOnly | Disable::Conflict => true,
    };
    if !written {
        return write_failed();
    }
    if saved != Previous::NotSaved && !clear_saved() {
        eprintln!("{}", winrust_common::t!("done, but the saved previous shell value could not be removed", "done, but the saved previous shell value could not be removed", tw: "已完成，但無法移除已儲存的先前桌面介面值。", uk: "готово, але не вдалося видалити збережене значення попередньої оболонки", es: "hecho, pero no se pudo eliminar el valor guardado del shell anterior"));
        return 1;
    }
    match &saved {
        Previous::Value(value, _) => println!("{}", winrust_common::tf!("done: the previous shell ({}) is back at the next sign-in", "done: the previous shell ({}) is back at the next sign-in", tw: "已完成。下次登入時將還原先前的桌面介面（{}）。", uk: "готово: під час наступного входу повернеться попередня оболонка ({})", es: "hecho: al iniciar sesión la próxima vez volverá el shell anterior ({})", value)),
        _ => println!("{}", winrust_common::t!("done: normal shell at the next sign-in", "done: normal shell at the next sign-in", tw: "已完成。下次登入時會還原 Windows 原有的桌面介面。", uk: "готово: звичайна оболонка під час наступного входу", es: "hecho: shell normal al iniciar sesión la próxima vez")),
    }
    0
}

#[cfg(test)]
mod tests {
    use super::*;

    const EXE: &str = r"C:\WinRust\rs-shell.exe";

    #[test]
    fn enable_saves_the_shell_it_replaces() {
        assert_eq!(enable_save(Some(("explorer.exe", REG_SZ)), EXE), Some(Previous::Value("explorer.exe".into(), REG_SZ)));
        assert_eq!(enable_save(Some((r"C:\Other\shell.exe /x", REG_EXPAND_SZ)), EXE), Some(Previous::Value(r"C:\Other\shell.exe /x".into(), REG_EXPAND_SZ)));
        // No value at all is saved as absent, not left unsaved.
        assert_eq!(enable_save(None, EXE), Some(Previous::Absent));
    }

    #[test]
    fn enable_again_keeps_the_first_save() {
        // Already us, in any spelling or from another copy: the save is not overwritten with ourselves.
        for now in [EXE, r"c:\winrust\RS-SHELL.EXE", r#""C:\WinRust\rs-shell.exe""#, r"D:\moved\rs-shell.exe", "rs-shell.exe"] {
            assert_eq!(enable_save(Some((now, REG_SZ)), EXE), None, "{now}");
        }
        assert!(!is_self(r"C:\WinRust\rs-shell-helper.exe", EXE));
        assert!(!is_self("explorer.exe", EXE));
    }

    #[test]
    fn disable_restores_the_saved_shell() {
        let saved = Previous::Value(r"C:\Other\shell.exe".into(), REG_EXPAND_SZ);
        assert_eq!(disable_plan(Some(EXE), &saved, EXE), Disable::Restore(r"C:\Other\shell.exe".into(), REG_EXPAND_SZ));
        // Already put back by hand: only the save goes.
        assert_eq!(disable_plan(Some(r"c:\other\SHELL.EXE"), &saved, EXE), Disable::ClearOnly);
        // Somebody else's shell now, or none: a conflict, nothing is overwritten.
        assert_eq!(disable_plan(Some("explorer.exe"), &saved, EXE), Disable::Conflict);
        assert_eq!(disable_plan(None, &saved, EXE), Disable::Conflict);
    }

    #[test]
    fn disable_with_absent_or_unsaved_previous() {
        // There was no Shell value before: deleting ours restores exactly that.
        assert_eq!(disable_plan(Some(EXE), &Previous::Absent, EXE), Disable::Delete);
        assert_eq!(disable_plan(None, &Previous::Absent, EXE), Disable::ClearOnly);
        assert_eq!(disable_plan(Some("explorer.exe"), &Previous::Absent, EXE), Disable::Conflict);
        // Nothing saved (older install): the old delete, but another shell is not deleted either.
        assert_eq!(disable_plan(Some(EXE), &Previous::NotSaved, EXE), Disable::Delete);
        assert_eq!(disable_plan(None, &Previous::NotSaved, EXE), Disable::Delete);
        assert_eq!(disable_plan(Some(r"C:\Other\shell.exe"), &Previous::NotSaved, EXE), Disable::Conflict);
    }
}
