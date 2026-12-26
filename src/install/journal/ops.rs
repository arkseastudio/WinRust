//! File-backed journal operations and entry playback (also a test target, std + winrust-common only).
use std::{fs, io::Write, path::Path};
use winrust_common::{journal::{Entry, Parsed}, tf};

/// The journal's entries. A final record torn by a power loss is dropped, not an error: it is in
/// `Parsed::dropped_tail` so the caller can warn, and the rest still plays back. A malformed record that ends in
/// a newline, anywhere, is an error naming its line.
pub(crate) fn entries_at(file: &Path) -> Result<Parsed, String> {
    let path = file.display();
    let bytes = fs::read(file).map_err(|e| format!("{path}: {e}"))?;
    winrust_common::journal::parse_recovering(&bytes)
        .map_err(|line| tf!("{path}: повреждена строка журнала {line}", "{path}: invalid journal record on line {line}", ja: "{path}: {line} 行目のジャーナル レコードが無効です", pt: "{path}: registro de diário inválido na linha {line}", zh: "{path}：第 {line} 行的日志记录无效", es: "{path}: registro del diario no válido en la línea {line}", de: "{path}: ungültiger Journaleintrag in Zeile {line}", fr: "{path} : enregistrement de journal invalide à la ligne {line}", tr: "{path}: {line} satırında geçersiz günlük kaydı", tw: "{path}：第 {line} 行的異動日誌記錄無效", uk: "{path}: пошкоджений рядок журналу {line}"))
}

fn cut_file(path: &Path, len: u64) -> Result<(), String> {
    fs::OpenOptions::new().write(true).open(path).and_then(|f| {
        f.set_len(len)?;
        f.sync_all()
    }).map_err(|e| format!("{}: {e}", path.display()))
}

/// Writes `e` down before the change it describes; a value already in the journal keeps its original.
/// Returns the previous file length when a new line was appended, or `None` when `e` was already present.
fn record_entry(path: &Path, e: Entry) -> Result<Option<u64>, String> {
    let parsed = entries_at(path)?;
    // None when `e` is already recorded; the unserializable check runs before the file is touched
    let line = if parsed.entries.iter().any(|x| x.same(&e)) {
        None
    } else {
        Some(e.line().ok_or(tf!("не могу сохранить старое значение: {e:?}", "cannot save the old value: {e:?}", ja: "古い値を保存できません: {e:?}", pt: "não foi possível salvar o valor antigo: {e:?}", zh: "无法保存旧值：{e:?}", es: "no se puede guardar el valor anterior: {e:?}", de: "Der alte Wert kann nicht gespeichert werden: {e:?}", fr: "impossible d’enregistrer l’ancienne valeur : {e:?}", tr: "Eski değer kaydedilemiyor: {e:?}", tw: "無法儲存舊值：{e:?}", uk: "не вдалося зберегти старе значення: {e:?}"))?)
    };
    if parsed.dropped_tail.is_some() {
        // the torn record's change was never made; cut it off so the append does not glue onto the fragment
        cut_file(path, parsed.valid_len as u64)?;
    }
    let Some(line) = line else { return Ok(None) };
    let mut f = fs::OpenOptions::new().append(true).open(path).map_err(|e| format!("{}: {e}", path.display()))?;
    let before = f.metadata().map_err(|e| format!("{}: {e}", path.display()))?.len();
    if let Err(e) = writeln!(f, "{line}").and_then(|_| f.sync_all()) {
        drop(f);
        let _ = cut_file(path, before);
        return Err(format!("{}: {e}", path.display()));
    }
    Ok(Some(before))
}

/// Appends `e` to the journal before running `op`, truncating back to the previous length if `op` fails.
/// A pre-existing entry for the same key or service is never removed when `op` fails.
pub(crate) fn record_and_apply(path: &Path, e: Entry, op: impl FnOnce() -> Result<(), String>) -> Result<(), String> {
    let before = record_entry(path, e)?;
    let res = op();
    if res.is_err() {
        if let Some(len) = before {
            let _ = cut_file(path, len);
        }
    }
    res
}

fn ucpd_soft(name: &str, err: String, on_soft: &mut dyn FnMut(&str, Result<(), String>)) -> Result<(), String> {
    // UCPD denies this cosmetic value: never block uninstall (#299)
    if !name.eq_ignore_ascii_case("SearchboxTaskbarMode") {
        return Err(err);
    }
    on_soft(name, Err(err));
    Ok(())
}

pub(crate) fn restore_with(
    e: &Entry,
    mut run_cmd: impl FnMut(&str, &[&str]) -> Result<(), String>,
    mut read_reg: impl FnMut(&str, &str) -> Result<Option<(String, String)>, String>,
    mut on_soft: impl FnMut(&str, Result<(), String>),
) -> Result<(), String> {
    match e {
        // the change itself may have failed: a value that is not there is already restored
        Entry::Reg { key, name, old: None } => run_cmd("reg", &["delete", key, "/v", name, "/f"]).or_else(|e| {
            if matches!(read_reg(key, name), Ok(None)) {
                Ok(())
            } else {
                ucpd_soft(name, e, &mut on_soft)
            }
        }),
        Entry::Reg { key, name, old: Some((ty, d)) } => run_cmd("reg", &["add", key, "/v", name, "/t", ty, "/d", d, "/f"]).or_else(|e| ucpd_soft(name, e, &mut on_soft)),
        // stripped builds may have lost the service since: nothing to restore
        Entry::Svc { name, mode } => run_cmd("sc.exe", &["config", name, "start=", mode]).or_else(|e| if run_cmd("sc.exe", &["query", name]).is_err() { Ok(()) } else { Err(e) }),
    }
}

/// What playback did: `dropped_tail` is the torn final record that was skipped, so the caller can warn about it.
/// On a restore error the record stays in the journal, so a retry reports it again once the rest goes through.
#[derive(Debug, PartialEq)]
pub(crate) struct Playback {
    pub(crate) dropped_tail: Option<usize>,
}

/// Puts everything back, newest first. Nothing is taken out of the journal here, so a retry can finish.
pub(crate) fn play_back_with(path: &Path, mut restore_entry: impl FnMut(&Entry) -> Result<(), String>) -> Result<Playback, String> {
    let parsed = entries_at(path)?;
    let errs: Vec<String> = parsed.entries.iter().rev().filter_map(|e| restore_entry(e).err()).collect();
    if !errs.is_empty() {
        return Err(errs.join("; "));
    }
    Ok(Playback { dropped_tail: parsed.dropped_tail })
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::path::PathBuf;
    use std::sync::atomic::{AtomicU64, Ordering};

    const SB_KEY: &str = r"HKCU\Software\Microsoft\Windows\CurrentVersion\Search";
    const SH_KEY: &str = r"HKLM\SOFTWARE\Microsoft\Windows NT\CurrentVersion\Image File Execution Options\SearchHost.exe";

    fn temp_journal(content: &str) -> PathBuf {
        static NEXT: AtomicU64 = AtomicU64::new(0);
        let id = NEXT.fetch_add(1, Ordering::Relaxed);
        let path = std::env::temp_dir().join(format!("winrust-install-journal-{}-{id}.txt", std::process::id()));
        fs::write(&path, content).unwrap();
        path
    }

    fn reg(key: &str, name: &str, old: Option<(&str, &str)>) -> Entry {
        Entry::Reg { key: key.into(), name: name.into(), old: old.map(|(t, d)| (t.into(), d.into())) }
    }

    #[test]
    fn restore_old_none_soft_warns_for_searchbox_when_ucpd_blocks_delete() {
        let entry = reg(SB_KEY, "SearchboxTaskbarMode", None);
        let mut warnings = Vec::new();
        let res = restore_with(
            &entry,
            |prog, args| {
                assert_eq!(prog, "reg");
                assert_eq!(args, ["delete", SB_KEY, "/v", "SearchboxTaskbarMode", "/f"]);
                Err("ERROR: Access is denied.".into())
            },
            |_, _| Ok(Some(("REG_DWORD".into(), "0".into()))),
            |what, r| warnings.push((what.to_string(), r)),
        );
        assert_eq!(res, Ok(()));
        assert_eq!(warnings, vec![("SearchboxTaskbarMode".into(), Err("ERROR: Access is denied.".into()))]);

        // Also soft-warns when reg_get itself fails to confirm absence, and matches case-insensitively.
        let mut warnings = Vec::new();
        let res = restore_with(
            &reg(SB_KEY, "searchboxtaskbarmode", None),
            |_, _| Err("denied".into()),
            |_, _| Err("read denied".into()),
            |what, r| warnings.push((what.to_string(), r)),
        );
        assert_eq!(res, Ok(()));
        assert_eq!(warnings, vec![("searchboxtaskbarmode".into(), Err("denied".into()))]);
    }

    #[test]
    fn restore_old_none_succeeds_silently_when_value_is_already_absent() {
        let mut warnings = Vec::new();
        for name in ["SearchboxTaskbarMode", "Debugger"] {
            let entry = reg(SB_KEY, name, None);
            let res = restore_with(
                &entry,
                |_, _| Err("not found".into()),
                |_, _| Ok(None),
                |what, r| warnings.push((what.to_string(), r)),
            );
            assert_eq!(res, Ok(()));
        }
        assert!(warnings.is_empty());
    }

    #[test]
    fn restore_old_none_returns_error_for_other_registry_values() {
        let entry = reg(SH_KEY, "Debugger", None);
        let mut warnings = Vec::new();
        let res = restore_with(
            &entry,
            |_, _| Err("access denied".into()),
            |_, _| Ok(Some(("REG_SZ".into(), "cmd.exe /c exit".into()))),
            |what, r| warnings.push((what.to_string(), r)),
        );
        assert_eq!(res, Err("access denied".into()));
        assert!(warnings.is_empty());

        let res = restore_with(
            &entry,
            |_, _| Err("access denied".into()),
            |_, _| Err("query failed".into()),
            |what, r| warnings.push((what.to_string(), r)),
        );
        assert_eq!(res, Err("access denied".into()));
        assert!(warnings.is_empty());
    }

    #[test]
    fn restore_old_some_soft_warns_only_for_searchbox() {
        let mut warnings = Vec::new();
        let res = restore_with(
            &reg(SB_KEY, "SearchboxTaskbarMode", Some(("REG_DWORD", "2"))),
            |prog, args| {
                assert_eq!(prog, "reg");
                assert_eq!(args, ["add", SB_KEY, "/v", "SearchboxTaskbarMode", "/t", "REG_DWORD", "/d", "2", "/f"]);
                Err("denied".into())
            },
            |_, _| panic!("reg_get must not run on old: Some"),
            |what, r| warnings.push((what.to_string(), r)),
        );
        assert_eq!(res, Ok(()));
        assert_eq!(warnings, vec![("SearchboxTaskbarMode".into(), Err("denied".into()))]);

        let mut warnings = Vec::new();
        let res = restore_with(
            &reg(SH_KEY, "Debugger", Some(("REG_SZ", "old.exe"))),
            |_, _| Err("denied".into()),
            |_, _| panic!("reg_get must not run on old: Some"),
            |what, r| warnings.push((what.to_string(), r)),
        );
        assert_eq!(res, Err("denied".into()));
        assert!(warnings.is_empty());
    }

    #[test]
    fn restore_svc_ignores_missing_service_and_propagates_existing_service_error() {
        let entry = Entry::Svc { name: "WSearch".into(), mode: "delayed-auto".into() };
        assert_eq!(
            restore_with(
                &entry,
                |prog, args| {
                    assert_eq!(prog, "sc.exe");
                    if args[0] == "config" { Err("missing".into()) } else { Err("1060".into()) }
                },
                |_, _| panic!("reg_get must not run for svc"),
                |_, _| panic!("soft must not run for svc"),
            ),
            Ok(())
        );
        assert_eq!(
            restore_with(
                &entry,
                |_, args| if args[0] == "config" { Err("denied".into()) } else { Ok(()) },
                |_, _| panic!("reg_get must not run for svc"),
                |_, _| panic!("soft must not run for svc"),
            ),
            Err("denied".into())
        );
    }

    #[test]
    fn record_and_apply_truncates_newly_appended_line_when_op_fails() {
        let path = temp_journal("");
        let entry = reg(SB_KEY, "SearchboxTaskbarMode", None);
        let err = record_and_apply(&path, entry, || {
            assert_eq!(fs::read_to_string(&path).unwrap(), format!("reg|{SB_KEY}|SearchboxTaskbarMode|-\n"));
            Err("ERROR: Access is denied.".into())
        });
        assert_eq!(err, Err("ERROR: Access is denied.".into()));
        assert_eq!(fs::read_to_string(&path).unwrap(), "");
        let _ = fs::remove_file(path);
    }

    #[test]
    fn record_and_apply_keeps_prior_entries_when_new_entry_op_fails() {
        let first = format!("svc|WSearch|delayed-auto\nreg|{SH_KEY}|Debugger|-\n");
        let path = temp_journal(&first);
        let err = record_and_apply(&path, reg(SB_KEY, "SearchboxTaskbarMode", None), || {
            assert_eq!(fs::read_to_string(&path).unwrap(), format!("{first}reg|{SB_KEY}|SearchboxTaskbarMode|-\n"));
            Err("denied".into())
        });
        assert_eq!(err, Err("denied".into()));
        assert_eq!(fs::read_to_string(&path).unwrap(), first);

        // A later successful write appends cleanly after the preserved entries.
        record_and_apply(&path, reg(SB_KEY, "SearchboxTaskbarMode", Some(("REG_DWORD", "2"))), || Ok(())).unwrap();
        assert_eq!(
            fs::read_to_string(&path).unwrap(),
            format!("{first}reg|{SB_KEY}|SearchboxTaskbarMode|REG_DWORD|2\n")
        );
        let _ = fs::remove_file(path);
    }

    #[test]
    fn record_and_apply_never_deletes_preexisting_entry_when_op_fails() {
        let initial = format!("svc|WSearch|delayed-auto\nreg|{SB_KEY}|SearchboxTaskbarMode|REG_DWORD|2\n");
        let path = temp_journal(&initial);

        // Same registry value (even different casing and new old-value) must not append or truncate on failure.
        let err = record_and_apply(&path, reg(&SB_KEY.to_lowercase(), "searchboxtaskbarmode", None), || {
            assert_eq!(fs::read_to_string(&path).unwrap(), initial);
            Err("denied".into())
        });
        assert_eq!(err, Err("denied".into()));
        assert_eq!(fs::read_to_string(&path).unwrap(), initial);

        // Same service (case-insensitive) must also remain intact on failure.
        let err = record_and_apply(&path, Entry::Svc { name: "wsearch".into(), mode: "disabled".into() }, || {
            Err("sc failed".into())
        });
        assert_eq!(err, Err("sc failed".into()));
        assert_eq!(fs::read_to_string(&path).unwrap(), initial);

        let _ = fs::remove_file(path);
    }

    #[test]
    fn record_and_apply_rejects_unserializable_and_corrupt_journal_before_op() {
        let path = temp_journal("");
        let err = record_and_apply(&path, reg(SH_KEY, "Bad", Some(("REG_BINARY", "00ff"))), || {
            panic!("op must not run when entry cannot be serialized");
        });
        assert!(err.is_err());
        assert_eq!(fs::read_to_string(&path).unwrap(), "");
        let _ = fs::remove_file(path);

        let corrupt = temp_journal("garbage\n");
        let err = record_and_apply(&corrupt, reg(SH_KEY, "Debugger", None), || {
            panic!("op must not run when journal is corrupt");
        });
        assert!(err.is_err());
        assert_eq!(fs::read_to_string(&corrupt).unwrap(), "garbage\n");
        let _ = fs::remove_file(corrupt);
    }

    #[test]
    fn play_back_runs_newest_first_and_completes_when_searchbox_old_none_soft_warns() {
        let content = format!(
            "svc|WSearch|delayed-auto\nreg|{SH_KEY}|Debugger|-\nreg|{SB_KEY}|SearchboxTaskbarMode|-\n"
        );
        let path = temp_journal(&content);
        let mut order = Vec::new();
        let mut warnings = Vec::new();
        play_back_with(&path, |entry| {
            order.push(entry.clone());
            restore_with(
                entry,
                |prog, args| {
                    if prog == "reg" && args.contains(&"SearchboxTaskbarMode") {
                        Err("ERROR: Access is denied.".into())
                    } else {
                        Ok(())
                    }
                },
                |_, _| Ok(Some(("REG_DWORD".into(), "0".into()))),
                |what, r| warnings.push((what.to_string(), r)),
            )
        })
        .unwrap();
        assert_eq!(order, vec![
            reg(SB_KEY, "SearchboxTaskbarMode", None),
            reg(SH_KEY, "Debugger", None),
            Entry::Svc { name: "WSearch".into(), mode: "delayed-auto".into() },
        ]);
        assert_eq!(warnings, vec![("SearchboxTaskbarMode".into(), Err("ERROR: Access is denied.".into()))]);
        let _ = fs::remove_file(path);
    }

    #[test]
    fn play_back_drops_a_torn_final_record_and_reports_it() {
        // power loss mid-append: the last record is cut short and has no terminating newline
        let content = format!("svc|WSearch|delayed-auto\nreg|{SH_KEY}|Debugger|-\nreg|{SB_KEY}|SearchboxTaskbarMode|REG_DWORD|");
        let path = temp_journal(&content);
        let mut order = Vec::new();
        let played = play_back_with(&path, |entry| {
            order.push(entry.clone());
            Ok(())
        })
        .unwrap();
        assert_eq!(order, vec![reg(SH_KEY, "Debugger", None), Entry::Svc { name: "WSearch".into(), mode: "delayed-auto".into() }]);
        assert_eq!(played, Playback { dropped_tail: Some(3) }, "the caller can warn about the dropped record");
        assert_eq!(fs::read_to_string(&path).unwrap(), content, "playback leaves the journal alone for a retry");
        let _ = fs::remove_file(path);
    }

    #[test]
    fn play_back_still_fails_on_a_corrupt_record_that_ends_in_a_newline() {
        // middle record, and final record: a terminating newline means it was fully written, so it is corruption
        for (content, line) in [
            (format!("svc|WSearch|delayed-auto\ngarbage\nreg|{SH_KEY}|Debugger|-\n"), "2"),
            (format!("svc|WSearch|delayed-auto\ngarbage\n"), "2"),
        ] {
            let path = temp_journal(&content);
            let err = play_back_with(&path, |_| panic!("nothing is restored from a corrupt journal")).unwrap_err();
            assert!(err.contains(line), "{err}");
            assert!(err.contains("повреждена"), "tests run in Russian: {err}");
            let _ = fs::remove_file(path);
        }
    }

    #[test]
    fn record_and_apply_cuts_a_torn_tail_before_appending() {
        let path = temp_journal(&format!("svc|WSearch|delayed-auto\nreg|{SB_KEY}|SearchboxTaskbar"));
        record_and_apply(&path, reg(SB_KEY, "SearchboxTaskbarMode", None), || Ok(())).unwrap();
        assert_eq!(
            fs::read_to_string(&path).unwrap(),
            format!("svc|WSearch|delayed-auto\nreg|{SB_KEY}|SearchboxTaskbarMode|-\n"),
            "the fragment is gone, not glued to the new record"
        );
        assert_eq!(entries_at(&path).unwrap().dropped_tail, None);

        // Also when the entry is already recorded and nothing is appended: the fragment is still cut, the op still runs.
        fs::write(&path, format!("reg|{SB_KEY}|SearchboxTaskbarMode|-\nsvc|WSea")).unwrap();
        record_and_apply(&path, reg(SB_KEY, "SearchboxTaskbarMode", Some(("REG_DWORD", "2"))), || Ok(())).unwrap();
        assert_eq!(fs::read_to_string(&path).unwrap(), format!("reg|{SB_KEY}|SearchboxTaskbarMode|-\n"));
        let _ = fs::remove_file(path);
    }
}
