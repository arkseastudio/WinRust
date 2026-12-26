use super::*;
use winrust_common::assoc::{PV_APP, PV_EXTS, PV_PROG};

pub(crate) fn st_install() -> Result<(), String> {
    let r = tool_install("rust-settings.exe", &st_dir(), Some("WinRust Settings")).and_then(|_| tool_install("rs-wallpaper.exe", &st_dir(), None));
    // the update ended a playing video wallpaper: start it again (it exits at once when none is chosen)
    let player = st_dir().join("rs-wallpaper.exe");
    if player.is_file() {
        let _ = winrust_common::launch::executable_args(&player, &[]);
    }
    // replacing the exe ended the night-light helper (same exe), and the filter then went away for good at the next game or
    // sleep. Only while it is on: a helper started with the filter off puts neutral colours over a calibrated screen.
    let exe = st_dir().join("rust-settings.exe");
    if exe.is_file() && reg_dword(r"HKCU\Software\WinRust\NightLight", "Kelvin").is_some_and(|k| k > 0) {
        let _ = winrust_common::launch::executable_args(&exe, &["--nightlight"]);
    }
    r
}

pub(crate) fn st_uninstall() -> Result<(), String> {
    i18n::proc::kill_exe(&st_dir().join("rs-wallpaper.exe"));
    let _ = run("reg", &["delete", r"HKCU\Software\Microsoft\Windows\CurrentVersion\Run", "/v", "WinRustWallpaper", "/f"]);
    tool_remove("rust-settings.exe", &st_dir(), Some("WinRust Settings")); // also ends the night-light helper (same exe)
    // what the night-light switch left for the user: its autostart value and its setting
    let _ = run("reg", &["delete", r"HKCU\Software\Microsoft\Windows\CurrentVersion\Run", "/v", "WinRustNightLight", "/f"]);
    let _ = run("reg", &["delete", r"HKCU\Software\WinRust\NightLight", "/f"]);
    // right-click menu entries turned off in Settings (data "WinRust") come back; the user's own blocks stay
    let blocked = r"HKCU\Software\Microsoft\Windows\CurrentVersion\Shell Extensions\Blocked";
    if let Ok(list) = out("reg", &["query", blocked, "/f", "WinRust", "/d", "/e"]) {
        for id in list.lines().filter_map(|l| l.split_whitespace().next()).filter(|id| id.starts_with('{')) {
            let _ = run("reg", &["delete", blocked, "/v", id, "/f"]);
        }
    }
    Ok(())
}

pub(crate) fn ks_install() -> Result<(), String> {
    tool_install("rust-shortcuts.exe", &ks_dir(), Some("WinRust Shortcuts"))
}

pub(crate) fn ks_uninstall() -> Result<(), String> {
    tool_remove("rust-shortcuts.exe", &ks_dir(), Some("WinRust Shortcuts"));
    Ok(())
}

/// rust-explorer as a plain file manager next to the Windows taskbar (#196): nothing replaced, no topbar needed.
/// The copy has its own name: installing or removing it must not end the rust-explorer that is the shell.
pub(crate) fn files_dir() -> PathBuf {
    program_files().join("winrust-files")
}

pub(crate) const FILES_EXE: &str = "rs-files.exe";

pub(crate) fn files_install() -> Result<(), String> {
    with_payload(&["rust-explorer.exe"], |d| {
        let dst = files_dir().join(FILES_EXE);
        i18n::proc::kill_exe(&dst);
        fs::create_dir_all(files_dir()).map_err(|e| e.to_string())?;
        put(&d.join("rust-explorer.exe"), &dst)?;
        soft("WinRust Explorer", shortcut(&start_lnk("WinRust Explorer"), &dst, ""));
        Ok(())
    })
}

pub(crate) fn files_uninstall() -> Result<(), String> {
    tool_remove(FILES_EXE, &files_dir(), Some("WinRust Explorer"));
    Ok(())
}

/// Also moves an old install out of the real WizTree's folder: the shortcut then points at the new place.
pub(crate) fn wz_install() -> Result<(), String> {
    tool_install("wiztree.exe", &wz_dir(), Some("WinRust Disk"))?;
    wz_drop_old();
    Ok(())
}

pub(crate) fn wz_uninstall() -> Result<(), String> {
    tool_remove("wiztree.exe", &wz_dir(), Some("WinRust Disk"));
    wz_drop_old();
    Ok(())
}

/// "Open with" entry and a Default apps entry; the default itself stays the user's choice (Windows does not allow setting it from code).
pub(crate) fn pv_install() -> Result<(), String> {
    tool_install("photoview.exe", &pv_dir(), Some("Photo viewer"))?;
    let exe = pv_dir().join("photoview.exe").display().to_string().replace('\\', r"\\");
    let mut reg = format!(
        "Windows Registry Editor Version 5.00\r\n\r\n[HKEY_LOCAL_MACHINE\\SOFTWARE\\Classes\\{PV_PROG}]\r\n@=\"Picture\"\r\n\r\n[HKEY_LOCAL_MACHINE\\SOFTWARE\\Classes\\{PV_PROG}\\shell\\open\\command]\r\n@=\"\\\"{exe}\\\" \\\"%1\\\"\"\r\n\r\n\
         [HKEY_LOCAL_MACHINE\\SOFTWARE\\WinRust\\PhotoView\\Capabilities]\r\n\"ApplicationName\"=\"{PV_APP}\"\r\n\"ApplicationDescription\"=\"Fast picture viewer\"\r\n\r\n[HKEY_LOCAL_MACHINE\\SOFTWARE\\WinRust\\PhotoView\\Capabilities\\FileAssociations]\r\n"
    );
    for e in PV_EXTS {
        reg += &format!("\".{e}\"=\"{PV_PROG}\"\r\n");
    }
    reg += &format!("\r\n[HKEY_LOCAL_MACHINE\\SOFTWARE\\RegisteredApplications]\r\n\"{PV_APP}\"=\"SOFTWARE\\\\WinRust\\\\PhotoView\\\\Capabilities\"\r\n");
    for e in PV_EXTS {
        reg += &format!("\r\n[HKEY_LOCAL_MACHINE\\SOFTWARE\\Classes\\.{e}\\OpenWithProgids]\r\n\"{PV_PROG}\"=hex(0):\r\n");
    }
    // the .reg lives in Program Files (admin-only), not %TEMP%
    let f = pv_dir().join("register.reg");
    fs::write(&f, reg).map_err(|e| format!("{}: {e}", f.display()))?;
    let r = run("reg", &["import", &f.display().to_string()]);
    let _ = fs::remove_file(&f);
    r
}

pub(crate) fn pv_uninstall() -> Result<(), String> {
    for e in PV_EXTS {
        let _ = run("reg", &["delete", &format!(r"HKLM\SOFTWARE\Classes\.{e}\OpenWithProgids"), "/v", PV_PROG, "/f"]);
    }
    let _ = run("reg", &["delete", r"HKLM\SOFTWARE\RegisteredApplications", "/v", PV_APP, "/f"]);
    let _ = run("reg", &["delete", &format!(r"HKLM\SOFTWARE\Classes\{PV_PROG}"), "/f"]);
    let _ = run("reg", &["delete", r"HKLM\SOFTWARE\WinRust\PhotoView", "/f"]);
    tool_remove("photoview.exe", &pv_dir(), Some("Photo viewer"));
    Ok(())
}

/// The restore point for this run failed: `install_plugin` records the outcome, for every plugin of the run.
fn no_restore_point() -> bool {
    restore_point_failed()
}

/// Installing = applying: debloat.exe --apply writes an undo file first, uninstalling plays it back.
pub(crate) fn db_install() -> Result<(), String> {
    let no_point = no_restore_point();
    tool_install("debloat.exe", &db_dir(), None)?;
    if no_point {
        WARN.lock().unwrap().push(tf!("debloat: точка восстановления не создана, а службы, задачи и политики сейчас будут отключены и заданы для всей системы; старые значения сохраняются и удаление debloat их вернёт, но точки восстановления для отката нет", "debloat: no restore point was created, and services, tasks and policies are about to be turned off and set system-wide; the old values are saved and uninstalling debloat puts them back, but there is no restore point to fall back on", ja: "debloat: 復元ポイントが作成されていないまま、サービス・タスク・ポリシーをシステム全体で無効化・設定します。元の値は保存され、debloat をアンインストールすると戻りますが、頼れる復元ポイントはありません", pt: "debloat: nenhum ponto de restauração foi criado, e serviços, tarefas e políticas serão desativados e definidos em todo o sistema; os valores antigos são salvos e desinstalar o debloat os restaura, mas não há ponto de restauração para voltar", zh: "debloat：未创建还原点，而服务、任务和策略即将被全系统停用和设置；旧值会被保存，卸载 debloat 会将其还原，但没有可依靠的还原点", es: "debloat: no se creó el punto de restauración, y los servicios, tareas y políticas se van a desactivar y aplicar en todo el sistema; los valores antiguos se guardan y desinstalar debloat los restaura, pero no hay punto de restauración al que volver", de: "debloat: Es wurde kein Wiederherstellungspunkt erstellt, und Dienste, Aufgaben und Richtlinien werden jetzt systemweit deaktiviert und gesetzt; die alten Werte werden gespeichert und das Deinstallieren von debloat stellt sie wieder her, aber es gibt keinen Wiederherstellungspunkt als Rückhalt", fr: "debloat : aucun point de restauration n’a été créé, et les services, tâches et stratégies vont être désactivés et appliqués à tout le système ; les anciennes valeurs sont enregistrées et la désinstallation de debloat les rétablit, mais il n’y a pas de point de restauration en secours", tr: "debloat: geri yükleme noktası oluşturulmadı ve hizmetler, görevler ve ilkeler şimdi sistem genelinde kapatılıp ayarlanacak; eski değerler kaydedilir ve debloat kaldırılınca geri gelir, ancak dayanılacak bir geri yükleme noktası yok", tw: "debloat：未建立還原點，而服務、工作和原則即將在整個系統中停用和設定；舊值會被保存，解除安裝 debloat 會將其還原，但沒有可依靠的還原點", uk: "debloat: точку відновлення не створено, а служби, завдання й політики зараз буде вимкнено та задано для всієї системи; старі значення зберігаються і видалення debloat їх поверне, але точки відновлення для відкату немає"));
    }
    out(&db_dir().join("debloat.exe").display().to_string(), &["--apply"]).map(|_| ())
}

pub(crate) fn db_uninstall() -> Result<(), String> {
    let exe = db_dir().join("debloat.exe");
    if exe.is_file() {
        out(&exe.display().to_string(), &["--undo"])?; // on failure the exe and the undo file stay, so it can be repeated
    } else if debloat_undo() {
        // the exe is gone (an antivirus took it) but its changes are still applied: the bundled copy undoes them
        with_payload(&["debloat.exe"], |d| out(&d.join("debloat.exe").display().to_string(), &["--undo"]).map(|_| ()))?;
    }
    tool_remove("debloat.exe", &db_dir(), None);
    Ok(())
}

/// Installing = removing: purge.exe --apply deletes the bundled apps and telemetry tasks FOR GOOD. Uninstalling only deletes
/// purge.exe itself; there is nothing to put back. OneDrive and Edge are not part of it (`purge.exe --apply --onedrive --edge`).
pub(crate) fn pu_install() -> Result<(), String> {
    let update = pu_dir().join("purge.exe").is_file();
    let no_point = !update && no_restore_point();
    tool_install("purge.exe", &pu_dir(), None)?;
    // an update only replaces the exe: removing apps again would take the ones the person has reinstalled since
    if update {
        return Ok(());
    }
    let exe = pu_dir().join("purge.exe").display().to_string();
    // List first: purge.exe with no arguments changes nothing and exits non-zero when it cannot list the apps.
    // No list, no removal: the error rolls purge.exe back, so installing again retries the whole thing instead
    // of leaving purge marked installed with the apps still there.
    let list = out(&exe, &[]).map_err(|e| tf!("purge: не удалось получить список удаления, ничего не удалено: {e}", "purge: could not get the removal list, nothing was removed: {e}", ja: "purge: 削除対象の一覧を取得できなかったため、何も削除していません: {e}", pt: "purge: não foi possível obter a lista de remoção, nada foi removido: {e}", zh: "purge：无法获取移除清单，未移除任何内容：{e}", es: "purge: no se pudo obtener la lista de eliminación, no se quitó nada: {e}", de: "purge: Die Liste der zu entfernenden Elemente konnte nicht abgerufen werden, nichts wurde entfernt: {e}", fr: "purge : impossible d’obtenir la liste des éléments à supprimer, rien n’a été supprimé : {e}", tr: "purge: kaldırma listesi alınamadı, hiçbir şey kaldırılmadı: {e}", tw: "purge：無法取得移除清單，未移除任何項目：{e}", uk: "purge: не вдалося отримати список видалення, нічого не видалено: {e}"))?;
    log(t!("purge: список к безвозвратному удалению, записан до удаления:", "purge: list for irreversible removal, recorded before removing:", ja: "purge: 不可逆に削除する対象の一覧です。削除前に記録しました:", pt: "purge: lista para remoção irreversível, registrada antes de remover:", zh: "purge：不可逆移除的清单，已在移除前记录：", es: "purge: lista para la eliminación irreversible, registrada antes de eliminar:", de: "purge: Liste für die unwiderrufliche Entfernung, vor dem Entfernen aufgezeichnet:", fr: "purge : liste pour la suppression irréversible, enregistrée avant la suppression :", tr: "purge: geri alınamaz kaldırma listesi, kaldırmadan önce kaydedildi:", tw: "purge：不可逆移除的清單，已在移除前記錄：", uk: "purge: список до безповоротного видалення, записаний до видалення:"));
    for line in list.lines() {
        log(&format!("purge: {line}"));
    }
    // the list indents every entry and its count line by two spaces
    let entries = list.lines().filter(|l| l.starts_with("  ")).count().saturating_sub(1);
    let mut warn = tf!("purge: НЕОБРАТИМО удаляет приложения для всех пользователей и из образа, а также задачи телеметрии (записей в списке: {entries}); удаление purge приложения не вернёт, список записан в install.log", "purge: IRREVERSIBLY removes apps for all users and from the image, and the telemetry tasks ({entries} entries listed); uninstalling purge does not bring the apps back, the list is recorded in install.log", ja: "purge: アプリをすべてのユーザーとイメージから、テレメトリ タスクとともに不可逆に削除します (一覧 {entries} 件)。purge をアンインストールしてもアプリは戻りません。一覧は install.log に記録しました", pt: "purge: remove IRREVERSIVELMENTE os aplicativos para todos os usuários e da imagem, e as tarefas de telemetria ({entries} entradas listadas); desinstalar o purge não traz os aplicativos de volta, a lista está registrada no install.log", zh: "purge：不可逆地对所有用户并从镜像中移除应用，以及遥测任务（清单 {entries} 项）；卸载 purge 不会让应用回来，清单已记录在 install.log 中", es: "purge: elimina IRREVERSIBLEMENTE las aplicaciones para todos los usuarios y de la imagen, y las tareas de telemetría ({entries} entradas en la lista); desinstalar purge no devuelve las aplicaciones, la lista está registrada en install.log", de: "purge: entfernt Apps UNWIDERRUFLICH für alle Benutzer und aus dem Image, sowie die Telemetrieaufgaben ({entries} Einträge in der Liste); das Deinstallieren von purge bringt die Apps nicht zurück, die Liste ist in install.log aufgezeichnet", fr: "purge : supprime IRRÉVERSIBLEMENT les applications pour tous les utilisateurs et de l’image, ainsi que les tâches de télémétrie ({entries} entrées dans la liste) ; désinstaller purge ne ramène pas les applications, la liste est enregistrée dans install.log", tr: "purge: uygulamaları tüm kullanıcılar için ve görüntüden, telemetri görevleriyle birlikte GERİ ALINAMAZ şekilde kaldırır (listede {entries} girdi); purge kaldırmak uygulamaları geri getirmez, liste install.log dosyasına kaydedildi", tw: "purge：不可逆地對所有使用者並從映像中移除應用程式，以及遙測工作（清單 {entries} 項）；解除安裝 purge 不會讓應用程式回來，清單已記錄在 install.log 中", uk: "purge: БЕЗПОВОРОТНО видаляє програми для всіх користувачів і з образу, а також завдання телеметрії (записів у списку: {entries}); видалення purge програми не поверне, список записано в install.log");
    if no_point {
        warn.push_str(t!("; точки восстановления нет: откатиться некуда", "; there is no restore point to fall back on", ja: "。頼れる復元ポイントもありません", pt: "; não há ponto de restauração para voltar", zh: "；没有可依靠的还原点", es: "; no hay punto de restauración al que volver", de: "; es gibt keinen Wiederherstellungspunkt als Rückhalt", fr: " ; il n’y a pas de point de restauration en secours", tr: "; dayanılacak bir geri yükleme noktası yok", tw: "；沒有可依靠的還原點", uk: "; точки відновлення немає: відкотитися нікуди"));
    }
    WARN.lock().unwrap().push(warn);
    // Windows refuses some apps on some builds (#296). What is gone is gone: a rollback would only take purge.exe away
    soft("purge", out(&exe, &["--apply"]).map(|_| ()));
    Ok(())
}

pub(crate) fn pu_uninstall() -> Result<(), String> {
    tool_remove("purge.exe", &pu_dir(), None);
    Ok(())
}
