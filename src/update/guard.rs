//! Pure decisions for update safety (also a test target, std + winrust-common only): whether this build may
//! take updates at all, whether a freshly applied update has proven it starts, and whether the replacements
//! WinRust installed are still in place after a Windows feature update. The caller gathers the facts.

/// True only with the fork's own release location and signing key. While either is still upstream's, an
/// upstream release would silently overwrite the fork, so updates stay off.
pub(crate) fn channel_ready(base: &str, key: &str, upstream_base: &str, upstream_key: &str) -> bool {
    let key = key.trim();
    base != upstream_base && key != upstream_key && key.len() == 64 && key.bytes().all(|b| b.is_ascii_hexdigit())
}

/// `boot-state.txt` in the install home: what the last update left behind for the next runs to judge.
#[derive(Debug, Default, PartialEq, Eq)]
pub(crate) struct BootState {
    /// Version that was applied but has not yet proven it starts.
    pub pending: Option<String>,
    /// Version before `pending`, the one a rollback returns to.
    pub previous: Option<String>,
    /// Last version that proved it starts.
    pub confirmed: Option<String>,
    /// Consecutive checks that could not confirm `pending`.
    pub failures: u32,
}

pub(crate) fn parse_boot_state(text: &str) -> BootState {
    let mut s = BootState::default();
    for line in text.lines() {
        let Some((k, v)) = line.split_once('=') else { continue };
        let v = v.trim();
        match k.trim() {
            "pending" if !v.is_empty() => s.pending = Some(v.to_string()),
            "previous" if !v.is_empty() => s.previous = Some(v.to_string()),
            "confirmed" if !v.is_empty() => s.confirmed = Some(v.to_string()),
            "failures" => s.failures = v.parse().unwrap_or(0),
            _ => {}
        }
    }
    s
}

pub(crate) fn render_boot_state(s: &BootState) -> String {
    let mut out = String::new();
    for (k, v) in [("pending", &s.pending), ("previous", &s.previous), ("confirmed", &s.confirmed)] {
        if let Some(v) = v {
            out.push_str(&format!("{k}={v}\n"));
        }
    }
    out.push_str(&format!("failures={}\n", s.failures));
    out
}

#[derive(Debug, PartialEq, Eq)]
pub(crate) enum BootAction {
    /// The running build is the pending one and its plugins are applied: the update is good.
    Confirm,
    /// Not proven yet, but not condemned either: keep the old files, count this check, look again next hour.
    Wait(u32),
    /// The pending version never showed up as the running one: put the previous files back.
    Rollback,
}

/// One slow or interrupted start must not condemn an update, and a Windows Update reboot in progress must
/// not count against it at all. Two unconfirmed checks in a row (the watcher runs hourly) roll back.
pub(crate) fn boot_action(s: &BootState, running: &str, plugins_done: bool, reboot_pending: bool) -> BootAction {
    let Some(pending) = &s.pending else { return BootAction::Confirm };
    if pending == running && plugins_done {
        return BootAction::Confirm;
    }
    if reboot_pending {
        return BootAction::Wait(s.failures);
    }
    // The new exe runs but its plugins are not applied yet: stage 2 retries every run, give it more room.
    let limit = if pending == running { 4 } else { 2 };
    let failures = s.failures + 1;
    if failures >= limit { BootAction::Rollback } else { BootAction::Wait(failures) }
}

/// One replacement WinRust installed, as found by the hourly self-check.
pub(crate) struct HealthItem {
    /// Display name for the notice.
    pub name: String,
    /// The plugin that owns it is installed, so the replacement should be there.
    pub expected: bool,
    /// The replacement is actually in place.
    pub present: bool,
}

/// Replacements a Windows feature update quietly put back to stock. These are reported, never silently
/// re-applied: re-applying is the person's choice (reinstall the plugin, or leave stock Windows).
pub(crate) fn health_problems(items: &[HealthItem]) -> Vec<String> {
    items.iter().filter(|i| i.expected && !i.present).map(|i| {
        winrust_common::tf!("{}: Windows вернул стандартную настройку, замена WinRust больше не действует", "{}: Windows put the stock setting back, the WinRust replacement is no longer in effect", ja: "{}: Windows が標準設定に戻したため、WinRust の置き換えは効いていません", pt: "{}: o Windows restaurou a configuração padrão; a substituição do WinRust não está mais ativa", zh: "{}：Windows 已恢复默认设置，WinRust 的替换不再生效", es: "{}: Windows restauró el ajuste estándar; el reemplazo de WinRust ya no está activo", de: "{}: Windows hat die Standardeinstellung wiederhergestellt, der WinRust-Ersatz wirkt nicht mehr", fr: "{} : Windows a rétabli le réglage standard, le remplacement WinRust ne s’applique plus", tr: "{}: Windows standart ayarı geri getirdi, WinRust değişimi artık geçerli değil", tw: "{}：Windows 已恢復預設設定，WinRust 的取代不再生效", ko: "{}: Windows가 기본 설정으로 되돌려 WinRust 교체가 더 이상 적용되지 않습니다", uk: "{}: Windows повернув стандартне налаштування, заміна WinRust більше не діє", i.name)
    }).collect()
}

/// Backup folders to delete so only the newest `keep` generations stay. Names sort oldest first
/// (`<version>-<unix seconds>`), so the answer is a prefix of the sorted list.
pub(crate) fn generations_to_prune(mut names: Vec<String>, keep: usize) -> Vec<String> {
    names.sort();
    let excess = names.len().saturating_sub(keep);
    names.into_iter().take(excess).collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    const UP_BASE: &str = "https://github.com/HuhDept/WinRust/releases";
    const UP_KEY: &str = "2ffea97da86e818345b090cd5e3e13da95b39e8ef505266a60831aabb0ab1959";

    #[test]
    fn upstream_channel_is_refused() {
        let own = "b".repeat(64);
        assert!(channel_ready("https://github.com/arkseastudio/WinRust/releases", &own, UP_BASE, UP_KEY));
        assert!(!channel_ready(UP_BASE, &own, UP_BASE, UP_KEY));
        assert!(!channel_ready("https://example.invalid/releases", UP_KEY, UP_BASE, UP_KEY));
        assert!(!channel_ready("https://example.invalid/releases", "xyz", UP_BASE, UP_KEY));
    }

    #[test]
    fn boot_state_roundtrips_and_tolerates_junk() {
        let s = BootState { pending: Some("v0.9.0".into()), previous: Some("v0.8.9".into()), confirmed: None, failures: 1 };
        assert_eq!(parse_boot_state(&render_boot_state(&s)), s);
        assert_eq!(parse_boot_state("nonsense\npending=\nfailures=x\n"), BootState::default());
        assert_eq!(parse_boot_state(""), BootState::default());
    }

    fn pending(failures: u32) -> BootState {
        BootState { pending: Some("v0.9.0".into()), previous: Some("v0.8.9".into()), confirmed: Some("v0.8.9".into()), failures }
    }

    #[test]
    fn a_started_update_confirms_and_a_missing_one_rolls_back_after_two_checks() {
        assert_eq!(boot_action(&BootState::default(), "v0.8.9", true, false), BootAction::Confirm);
        assert_eq!(boot_action(&pending(0), "v0.9.0", true, false), BootAction::Confirm);
        assert_eq!(boot_action(&pending(0), "v0.8.9", true, false), BootAction::Wait(1), "one slow start is not a verdict");
        assert_eq!(boot_action(&pending(1), "v0.8.9", true, false), BootAction::Rollback);
    }

    #[test]
    fn reboot_pending_never_counts_against_an_update() {
        assert_eq!(boot_action(&pending(1), "v0.8.9", true, true), BootAction::Wait(1));
        assert_eq!(boot_action(&pending(3), "v0.9.0", false, true), BootAction::Wait(3));
    }

    #[test]
    fn plugins_still_applying_get_more_room_than_a_missing_exe() {
        assert_eq!(boot_action(&pending(2), "v0.9.0", false, false), BootAction::Wait(3));
        assert_eq!(boot_action(&pending(3), "v0.9.0", false, false), BootAction::Rollback);
    }

    #[test]
    fn health_reports_only_expected_and_missing() {
        let items = vec![
            HealthItem { name: "taskmgr".into(), expected: true, present: false },
            HealthItem { name: "search".into(), expected: true, present: true },
            HealthItem { name: "shell".into(), expected: false, present: false },
        ];
        let p = health_problems(&items);
        assert_eq!(p.len(), 1);
        assert!(p[0].contains("taskmgr"));
        assert!(health_problems(&[]).is_empty());
    }

    #[test]
    fn backup_generations_keep_the_newest_three() {
        let names = vec!["v3-300".into(), "v1-100".into(), "v2-200".into(), "v4-400".into()];
        assert_eq!(generations_to_prune(names, 3), vec!["v1-100".to_string()]);
        assert!(generations_to_prune(vec!["v1-100".into()], 3).is_empty());
    }
}
