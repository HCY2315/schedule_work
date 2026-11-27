use crate::db;
use rusqlite::Connection;
use serde_json::{json, Value};

pub type ApiResult = Result<Value, (u16, Value)>;

pub fn ok(v: Value) -> ApiResult {
    Ok(v)
}

pub fn err(status: u16, msg: &str) -> ApiResult {
    Err((status, json!({ "error": msg })))
}

pub fn permissions_json(conn: &Connection) -> rusqlite::Result<Value> {
    let mut st = conn.prepare("SELECT id, name, sort FROM permissions ORDER BY sort, id")?;
    let rows = st.query_map([], |r| {
        Ok(json!({
            "id": r.get::<_, i64>(0)?,
            "name": r.get::<_, String>(1)?,
            "sort": r.get::<_, i64>(2)?,
        }))
    })?;
    let mut out = Vec::new();
    for r in rows {
        out.push(r?);
    }
    Ok(Value::Array(out))
}

pub fn categories_json(conn: &Connection) -> rusqlite::Result<Value> {
    let mut st =
        conn.prepare("SELECT id, name, perm_ids, preferred_perm_id FROM categories ORDER BY id")?;
    let rows = st.query_map([], |r| {
        let raw: String = r.get(2)?;
        let perm_ids: Value = serde_json::from_str(&raw).unwrap_or_else(|_| json!([]));
        Ok(json!({
            "id": r.get::<_, i64>(0)?,
            "name": r.get::<_, String>(1)?,
            "perm_ids": perm_ids,
            "preferred_perm_id": r.get::<_, Option<i64>>(3)?,
        }))
    })?;
    let mut out = Vec::new();
    for r in rows {
        out.push(r?);
    }
    Ok(Value::Array(out))
}

pub fn meta(conn: &Connection) -> rusqlite::Result<Value> {
    let settings = db::public_settings_map(conn)?;
    Ok(json!({
        "permissions": permissions_json(conn)?,
        "categories": categories_json(conn)?,
        "att_kinds": db::att_kinds(conn)?,
        "settings": settings,
        "db_path": db::db_path().to_string_lossy(),
    }))
}
