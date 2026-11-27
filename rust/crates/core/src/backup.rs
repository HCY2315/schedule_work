//! 数据库自动备份：`VACUUM INTO` 生成一致性快照，按数量保留最近的若干份。

use rusqlite::Connection;
use std::path::{Path, PathBuf};

pub fn backup_dir() -> PathBuf {
    let db = crate::db::db_path();
    db.parent()
        .map(|p| p.to_path_buf())
        .unwrap_or_else(|| PathBuf::from("."))
        .join("backups")
}

fn is_backup_name(name: &str) -> bool {
    name.starts_with("data-")
        && name.ends_with(".db")
        && name
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || c == '-' || c == '_' || c == '.')
}

/// 列出备份：返回 (文件名, 字节数, 修改时间秒)，按文件名（时间）降序。
pub fn list(dir: &Path) -> Vec<(String, u64, i64)> {
    let mut out = Vec::new();
    let rd = match std::fs::read_dir(dir) {
        Ok(r) => r,
        Err(_) => return out,
    };
    for e in rd.flatten() {
        let name = e.file_name().to_string_lossy().to_string();
        if !is_backup_name(&name) {
            continue;
        }
        if let Ok(md) = e.metadata() {
            let mtime = md
                .modified()
                .ok()
                .and_then(|t| t.duration_since(std::time::UNIX_EPOCH).ok())
                .map(|d| d.as_secs() as i64)
                .unwrap_or(0);
            out.push((name, md.len(), mtime));
        }
    }
    out.sort_by(|a, b| b.0.cmp(&a.0));
    out
}

/// 在给定目录做一次备份。`manual=false` 时当天已有备份则跳过。
fn run_with(
    conn: &Connection,
    dir: &Path,
    keep: usize,
    manual: bool,
) -> Result<Option<PathBuf>, String> {
    std::fs::create_dir_all(dir).map_err(|e| format!("创建备份目录失败: {e}"))?;
    let now = crate::clock::now();
    let day = now.format("%Y%m%d").to_string();
    if !manual {
        let prefix = format!("data-{}-", day);
        if list(dir).iter().any(|(n, _, _)| n.starts_with(&prefix)) {
            return Ok(None);
        }
    }
    let mut path = dir.join(format!("data-{}-{}.db", day, now.format("%H%M%S")));
    let mut n = 1;
    while path.exists() {
        path = dir.join(format!("data-{}-{}-{}.db", day, now.format("%H%M%S"), n));
        n += 1;
    }
    let sql = format!("VACUUM INTO '{}'", path.to_string_lossy().replace('\'', "''"));
    conn.execute_batch(&sql)
        .map_err(|e| format!("备份失败: {e}"))?;

    let keep = keep.max(1);
    let files = list(dir);
    if files.len() > keep {
        for (name, _, _) in files.iter().skip(keep) {
            let _ = std::fs::remove_file(dir.join(name));
        }
    }
    Ok(Some(path))
}

/// 生产入口：打开数据库连接后备份。
pub fn run_once(dir: &Path, keep: usize, manual: bool) -> Result<Option<PathBuf>, String> {
    let conn = crate::db::connect().map_err(|e| e.to_string())?;
    run_with(&conn, dir, keep, manual)
}

/// 用指定备份还原当前数据库（先做一次安全备份）。
pub fn restore(dir: &Path, name: &str) -> Result<String, String> {
    if !valid_name(name) {
        return Err("非法备份文件名".to_string());
    }
    let path = dir.join(name);
    if !path.is_file() {
        return Err("备份文件不存在".to_string());
    }
    // 校验备份完整性
    {
        let src = Connection::open(&path).map_err(|e| format!("打开备份失败: {e}"))?;
        let check: String = src
            .query_row("PRAGMA integrity_check", [], |r| r.get(0))
            .map_err(|e| format!("校验备份失败: {e}"))?;
        if check != "ok" {
            return Err(format!("备份文件已损坏: {check}"));
        }
    }
    // 先备份当前数据，便于反悔
    let _ = run_once(dir, 14, true);
    let src = Connection::open(&path).map_err(|e| e.to_string())?;
    let mut dst = crate::db::connect().map_err(|e| e.to_string())?;
    {
        let backup =
            rusqlite::backup::Backup::new(&src, &mut dst).map_err(|e| format!("还原失败: {e}"))?;
        backup
            .run_to_completion(200, std::time::Duration::from_millis(5), None)
            .map_err(|e| format!("还原失败: {e}"))?;
    }
    let _ = dst.execute_batch("PRAGMA wal_checkpoint(TRUNCATE)");
    crate::db::invalidate_all();
    Ok(name.to_string())
}

pub fn valid_name(name: &str) -> bool {
    is_backup_name(name)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn mem() -> Connection {
        let c = Connection::open_in_memory().unwrap();
        crate::db::init_conn(&c).unwrap();
        c
    }

    fn tmpdir(tag: &str) -> PathBuf {
        let d = std::env::temp_dir().join(format!(
            "workday-bk-test-{}-{}-{}",
            tag,
            std::process::id(),
            crate::clock::now().timestamp_nanos_opt().unwrap_or(0)
        ));
        let _ = std::fs::remove_dir_all(&d);
        d
    }

    #[test]
    fn creates_valid_sqlite_snapshot() {
        let c = mem();
        let d = tmpdir("one");
        let p = run_with(&c, &d, 14, true).unwrap().unwrap();
        assert!(p.exists());
        let bytes = std::fs::read(&p).unwrap();
        assert_eq!(&bytes[..16], b"SQLite format 3\0");
        let restored = Connection::open(&p).unwrap();
        let n: i64 = restored
            .query_row("SELECT COUNT(*) FROM permissions", [], |r| r.get(0))
            .unwrap();
        assert!(n > 0);
        let _ = std::fs::remove_dir_all(&d);
    }

    #[test]
    fn daily_skip_unless_manual() {
        let c = mem();
        let d = tmpdir("skip");
        assert!(run_with(&c, &d, 14, false).unwrap().is_some());
        assert!(run_with(&c, &d, 14, false).unwrap().is_none(), "当天应跳过");
        assert!(run_with(&c, &d, 14, true).unwrap().is_some(), "手动应另存");
        let _ = std::fs::remove_dir_all(&d);
    }

    #[test]
    fn prunes_to_keep() {
        let c = mem();
        let d = tmpdir("prune");
        for _ in 0..5 {
            run_with(&c, &d, 3, true).unwrap();
            std::thread::sleep(std::time::Duration::from_millis(20));
        }
        let n = list(&d).len();
        assert_eq!(n, 3, "应只保留 3 份");
        let _ = std::fs::remove_dir_all(&d);
    }

    #[test]
    fn rejects_path_traversal_names() {
        assert!(valid_name("data-20261109-120000.db"));
        assert!(!valid_name("../data.db"));
        assert!(!valid_name("data-../x.db"));
        assert!(!valid_name("other.db"));
        assert!(!valid_name("data-x.db/../y"));
    }
}
