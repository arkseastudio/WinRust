//! What a bar option nobody chose means, kept apart from the settings files so the rule is testable.

use super::*;

/// The options whose unchosen value is the Windows 11 arrangement instead of 0.
pub(crate) const WINDOWS_DEFAULT_OPTS: [Opt; 4] = [Opt::StartFirst, Opt::SearchPill, Opt::NoGear, Opt::NoStore];

/// Written once the one-time migration below has run, so a later reset (which deletes the option
/// files) is not mistaken for an old install and does not resurrect the old arrangement.
pub(crate) const MIGRATION_MARKER: &str = "topbar-win11-defaults.txt";

/// What an option nobody chose means. Most are 0; the Windows 11 bar's own arrangement is the default for
/// these four, so a fresh install (and a reset) starts with Start first, the wide search field, and no
/// settings gear or mod-store banner, as Windows' own taskbar and Start do. An explicit choice is a file
/// with a number in it — including 0, which `set_opt` now writes for these instead of deleting the file —
/// so choosing the old arrangement sticks.
pub(crate) fn opt_default(o: Opt) -> u32 {
    u32::from(matches!(o, Opt::StartFirst | Opt::SearchPill | Opt::NoGear | Opt::NoStore))
}

/// The value an option starts with: the file's number when there is one, the default when there is not.
pub(crate) fn opt_start(o: Opt, file: Option<u32>) -> u32 {
    file.unwrap_or_else(|| opt_default(o))
}

/// The one-time migration from the old defaults, decided from what is on disk. Before these defaults
/// changed, choosing 0 deleted the option file, so "toggled on, then back off" left no file and would
/// read as "never chose" — the new default would silently replace the old arrangement such a user had.
/// Anyone with traces of an earlier topbar run therefore gets the old arrangement written down as an
/// explicit choice for every one of the four they never chose, and the power buttons (shown by default
/// before, hidden now) likewise. A fresh install has no traces and simply gets the new defaults.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct Migration {
    /// Write an explicit 0 for each of `WINDOWS_DEFAULT_OPTS` at this index.
    pub(crate) write_old: [bool; 4],
    /// Write the explicit "show the power buttons" marker.
    pub(crate) show_power: bool,
    /// Record that the migration ran. Always true when the marker was absent; the caller writes it
    /// last, so a crash mid-migration just runs it again (the writes above are idempotent).
    pub(crate) write_marker: bool,
}

pub(crate) fn migration_plan(marker_present: bool, existing_user: bool, chosen: [bool; 4], power_chosen: bool) -> Migration {
    if marker_present {
        return Migration { write_old: [false; 4], show_power: false, write_marker: false };
    }
    let keep_old = existing_user;
    Migration {
        write_old: chosen.map(|c| keep_old && !c),
        show_power: keep_old && !power_chosen,
        write_marker: true,
    }
}

#[cfg(test)]
mod default_tests {
    use super::{migration_plan, opt_default, opt_start};
    use crate::Opt;

    #[test]
    fn unchosen_options_show_the_windows_arrangement() {
        for o in [Opt::StartFirst, Opt::SearchPill, Opt::NoGear, Opt::NoStore] {
            assert_eq!(opt_start(o, None), 1);
            // an explicit 0 is the old arrangement, chosen on purpose: it sticks
            assert_eq!(opt_start(o, Some(0)), 0);
            assert_eq!(opt_start(o, Some(1)), 1);
        }
        assert_eq!(opt_default(Opt::NoSearch), 0);
        assert_eq!(opt_start(Opt::NoSearch, None), 0);
    }

    #[test]
    fn fresh_install_gets_new_defaults_and_only_the_marker() {
        let p = migration_plan(false, false, [false; 4], false);
        assert_eq!(p.write_old, [false; 4]);
        assert!(!p.show_power);
        assert!(p.write_marker);
    }

    #[test]
    fn existing_user_keeps_the_old_arrangement_where_nothing_was_chosen() {
        // toggled on then back off in the old version: no files, but traces of the old run exist
        let p = migration_plan(false, true, [false; 4], false);
        assert_eq!(p.write_old, [true; 4]);
        assert!(p.show_power);
        assert!(p.write_marker);
    }

    #[test]
    fn existing_choices_are_never_overwritten() {
        let p = migration_plan(false, true, [true, false, true, false], true);
        assert_eq!(p.write_old, [false, true, false, true]);
        assert!(!p.show_power);
    }

    #[test]
    fn migration_runs_once_so_a_reset_keeps_the_new_defaults() {
        let p = migration_plan(true, true, [false; 4], false);
        assert_eq!(p.write_old, [false; 4]);
        assert!(!p.show_power);
        assert!(!p.write_marker);
    }
}
