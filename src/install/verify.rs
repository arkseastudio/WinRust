//! Post-rollback verification, pure part (also a test target, std + winrust-common only): the caller gathers
//! what is actually on the system now, this decides what still counts as "not back to stock Windows".
//! Only our own traces are problems: a value another program set (its own shell, its own IFEO Debugger,
//! a search service the user had off) is theirs and is never reported as ours to remove.
use winrust_common::{t, tf};

/// What the caller found after a rollback. `None` = absent (or unreadable as absent).
#[derive(Default)]
pub(crate) struct Facts {
    /// WSearch start mode as `sc config` spells it ("disabled", "delayed-auto", ...).
    pub wsearch: Option<String>,
    /// (exe, IFEO Debugger value) for every exe WinRust can redirect.
    pub ifeo: Vec<(String, Option<String>)>,
    /// HKCU Winlogon Shell value.
    pub shell: Option<String>,
    /// Scheduled tasks of ours that still exist, by name.
    pub tasks: Vec<String>,
    /// Plugin folders still on disk, by path.
    pub dirs: Vec<String>,
}

/// A Debugger value WinRust wrote: our task manager, our tools, or the SearchHost block.
pub(crate) fn our_debugger(d: &str) -> bool {
    let d = d.to_lowercase();
    d.contains("rtaskmgr") || d.contains("wintools.exe") || d.trim() == "cmd.exe /c exit"
}

/// A Shell value WinRust wrote (rs-shell as the session shell).
pub(crate) fn our_shell(s: &str) -> bool {
    let s = s.to_lowercase();
    s.contains("rs-shell") || s.contains("rust-explorer")
}

/// Everything that is still not stock Windows, one line each. Empty = the rollback really finished.
pub(crate) fn problems(f: &Facts) -> Vec<String> {
    let mut out = Vec::new();
    if f.wsearch.as_deref() == Some("disabled") {
        out.push(t!("служба Windows Search (WSearch) всё ещё отключена", "the Windows Search service (WSearch) is still disabled", ja: "Windows Search サービス (WSearch) がまだ無効です", pt: "o serviço Pesquisa do Windows (WSearch) ainda está desativado", zh: "Windows Search 服务 (WSearch) 仍处于停用状态", es: "el servicio Búsqueda de Windows (WSearch) sigue desactivado", de: "Der Windows-Suchdienst (WSearch) ist noch deaktiviert", fr: "le service Windows Search (WSearch) est encore désactivé", tr: "Windows Search hizmeti (WSearch) hâlâ devre dışı", tw: "Windows Search 服務 (WSearch) 仍處於停用狀態", uk: "служба Windows Search (WSearch) досі вимкнена").to_string());
    }
    for (exe, d) in &f.ifeo {
        if d.as_deref().is_some_and(our_debugger) {
            out.push(tf!("{exe} всё ещё перенаправлен на WinRust", "{exe} is still redirected to WinRust", ja: "{exe} がまだ WinRust へリダイレクトされています", pt: "{exe} ainda está redirecionado para o WinRust", zh: "{exe} 仍被重定向到 WinRust", es: "{exe} sigue redirigido a WinRust", de: "{exe} wird noch auf WinRust umgeleitet", fr: "{exe} est encore redirigé vers WinRust", tr: "{exe} hâlâ WinRust'a yönlendiriliyor", tw: "{exe} 仍被重新導向到 WinRust", uk: "{exe} досі перенаправлено на WinRust"));
        }
    }
    if f.shell.as_deref().is_some_and(our_shell) {
        out.push(t!("оболочка сеанса всё ещё WinRust, а не Explorer", "the session shell is still WinRust, not Explorer", ja: "セッションのシェルがまだ Explorer ではなく WinRust です", pt: "o shell da sessão ainda é o WinRust, não o Explorer", zh: "会话 shell 仍是 WinRust，而不是 Explorer", es: "el shell de la sesión sigue siendo WinRust, no Explorer", de: "Die Sitzungs-Shell ist noch WinRust, nicht Explorer", fr: "l’interpréteur de session est encore WinRust, pas Explorer", tr: "Oturum kabuğu hâlâ Explorer değil WinRust", tw: "工作階段殼層仍是 WinRust，而不是 Explorer", uk: "оболонка сеансу досі WinRust, а не Explorer").to_string());
    }
    for name in &f.tasks {
        out.push(tf!("задача {name} всё ещё существует", "the {name} task still exists", ja: "{name} タスクがまだ存在します", pt: "a tarefa {name} ainda existe", zh: "{name} 计划任务仍然存在", es: "la tarea {name} sigue existiendo", de: "Die Aufgabe {name} existiert noch", fr: "la tâche {name} existe encore", tr: "{name} görevi hâlâ var", tw: "{name} 排程工作仍然存在", uk: "завдання {name} досі існує"));
    }
    for dir in &f.dirs {
        out.push(tf!("осталась папка {dir}", "the folder {dir} is still there", ja: "フォルダー {dir} が残っています", pt: "a pasta {dir} ainda está lá", zh: "文件夹 {dir} 仍然存在", es: "la carpeta {dir} sigue ahí", de: "Der Ordner {dir} ist noch da", fr: "le dossier {dir} est encore là", tr: "{dir} klasörü hâlâ orada", tw: "資料夾 {dir} 仍然存在", uk: "тека {dir} досі на місці"));
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    fn stock() -> Facts {
        Facts {
            wsearch: Some("delayed-auto".into()),
            ifeo: vec![("taskmgr.exe".into(), None), ("SearchHost.exe".into(), None)],
            shell: None,
            tasks: vec![],
            dirs: vec![],
        }
    }

    #[test]
    fn stock_windows_has_no_problems() {
        assert!(problems(&stock()).is_empty());
        // no WSearch service at all (stripped build) is stock too
        assert!(problems(&Facts { wsearch: None, ..stock() }).is_empty());
        // the user's own shell and another program's Debugger are not ours to report
        let theirs = Facts {
            shell: Some(r"C:\Program Files\Open-Shell\StartMenu.exe".into()),
            ifeo: vec![("taskmgr.exe".into(), Some(r#""C:\Tools\procexp.exe""#.into()))],
            ..stock()
        };
        assert!(problems(&theirs).is_empty());
    }

    #[test]
    fn every_our_trace_is_a_problem() {
        let f = Facts {
            wsearch: Some("disabled".into()),
            ifeo: vec![
                ("taskmgr.exe".into(), Some(r#""C:\Program Files\rtaskmgr\rtaskmgr-win32.exe""#.into())),
                ("SearchHost.exe".into(), Some("cmd.exe /c exit".into())),
                ("notepad.exe".into(), Some(r#""C:\Program Files\wintools\wintools.exe""#.into())),
            ],
            shell: Some(r"C:\Program Files\rust-explorer\rs-shell.exe".into()),
            tasks: vec!["topbar".into()],
            dirs: vec![r"C:\Program Files\topbar".into()],
        };
        assert_eq!(problems(&f).len(), 7);
    }
}
