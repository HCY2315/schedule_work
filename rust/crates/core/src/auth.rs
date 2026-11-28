//! 用户、角色与会话（多用户登录）。

use argon2::password_hash::SaltString;
use argon2::{Argon2, PasswordHash, PasswordHasher, PasswordVerifier};
use rusqlite::{params, Connection};
use serde_json::{json, Value};
use std::collections::HashMap;

pub const ROLES: &[&str] = &["admin", "scheduler", "viewer"];
pub const SESSION_DAYS: i64 = 7;

#[derive(Clone, Debug)]
pub struct User {
    pub id: i64,
    pub username: String,
    pub role: String,
}

pub fn valid_role(role: &str) -> bool {
    ROLES.contains(&role)
}

pub fn hash_password(pw: &str) -> Result<String, String> {
    let mut salt = [0u8; 16];
    getrandom::getrandom(&mut salt).map_err(|e| e.to_string())?;
    let salt = SaltString::encode_b64(&salt).map_err(|e| e.to_string())?;
    Argon2::default()
        .hash_password(pw.as_bytes(), &salt)
        .map(|h| h.to_string())
        .map_err(|e| e.to_string())
}

pub fn verify_password(pw: &str, hash: &str) -> bool {
    match PasswordHash::new(hash) {
        Ok(h) => Argon2::default()
            .verify_password(pw.as_bytes(), &h)
            .is_ok(),
        Err(_) => false,
    }
}

pub fn random_token() -> String {
    let mut b = [0u8; 32];
    let _ = getrandom::getrandom(&mut b);
    b.iter().map(|x| format!("{:02x}", x)).collect()
}

/// 首次启动迁移：若还没有用户但有旧的 admin_token，则创建 admin 用户（密码=旧口令）。
pub fn seed_from_legacy_token(conn: &Connection) -> rusqlite::Result<()> {
    if count_users(conn) > 0 {
        return Ok(());
    }
    let token = crate::db::get_setting_uncached(conn, "admin_token");
    let token = token.trim();
    if token.is_empty() {
        return Ok(());
    }
    if let Ok(hash) = hash_password(token) {
        conn.execute(
            "INSERT OR IGNORE INTO users(username,password_hash,role,active,created_at) \
             VALUES('admin',?1,'admin',1,?2)",
            params![
                hash,
                crate::clock::now().format("%Y-%m-%d %H:%M:%S").to_string()
            ],
        )?;
    }
    Ok(())
}

pub fn count_users(conn: &Connection) -> i64 {
    conn.query_row("SELECT COUNT(*) FROM users", [], |r| r.get(0))
        .unwrap_or(0)
}

pub fn find_user(conn: &Connection, username: &str) -> Option<(i64, String, String, bool)> {
    conn.query_row(
        "SELECT id, password_hash, role, active FROM users WHERE username=?1",
        params![username],
        |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get::<_, i64>(3)? != 0)),
    )
    .ok()
}

pub fn verify_login(conn: &Connection, username: &str, pw: &str) -> Option<User> {
    let (id, hash, role, active) = find_user(conn, username)?;
    if !active || !verify_password(pw, &hash) {
        return None;
    }
    Some(User {
        id,
        username: username.to_string(),
        role,
    })
}

pub fn create_user(
    conn: &Connection,
    username: &str,
    pw: &str,
    role: &str,
) -> Result<i64, String> {
    let username = username.trim();
    if username.is_empty() || username.len() > 40 {
        return Err("用户名长度应为 1~40".into());
    }
    if pw.len() < 6 {
        return Err("密码至少 6 位".into());
    }
    if !valid_role(role) {
        return Err("角色不合法".into());
    }
    let hash = hash_password(pw)?;
    conn.execute(
        "INSERT INTO users(username,password_hash,role,active,created_at) VALUES(?1,?2,?3,1,?4)",
        params![
            username,
            hash,
            role,
            crate::clock::now().format("%Y-%m-%d %H:%M:%S").to_string()
        ],
    )
    .map_err(|e| {
        if e.to_string().contains("UNIQUE") {
            "用户名已存在".to_string()
        } else {
            e.to_string()
        }
    })?;
    Ok(conn.last_insert_rowid())
}

pub fn create_session(conn: &Connection, user_id: i64, role: &str) -> Result<(String, String), String> {
    let now = crate::clock::now();
    let expires = now + chrono::Duration::days(SESSION_DAYS);
    let token = random_token();
    let _ = conn.execute(
        "DELETE FROM sessions WHERE expires_at < ?1",
        params![now.format("%Y-%m-%d %H:%M:%S").to_string()],
    );
    conn.execute(
        "INSERT INTO sessions(token,user_id,role,created_at,expires_at) VALUES(?1,?2,?3,?4,?5)",
        params![
            token,
            user_id,
            role,
            now.format("%Y-%m-%d %H:%M:%S").to_string(),
            expires.format("%Y-%m-%d %H:%M:%S").to_string()
        ],
    )
    .map_err(|e| e.to_string())?;
    conn.execute(
        "UPDATE users SET last_login=?1 WHERE id=?2",
        params![now.format("%Y-%m-%d %H:%M:%S").to_string(), user_id],
    )
    .ok();
    Ok((
        token,
        expires.format("%Y-%m-%d %H:%M:%S").to_string(),
    ))
}

pub fn session_user(conn: &Connection, token: &str) -> Option<User> {
    let now = crate::clock::now().format("%Y-%m-%d %H:%M:%S").to_string();
    conn.query_row(
        "SELECT u.id, u.username, u.role FROM sessions s JOIN users u ON u.id=s.user_id \
         WHERE s.token=?1 AND s.expires_at>?2 AND u.active=1",
        params![token, now],
        |r| {
            Ok(User {
                id: r.get(0)?,
                username: r.get(1)?,
                role: r.get(2)?,
            })
        },
    )
    .ok()
}

pub fn revoke_session(conn: &Connection, token: &str) {
    let _ = conn.execute("DELETE FROM sessions WHERE token=?1", params![token]);
}

pub fn list_users(conn: &Connection) -> Value {
    let mut st = conn
        .prepare(
            "SELECT id, username, role, active, created_at, COALESCE(last_login,'') \
             FROM users ORDER BY id",
        )
        .unwrap();
    let mut rows: Vec<Value> = st
        .query_map([], |r| {
            Ok(json!({
                "id": r.get::<_, i64>(0)?,
                "username": r.get::<_, String>(1)?,
                "role": r.get::<_, String>(2)?,
                "active": r.get::<_, i64>(3)? != 0,
                "created_at": r.get::<_, String>(4)?,
                "last_login": r.get::<_, String>(5)?,
            }))
        })
        .unwrap()
        .flatten()
        .collect();
    let mut scopes: HashMap<i64, Vec<i64>> = HashMap::new();
    if let Ok(mut st2) = conn.prepare("SELECT user_id, roster_id FROM user_rosters ORDER BY roster_id") {
        if let Ok(it) = st2.query_map([], |r| Ok((r.get::<_, i64>(0)?, r.get::<_, i64>(1)?))) {
            for (u, rid) in it.flatten() {
                scopes.entry(u).or_default().push(rid);
            }
        }
    }
    for row in rows.iter_mut() {
        let uid = row.get("id").and_then(|v| v.as_i64()).unwrap_or(0);
        let ids = scopes.remove(&uid).unwrap_or_default();
        if let Some(o) = row.as_object_mut() {
            o.insert("rosters".to_string(), json!(ids));
        }
    }
    json!(rows)
}

pub fn set_user_rosters(conn: &Connection, uid: i64, ids: &[i64]) -> Result<(), String> {
    let exists: i64 = conn
        .query_row("SELECT COUNT(*) FROM users WHERE id=?1", params![uid], |r| r.get(0))
        .unwrap_or(0);
    if exists == 0 {
        return Err("用户不存在".to_string());
    }
    conn.execute("DELETE FROM user_rosters WHERE user_id=?1", params![uid])
        .map_err(|e| e.to_string())?;
    for rid in ids {
        conn.execute(
            "INSERT OR IGNORE INTO user_rosters(user_id, roster_id) VALUES(?1, ?2)",
            params![uid, rid],
        )
        .map_err(|e| e.to_string())?;
    }
    Ok(())
}

fn active_admin_count(conn: &Connection) -> i64 {
    conn.query_row(
        "SELECT COUNT(*) FROM users WHERE role='admin' AND active=1",
        [],
        |r| r.get(0),
    )
    .unwrap_or(0)
}

pub fn update_user(
    conn: &Connection,
    id: i64,
    role: Option<&str>,
    active: Option<bool>,
    password: Option<&str>,
) -> Result<(), String> {
    let (cur_role, cur_active): (String, i64) = conn
        .query_row(
            "SELECT role, active FROM users WHERE id=?1",
            params![id],
            |r| Ok((r.get(0)?, r.get(1)?)),
        )
        .map_err(|_| "用户不存在".to_string())?;
    let new_role = role.unwrap_or(&cur_role);
    if !valid_role(new_role) {
        return Err("角色不合法".into());
    }
    let new_active = active.unwrap_or(cur_active != 0);
    if cur_role == "admin" && cur_active != 0 && (!new_active || new_role != "admin")
        && active_admin_count(conn) <= 1
    {
        return Err("至少需要保留一个启用状态的管理员".into());
    }
    if let Some(pw) = password {
        if pw.len() < 6 {
            return Err("密码至少 6 位".into());
        }
        let hash = hash_password(pw)?;
        conn.execute(
            "UPDATE users SET password_hash=?1 WHERE id=?2",
            params![hash, id],
        )
        .map_err(|e| e.to_string())?;
        let _ = conn.execute("DELETE FROM sessions WHERE user_id=?1", params![id]);
    }
    conn.execute(
        "UPDATE users SET role=?1, active=?2 WHERE id=?3",
        params![new_role, new_active as i64, id],
    )
    .map_err(|e| e.to_string())?;
    if !new_active {
        let _ = conn.execute("DELETE FROM sessions WHERE user_id=?1", params![id]);
    }
    Ok(())
}

pub fn delete_user(conn: &Connection, id: i64) -> Result<(), String> {
    let (role, active): (String, i64) = conn
        .query_row("SELECT role, active FROM users WHERE id=?1", params![id], |r| {
            Ok((r.get(0)?, r.get(1)?))
        })
        .map_err(|_| "用户不存在".to_string())?;
    if role == "admin" && active != 0 && active_admin_count(conn) <= 1 {
        return Err("至少需要保留一个启用状态的管理员".into());
    }
    conn.execute("UPDATE users SET active=0 WHERE id=?1", params![id])
        .map_err(|e| e.to_string())?;
    let _ = conn.execute("DELETE FROM sessions WHERE user_id=?1", params![id]);
    Ok(())
}
