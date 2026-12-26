use super::*;

/// True when this build may take updates: its own release location and its own signing key. While either is
/// still upstream's, checks refuse instead of letting an upstream release overwrite the fork.
pub(super) fn channel_ready() -> bool {
    guard::channel_ready(BASE, KEY, i18n::install::UPSTREAM_RELEASE_BASE, i18n::install::UPSTREAM_UPDATE_KEY)
}

/// A Windows Update reboot is waiting: applying our own update (or judging the last one) waits for it.
pub(super) fn reboot_pending() -> bool {
    [
        (r"HKLM\SOFTWARE\Microsoft\Windows\CurrentVersion\Component Based Servicing\RebootPending", None),
        (r"HKLM\SOFTWARE\Microsoft\Windows\CurrentVersion\WindowsUpdate\Auto Update\RebootRequired", None),
        (r"HKLM\SYSTEM\CurrentControlSet\Control\Session Manager", Some("PendingFileRenameOperations")),
    ]
    .into_iter()
    .any(|(key, value)| i18n::reg::exists(key, value))
}

fn boot_file() -> PathBuf {
    home().join("boot-state.txt")
}

pub(super) fn boot_state() -> guard::BootState {
    fs::read_to_string(boot_file()).map(|s| guard::parse_boot_state(&s)).unwrap_or_default()
}

fn save_boot_state(s: &guard::BootState) {
    let _ = fs::write(boot_file(), guard::render_boot_state(s));
}

/// An update was just applied: remember it as unproven until a later run of the new build confirms it.
/// The `.old` files stay until then (see `sweep`), so a rollback has something to roll back to.
pub(super) fn mark_pending(version: &str, previous: &str) {
    let mut s = boot_state();
    s.pending = Some(version.to_string());
    s.previous = Some(previous.to_string());
    s.failures = 0;
    save_boot_state(&s);
    log(&format!("autoupdate: {version} applied, waiting for it to prove it starts (previous {previous})"));
}

/// Judges the last applied update at the start of a check. Returns a message when it rolled back.
pub(super) fn judge_pending() -> Option<String> {
    let s = boot_state();
    s.pending.as_ref()?;
    let plugins_done = fs::read_to_string(home().join("plugins.txt")).ok().is_some_and(|p| p.trim() == s.pending.as_deref().unwrap_or_default());
    match guard::boot_action(&s, current(), plugins_done, reboot_pending()) {
        guard::BootAction::Confirm => {
            let done = s.pending.clone().unwrap_or_default();
            save_boot_state(&guard::BootState { confirmed: Some(done.clone()), ..Default::default() });
            log(&format!("autoupdate: {done} confirmed running"));
            None
        }
        guard::BootAction::Wait(failures) => {
            save_boot_state(&guard::BootState { failures, ..s });
            None
        }
        guard::BootAction::Rollback => Some(rollback_update()),
    }
}

/// Puts the previous files back: every target's newest `.old` becomes the exe again, the replaced new file is
/// kept aside as `.bad<seconds>` for diagnosis, and the version markers return to the previous release.
/// Also the manual `autoupdate rollback` command. Running exes can be renamed, so this works live; the
/// restored programs take over from their next start.
pub(crate) fn rollback_update() -> String {
    let s = boot_state();
    let previous = s.previous.clone().unwrap_or_else(|| current().to_string());
    let stamp = now_secs();
    let (mut restored, mut errs) = (vec![], vec![]);
    let names = PAYLOAD.iter().map(|(n, _)| *n).chain(["WinRust.exe"]);
    for name in names {
        for t in targets(name) {
            let Some(old) = swap::newest_old(&t) else { continue };
            let bad = PathBuf::from(format!("{}.bad{stamp}", t.display()));
            let r = fs::rename(&t, &bad).and_then(|_| fs::rename(&old, &t));
            match r {
                Ok(()) => restored.push(name),
                Err(e) => errs.push(format!("{}: {e}", t.display())),
            }
        }
    }
    if restored.is_empty() && errs.is_empty() {
        return t!("нет предыдущей версии, к которой можно вернуться", "no previous version to roll back to", ja: "戻せる前のバージョンがありません", pt: "não há versão anterior para restaurar", zh: "没有可回退的旧版本", es: "no hay versión anterior a la que volver", de: "keine vorherige Version zum Zurückkehren", fr: "aucune version précédente à restaurer", tr: "geri dönülecek önceki sürüm yok", tw: "沒有可回復的舊版本", ko: "되돌릴 이전 버전이 없습니다", uk: "немає попередньої версії, до якої можна повернутися").into();
    }
    let _ = fs::write(version_file(), &previous);
    let _ = fs::write(home().join("plugins.txt"), &previous);
    save_boot_state(&guard::BootState { confirmed: Some(previous.clone()), ..Default::default() });
    sync_arp_version(&previous);
    let msg = tf!("обновление отменено, возвращена версия {previous}", "update rolled back to {previous}", ja: "更新を取り消し、{previous} に戻しました", pt: "atualização revertida para {previous}", zh: "已回退更新，恢复到 {previous}", es: "actualización revertida a {previous}", de: "Update auf {previous} zurückgesetzt", fr: "mise à jour annulée, retour à {previous}", tr: "güncelleme geri alındı, {previous} sürümüne dönüldü", tw: "已回復更新，回到 {previous}", ko: "업데이트를 되돌려 {previous} 버전으로 복원했습니다", uk: "оновлення скасовано, повернуто версію {previous}");
    log(&format!("autoupdate: {msg} (restored: {})", restored.join(", ")));
    if errs.is_empty() { msg } else { format!("{msg}; {}", errs.join("; ")) }
}

/// Copies settings and journals aside before an update replaces exes, one folder per version, newest three
/// kept. Exes themselves are covered by the `.old` files; this covers what an update must never lose and a
/// rollback may want back. A folder for this version already there means the snapshot was taken.
pub(super) fn backup_snapshot(version: &str) {
    let dir = home().join("backups");
    let prefix = format!("{version}-");
    if fs::read_dir(&dir).into_iter().flatten().flatten().any(|e| e.file_name().to_string_lossy().starts_with(&prefix)) {
        return;
    }
    let dst = dir.join(format!("{prefix}{}", now_secs()));
    let mut copied = 0;
    // settings (%ProgramData%\WinRust) and the change journals + version markers in the install home
    for (src, name) in [(program_data().join("WinRust"), "settings"), (home().join("journal"), "journal")] {
        copied += copy_tree(&src, &dst.join(name));
    }
    for f in ["version.txt", "plugins.txt", "boot-state.txt"] {
        if fs::copy(home().join(f), dst.join(f)).is_ok() {
            copied += 1;
        }
    }
    if copied == 0 {
        let _ = fs::remove_dir_all(&dst);
        return;
    }
    log(&format!("autoupdate: settings backup {version} ({copied} files)"));
    let names: Vec<String> = fs::read_dir(&dir).into_iter().flatten().flatten().map(|e| e.file_name().to_string_lossy().into_owned()).collect();
    for name in guard::generations_to_prune(names, 3) {
        let _ = fs::remove_dir_all(dir.join(name));
    }
}

/// Recursive copy, symlinks skipped (a link's target is somebody else's folder), small files only: settings
/// and journals are text; a stray huge file in there is not worth stalling the hourly check for.
fn copy_tree(src: &Path, dst: &Path) -> usize {
    let mut copied = 0;
    for e in fs::read_dir(src).into_iter().flatten().flatten() {
        let (from, to) = (e.path(), dst.join(e.file_name()));
        match e.file_type() {
            Ok(t) if t.is_dir() => copied += copy_tree(&from, &to),
            Ok(t) if t.is_file() && e.metadata().is_ok_and(|m| m.len() <= 4 * 1024 * 1024) => {
                if fs::create_dir_all(dst).is_ok() && fs::copy(&from, &to).is_ok() {
                    copied += 1;
                }
            }
            _ => {}
        }
    }
    copied
}

/// Hourly self-check: replacements a Windows feature update put back to stock are reported (log + update
/// state), never silently re-applied. HKLM only: the watcher runs as SYSTEM, whose HKCU is not the user's.
/// Returns the problems, empty when everything installed is still in effect.
pub(super) fn health_check() -> Vec<String> {
    let ifeo = |exe: &str| {
        let key = format!(r"HKLM\SOFTWARE\Microsoft\Windows NT\CurrentVersion\Image File Execution Options\{exe}");
        reg_str(&key, "Debugger")
    };
    let ours = |exe: &str| ifeo(exe).is_some_and(|d| {
        let d = d.to_lowercase();
        d.contains("rtaskmgr") || d.contains("wintools.exe") || d.trim() == "cmd.exe /c exit"
    });
    let items = vec![
        guard::HealthItem {
            name: "Windows Search".into(),
            expected: prog_dir().join("rs.exe").is_file(),
            present: reg_dword(&svc_key("WSearch"), "Start") == Some(4) && ours("SearchHost.exe"),
        },
        guard::HealthItem { name: "Task Manager".into(), expected: tm_installed(), present: ours("taskmgr.exe") },
        guard::HealthItem {
            name: "Notepad and tools".into(),
            expected: wt_dir().join("wintools.exe").is_file(),
            present: i18n::assoc::WT_REPLACES.into_iter().any(ours),
        },
    ];
    let problems = guard::health_problems(&items);
    if !problems.is_empty() {
        let note = problems.join(" | ");
        let seen = home().join("health-notified.txt");
        if fs::read_to_string(&seen).ok().as_deref() != Some(&note) {
            log(&format!("health check: {note}"));
            save_state(None, &note);
            let _ = fs::write(&seen, &note);
        }
    }
    problems
}
