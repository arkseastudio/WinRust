//! Copies an unpacked plugin exe into place, atomically: the new exe is staged next to the destination, synced,
//! and renamed in, so a power cut or a failed copy never leaves a half-written or missing installed exe.
//! Also a test target (std and the t!/tf! texts only).
use std::{fs, io, path::{Path, PathBuf}, sync::atomic::{AtomicU64, Ordering}, thread, time::{Duration, SystemTime, UNIX_EPOCH}};
use winrust_common::tf;

/// The unpacked exe is still there. An antivirus may delete it between unpacking and copying; the copy would then fail
/// with "cannot find the file" next to the destination's name, as if the installed program were missing.
pub(crate) fn staged(src: &Path) -> Result<(), String> {
    if src.is_file() {
        return Ok(());
    }
    Err(tf!("{}: распакованного файла нет, возможно, его удалил антивирус", "{}: the unpacked file is gone, an antivirus may have removed it", ja: "{}: 展開したファイルがありません。ウイルス対策ソフトが削除した可能性があります", pt: "{}: o arquivo descompactado sumiu; talvez um antivírus o tenha removido", zh: "{}：解压的文件不见了，可能已被杀毒软件删除", es: "{}: el archivo desempaquetado ya no está; puede que un antivirus lo haya eliminado", de: "{}: Die entpackte Datei fehlt; möglicherweise hat ein Antivirenprogramm sie entfernt", fr: "{} : le fichier décompressé a disparu ; un antivirus l’a peut-être supprimé", tr: "{}: çıkarılan dosya yok; bir antivirüs programı onu silmiş olabilir", tw: "{}：解壓縮的檔案不見了，可能已被防毒軟體刪除", uk: "{}: розпакованого файлу немає, можливо, його видалив антивірус", src.display()))
}

static NEXT: AtomicU64 = AtomicU64::new(0);

fn unique() -> u64 {
    NEXT.fetch_add(1, Ordering::Relaxed)
}

/// Removes a staged or replaced file; the staged copy may carry the source's read-only flag, which blocks removal.
fn discard(p: &Path) {
    if fs::remove_file(p).is_err() {
        if let Ok(m) = fs::metadata(p) {
            let mut perm = m.permissions();
            perm.set_readonly(false);
            let _ = fs::set_permissions(p, perm);
            let _ = fs::remove_file(p);
        }
    }
}

/// Copies `src` to a fresh file in the destination's folder and syncs it, so the rename in `move_in` is the only
/// step that touches the installed exe. The name cannot collide with another staging (pid and counter, created
/// with `create_new`) and ends in `.exe.new`, so the update sweep removes a leftover after a power cut.
fn stage(src: &Path, dir: &Path, name: &str) -> io::Result<PathBuf> {
    loop {
        let tmp = dir.join(format!("{name}.{}-{}.exe.new", std::process::id(), unique()));
        let mut out = match fs::OpenOptions::new().write(true).create_new(true).open(&tmp) {
            Ok(f) => f,
            Err(e) if e.kind() == io::ErrorKind::AlreadyExists => continue,
            Err(e) => return Err(e),
        };
        let copied = (|| {
            let mut inp = fs::File::open(src)?;
            io::copy(&mut inp, &mut out)?;
            out.set_permissions(inp.metadata()?.permissions())?; // what fs::copy would have carried over
            out.sync_all()
        })();
        drop(out);
        match copied {
            Ok(()) => return Ok(tmp),
            Err(e) => {
                discard(&tmp);
                return Err(e);
            }
        }
    }
}

/// Renames the staged exe in. A running exe cannot be overwritten but can be renamed, so the old one is first
/// renamed aside to a free `<name>.old<digits>` (the shape the update sweep, recovery and stale-copy checks
/// recognise; a previous `.old` may still belong to a running program) and deleted once the new one is in place:
/// if it is still running the delete fails and the sweep removes it after it exits. When the rename in fails, the
/// old exe is renamed back, so a failure leaves the installed copy as it was.
fn move_in(tmp: &Path, dst: &Path) -> io::Result<()> {
    let old = match fs::metadata(dst) {
        Ok(_) => {
            let mut n = SystemTime::now().duration_since(UNIX_EPOCH).map_or(0, |d| d.as_nanos() as u64).wrapping_add(unique());
            let old = loop {
                let p = PathBuf::from(format!("{}.old{n}", dst.display()));
                if fs::symlink_metadata(&p).is_err() {
                    break p;
                }
                n = n.wrapping_add(1);
            };
            match fs::rename(dst, &old) {
                Ok(()) => Some(old),
                Err(e) if e.kind() == io::ErrorKind::NotFound => None, // vanished meanwhile: nothing to preserve
                Err(e) => return Err(e),
            }
        }
        Err(e) if e.kind() == io::ErrorKind::NotFound => None,
        Err(e) => return Err(e),
    };
    match fs::rename(tmp, dst) {
        Ok(()) => {
            if let Some(old) = old {
                discard(&old);
            }
            Ok(())
        }
        Err(e) => {
            if let Some(old) = &old {
                let _ = fs::rename(old, dst);
            }
            Err(e)
        }
    }
}

fn attempt(src: &Path, dst: &Path) -> io::Result<()> {
    let name = dst.file_name().ok_or_else(|| io::Error::from(io::ErrorKind::InvalidInput))?.to_string_lossy();
    // a folder (or anything but a file) at the destination is left alone, as the old copy over it failed too
    if let Ok(m) = fs::metadata(dst) {
        if !m.is_file() {
            return Err(io::Error::from(io::ErrorKind::IsADirectory));
        }
    }
    let tmp = stage(src, dst.parent().unwrap_or(Path::new("")), &name)?;
    match move_in(&tmp, dst) {
        Ok(()) => Ok(()),
        Err(e) => {
            discard(&tmp);
            Err(e)
        }
    }
}

/// Puts the unpacked exe in place. The copy it replaces was often just killed: taskkill returns before Windows
/// (or an antivirus scan) releases the file, so a sharing violation or access denied is retried for ~6 s; every
/// attempt stages afresh and leaves the old exe untouched until the rename in.
pub(crate) fn put(src: &Path, dst: &Path) -> Result<(), String> {
    staged(src)?;
    let mut r = attempt(src, dst);
    for _ in 0..30 {
        if !matches!(&r, Err(e) if e.raw_os_error() == Some(32) || e.raw_os_error() == Some(5)) {
            break;
        }
        thread::sleep(Duration::from_millis(200));
        r = attempt(src, dst);
    }
    // the source can also go while the copy is retried
    r.map_err(|e| staged(src).err().unwrap_or_else(|| format!("{}: {e}", dst.display())))
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::path::PathBuf;

    fn dir(n: &str) -> PathBuf {
        let d = std::env::temp_dir().join(format!("winrust-put-{n}-{}", std::process::id()));
        let _ = fs::remove_dir_all(&d);
        fs::create_dir_all(&d).unwrap();
        d
    }

    fn names(d: &Path) -> Vec<String> {
        let mut v: Vec<String> = fs::read_dir(d).unwrap().map(|e| e.unwrap().file_name().to_string_lossy().into_owned()).collect();
        v.sort();
        v
    }

    #[test]
    fn copies_the_unpacked_exe() {
        let d = dir("copy");
        let (src, dst) = (d.join("tmp.exe"), d.join("installed.exe"));
        fs::write(&src, b"new").unwrap();
        fs::write(&dst, b"old").unwrap();
        put(&src, &dst).unwrap();
        assert_eq!(fs::read(&dst).unwrap(), b"new");
        assert_eq!(names(&d), ["installed.exe", "tmp.exe"], "no staged copy or replaced exe is left behind");
        let _ = fs::remove_dir_all(&d);
    }

    #[test]
    fn installs_where_nothing_was_and_keeps_fixed_staging_names() {
        let d = dir("fresh");
        let (src, dst) = (d.join("tmp.exe"), d.join("installed.exe"));
        fs::write(&src, b"new").unwrap();
        // leftovers under the fixed names another swap would use: staging must not collide with or clobber them
        fs::write(d.join("installed.exe.new"), b"staged").unwrap();
        fs::write(d.join("installed.exe.old"), b"previous").unwrap();
        put(&src, &dst).unwrap();
        assert_eq!(fs::read(&dst).unwrap(), b"new");
        assert_eq!(fs::read(d.join("installed.exe.new")).unwrap(), b"staged");
        assert_eq!(fs::read(d.join("installed.exe.old")).unwrap(), b"previous");
        assert_eq!(names(&d), ["installed.exe", "installed.exe.new", "installed.exe.old", "tmp.exe"]);
        let _ = fs::remove_dir_all(&d);
    }

    #[test]
    fn a_folder_at_the_destination_is_left_alone() {
        let d = dir("folder");
        let (src, dst) = (d.join("tmp.exe"), d.join("installed.exe"));
        fs::write(&src, b"new").unwrap();
        fs::create_dir(&dst).unwrap();
        fs::write(dst.join("keep.txt"), b"old").unwrap();
        assert!(put(&src, &dst).is_err());
        assert_eq!(fs::read(dst.join("keep.txt")).unwrap(), b"old", "the old content is untouched");
        assert_eq!(names(&d), ["installed.exe", "tmp.exe"], "the staged copy is cleaned up");
        let _ = fs::remove_dir_all(&d);
    }

    #[test]
    fn a_failed_rename_in_puts_the_old_exe_back() {
        let d = dir("rollback");
        let dst = d.join("installed.exe");
        fs::write(&dst, b"old").unwrap();
        // the staged exe is gone (an antivirus took it): the rename in fails after the old one was moved aside
        assert!(move_in(&d.join("gone.exe.new"), &dst).is_err());
        assert_eq!(fs::read(&dst).unwrap(), b"old", "the installed copy is back in place");
        assert_eq!(names(&d), ["installed.exe"], "no .old copy is left behind");
        let _ = fs::remove_dir_all(&d);
    }

    #[test]
    fn a_missing_source_is_named_not_the_installed_copy() {
        let d = dir("gone");
        let (src, dst) = (d.join("plugin-launcher-tmp-1").join("rust-explorer.exe"), d.join("rust-explorer.exe"));
        fs::write(&dst, b"old").unwrap();
        let e = put(&src, &dst).unwrap_err();
        assert!(e.starts_with(&src.display().to_string()), "{e}");
        assert!(!e.contains(&dst.display().to_string()), "{e}");
        assert!(e.contains("антивирус"), "tests run in Russian: {e}");
        assert_eq!(fs::read(&dst).unwrap(), b"old", "the installed copy is left alone");
        let _ = fs::remove_dir_all(&d);
    }

    #[test]
    fn staged_accepts_only_a_file() {
        let d = dir("staged");
        assert!(staged(&d).is_err(), "a folder is not an exe");
        fs::write(d.join("a.exe"), b"x").unwrap();
        assert!(staged(&d.join("a.exe")).is_ok());
        let _ = fs::remove_dir_all(&d);
    }
}
