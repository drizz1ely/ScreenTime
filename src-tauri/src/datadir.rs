use crate::{db, paths};
use rusqlite::{Connection, OpenFlags};
use std::fs;
use std::path::{Path, PathBuf};

const PENDING_CLEANUP_KEY: &str = "pending_cleanup_old_root";
const KEY_TABLES: &[&str] = &[
    "usage_minute",
    "active_minute",
    "notifications",
    "sessions",
    "settings",
    "app_limits",
];

fn strip_verbatim(p: &Path) -> PathBuf {
    let s = p.to_string_lossy();
    PathBuf::from(s.strip_prefix(r"\\?\").unwrap_or(&s))
}

fn resolve_path(path: &Path) -> Result<PathBuf, String> {
    let abs = if path.is_absolute() {
        path.to_path_buf()
    } else {
        std::env::current_dir()
            .map_err(|e| format!("无法定位目标路径：{e}"))?
            .join(path)
    };
    if abs.exists() {
        let meta = fs::metadata(&abs).map_err(|e| format!("无法访问目标路径：{e}"))?;
        if !meta.is_dir() {
            return Err("目标路径不是文件夹".to_string());
        }
        let canon = fs::canonicalize(&abs).map_err(|e| format!("无法访问目标路径：{e}"))?;
        return Ok(strip_verbatim(&canon));
    }
    let mut missing = Vec::new();
    let mut cur = abs.as_path();
    while !cur.exists() {
        let Some(name) = cur.file_name() else {
            return Err("目标路径无效".to_string());
        };
        missing.push(name.to_os_string());
        let Some(parent) = cur.parent() else {
            return Err("目标路径无效".to_string());
        };
        cur = parent;
    }
    let meta = fs::metadata(cur).map_err(|e| format!("无法访问目标路径：{e}"))?;
    if !meta.is_dir() {
        return Err("目标路径不可用（父路径不是文件夹）".to_string());
    }
    let mut out = strip_verbatim(
        &fs::canonicalize(cur).map_err(|e| format!("无法访问目标路径：{e}"))?,
    );
    for part in missing.iter().rev() {
        out.push(part);
    }
    Ok(out)
}

fn validate_target_inner(current_root: &Path, target: &Path) -> Result<(PathBuf, bool), String> {
    let current = resolve_path(current_root).map_err(|e| format!("当前数据目录不可用：{e}"))?;
    let target_clean = resolve_path(target)?;
    let current_key = paths::normalize_path_key(&current);
    let target_key = paths::normalize_path_key(&target_clean);
    if target_key == current_key {
        return Err("目标目录与当前数据目录相同".to_string());
    }
    if target_key.starts_with(&(current_key.clone() + "\\")) {
        return Err("不能选择当前数据目录的子目录".to_string());
    }
    if current_key.starts_with(&(target_key.clone() + "\\")) {
        return Err("不能选择当前数据目录的父目录".to_string());
    }
    let existed = target_clean.exists();
    if existed {
        let meta = fs::metadata(&target_clean).map_err(|e| format!("无法访问目标目录：{e}"))?;
        if !meta.is_dir() {
            return Err("目标路径不是文件夹".to_string());
        }
        let mut rd = fs::read_dir(&target_clean).map_err(|e| format!("无法读取目标目录：{e}"))?;
        if rd.next().is_some() {
            return Err("目标目录非空，请选择空目录或不存在的目录".to_string());
        }
    }
    Ok((target_clean, existed))
}

#[allow(dead_code)]
pub fn validate_target(current_root: &Path, target: &Path) -> Result<(), String> {
    validate_target_inner(current_root, target).map(|_| ())
}

fn copy_dir_recursive(src: &Path, dst: &Path, strict: bool) -> Result<(), String> {
    if !src.is_dir() {
        return Ok(());
    }
    fs::create_dir_all(dst).map_err(|e| format!("无法创建目录 {}：{e}", dst.display()))?;
    let entries = fs::read_dir(src).map_err(|e| format!("无法读取目录 {}：{e}", src.display()))?;
    for entry in entries.flatten() {
        let name = entry.file_name();
        let name_str = name.to_string_lossy();
        if name_str.ends_with(".lock") || name_str.ends_with(".tmp") {
            continue;
        }
        let from = entry.path();
        let to = dst.join(&name);
        let ty = match entry.file_type() {
            Ok(t) => t,
            Err(e) => {
                if strict {
                    return Err(format!("无法读取 {}：{e}", from.display()));
                }
                continue;
            }
        };
        if ty.is_dir() {
            if let Err(e) = copy_dir_recursive(&from, &to, strict) {
                if strict {
                    return Err(e);
                }
            }
        } else if ty.is_file() {
            if let Err(e) = fs::copy(&from, &to) {
                if strict {
                    return Err(format!("复制文件 {} 失败：{e}", from.display()));
                }
            }
        }
    }
    Ok(())
}

pub fn copy_extra_dirs(current_root: &Path, target_root: &Path) -> Result<(), String> {
    for name in ["backups", "logs", "icons"] {
        let src = current_root.join(name);
        if src.is_dir() {
            copy_dir_recursive(&src, &target_root.join(name), true)?;
        }
    }
    let tmp = current_root.join("tmp");
    if tmp.is_dir() {
        let _ = copy_dir_recursive(&tmp, &target_root.join("tmp"), false);
    }
    Ok(())
}

pub fn validate_migrated_db(source: &Connection, target_db: &Path) -> Result<(), String> {
    let conn = Connection::open_with_flags(
        target_db,
        OpenFlags::SQLITE_OPEN_READ_ONLY | OpenFlags::SQLITE_OPEN_NO_MUTEX,
    )
    .map_err(|e| format!("无法打开目标数据库：{e}"))?;
    let integrity: String = conn
        .query_row("PRAGMA integrity_check", [], |r| r.get(0))
        .map_err(|e| format!("目标数据库完整性检查失败：{e}"))?;
    if !integrity.eq_ignore_ascii_case("ok") {
        return Err(format!("目标数据库完整性检查未通过：{integrity}"));
    }
    let source_version: i64 = source
        .query_row("PRAGMA user_version", [], |r| r.get(0))
        .unwrap_or(-1);
    let target_version: i64 = conn
        .query_row("PRAGMA user_version", [], |r| r.get(0))
        .unwrap_or(-1);
    if source_version != target_version {
        return Err("目标数据库 schema 版本不一致".to_string());
    }
    for table in KEY_TABLES {
        if db::table_count(source, table) != db::table_count(&conn, table) {
            return Err(format!("目标数据库表 {table} 行数不一致"));
        }
    }
    Ok(())
}

struct CleanupGuard {
    target: PathBuf,
    existed: bool,
    armed: bool,
}

impl CleanupGuard {
    fn disarm(&mut self) {
        self.armed = false;
    }
    fn cleanup(&mut self) {
        if !self.armed {
            return;
        }
        if self.existed {
            let _ = fs::remove_dir_all(&self.target);
            let _ = fs::create_dir_all(&self.target);
        } else {
            let _ = fs::remove_dir_all(&self.target);
        }
        self.armed = false;
    }
}

impl Drop for CleanupGuard {
    fn drop(&mut self) {
        self.cleanup();
    }
}

/// Perform the full migration while the writer holds the only write connection.
pub(crate) fn migrate_with_pointer<F>(
    conn: &mut Connection,
    target: &Path,
    write_pointer: F,
) -> Result<PathBuf, String>
where
    F: Fn(&Path, bool) -> Result<(), String>,
{
    let old_root = paths::data_dir();
    let default_root = paths::default_data_dir();
    let old_is_default = paths::is_default_data_dir();
    let (target_clean, existed) = validate_target_inner(&old_root, target)?;
    let is_default_target = paths::same_dir(&target_clean, &default_root);
    if let Err(e) = fs::create_dir_all(&target_clean) {
        let mut g = CleanupGuard {
            target: target_clean.clone(),
            existed,
            armed: true,
        };
        g.cleanup();
        return Err(format!("无法创建目标目录：{e}"));
    }
    let mut guard = CleanupGuard {
        target: target_clean.clone(),
        existed,
        armed: true,
    };
    let target_db = target_clean.join("screentime.db");
    if let Err(e) = db::backup_to(conn, &target_db) {
        return Err(format!("生成数据库快照失败：{e}"));
    }
    if let Err(e) = copy_extra_dirs(&old_root, &target_clean) {
        return Err(format!("复制数据目录内容失败：{e}"));
    }
    validate_migrated_db(conn, &target_db)?;

    if let Err(e) = write_pointer(&target_clean, is_default_target) {
        return Err(format!("写入数据目录指针失败：{e}"));
    }
    paths::set_data_dir(&target_clean);
    let placeholder = Connection::open_in_memory()
        .map_err(|e| format!("内部数据库切换失败：{e}"))?;
    let old_conn = std::mem::replace(conn, placeholder);
    drop(old_conn);
    match db::open() {
        Ok(new_conn) => {
            *conn = new_conn;
        }
        Err(e) => {
            let _ = write_pointer(&old_root, old_is_default);
            paths::set_data_dir(&old_root);
            match db::open() {
                Ok(old_conn) => *conn = old_conn,
                Err(re) => {
                    paths::log(&format!(
                        "restore old db connection after failed migration failed: {re}"
                    ));
                }
            }
            return Err(format!("切换数据目录失败：{e}"));
        }
    }
    guard.disarm();

    // Data is safely in the new root; cleanup failure must not roll back.
    let _ = db::delete_state(conn, PENDING_CLEANUP_KEY);
    if old_root.exists() {
        if let Err(e) = fs::remove_dir_all(&old_root) {
            paths::log(&format!(
                "cleanup old data root {} failed after migration: {e}",
                old_root.display()
            ));
            let _ = db::set_state(
                conn,
                PENDING_CLEANUP_KEY,
                &old_root.to_string_lossy(),
            );
        }
    }
    paths::log(&format!(
        "data dir migrated from {} to {}",
        old_root.display(),
        target_clean.display()
    ));
    Ok(target_clean)
}

pub fn migrate(conn: &mut Connection, target: &Path) -> Result<PathBuf, String> {
    migrate_with_pointer(conn, target, paths::write_pointer)
}

/// Retry deletion of a previous data root left over from an earlier migration.
pub fn retry_pending_cleanup(conn: &Connection) {
    let Some(raw) = db::get_state(conn, PENDING_CLEANUP_KEY) else {
        return;
    };
    let old = PathBuf::from(&raw);
    let current = paths::data_dir();
    if paths::same_dir(&old, &current) {
        let _ = db::delete_state(conn, PENDING_CLEANUP_KEY);
        return;
    }
    if !old.exists() {
        let _ = db::delete_state(conn, PENDING_CLEANUP_KEY);
        return;
    }
    match fs::remove_dir_all(&old) {
        Ok(()) => {
            let _ = db::delete_state(conn, PENDING_CLEANUP_KEY);
            paths::log(&format!(
                "pending old data root cleanup succeeded: {}",
                old.display()
            ));
        }
        Err(e) => {
            paths::log(&format!(
                "pending old data root cleanup failed ({}): {e}",
                old.display()
            ));
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn temp_base(name: &str) -> PathBuf {
        let base = std::env::temp_dir().join(format!(
            "screentime_datadir_{}_{}",
            name,
            std::process::id()
        ));
        let _ = fs::remove_dir_all(&base);
        fs::create_dir_all(&base).unwrap();
        base
    }

    #[test]
    fn validate_rejects_same_parent_child_nonempty_and_file() {
        let base = temp_base("validate");
        let current = base.join("current");
        fs::create_dir_all(&current).unwrap();
        assert!(validate_target(&current, &current).is_err());
        assert!(validate_target(&current, &base).is_err());
        assert!(validate_target(&current, &current.join("child")).is_err());
        let nonempty = base.join("nonempty");
        fs::create_dir_all(&nonempty).unwrap();
        fs::write(nonempty.join("a.txt"), b"x").unwrap();
        assert!(validate_target(&current, &nonempty).is_err());
        let file = base.join("a-file");
        fs::write(&file, b"x").unwrap();
        assert!(validate_target(&current, &file).is_err());
        let empty = base.join("empty");
        fs::create_dir_all(&empty).unwrap();
        assert!(validate_target(&current, &empty).is_ok());
        assert!(validate_target(&current, &base.join("new-target")).is_ok());
        let _ = fs::remove_dir_all(&base);
    }

    #[test]
    fn migration_switches_root_and_failure_preserves_old_root() {
        let base = temp_base("migrate");
        let old_root = base.join("old");
        fs::create_dir_all(old_root.join("backups")).unwrap();
        fs::write(old_root.join("backups").join("b.txt"), b"backup").unwrap();
        paths::set_data_dir(&old_root);

        let mut conn = db::open().unwrap();
        db::upsert_usage(&conn, "2026-12-30 10:00", "chrome.exe", 120.0, 0.0, 1).unwrap();
        db::set_setting(&conn, "theme", "dark").unwrap();
        db::save_limit(&conn, "chrome.exe", 90).unwrap();

        let target = base.join("new");
        let pointer = std::cell::RefCell::new(None::<PathBuf>);
        let res = migrate_with_pointer(&mut conn, &target, |p, _| {
            *pointer.borrow_mut() = Some(p.to_path_buf());
            Ok(())
        });
        assert!(res.is_ok(), "{res:?}");
        assert!(paths::same_dir(&paths::data_dir(), &target));
        assert!(!old_root.exists());
        assert_eq!(db::table_count(&conn, "usage_minute"), 1);
        assert_eq!(db::list_limits(&conn), vec![("chrome.exe".to_string(), 90)]);
        let migrated: i64 = conn
            .query_row("SELECT COUNT(*) FROM settings WHERE k='theme'", [], |r| r.get(0))
            .unwrap();
        assert_eq!(migrated, 1);

        // Failure before/at pointer switch cleans the target and keeps old root/conn.
        let bad_target = base.join("bad");
        let res = migrate_with_pointer(&mut conn, &bad_target, |_, _| Err("deny".into()));
        assert!(res.is_err());
        assert!(!bad_target.exists());
        assert!(paths::same_dir(&paths::data_dir(), &target));
        assert_eq!(db::table_count(&conn, "usage_minute"), 1);

        paths::set_data_dir(&paths::default_data_dir());
        let _ = fs::remove_dir_all(&base);
    }
}
