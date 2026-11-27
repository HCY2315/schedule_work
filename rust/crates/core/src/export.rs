//! 全量数据导出（JSON），用于归档/换机。

use rusqlite::Connection;
use serde_json::{json, Map, Value};

const TABLES: &[&str] = &[
    "permissions",
    "categories",
    "rosters",
    "persons",
    "tasks",
    "slots",
    "positions",
    "schedules",
    "attendance",
    "att_kinds",
    "settings",
    "calendar_days",
    "staffing_periods",
    "scenarios",
];

fn dump_table(conn: &Connection, table: &str) -> Result<Vec<Value>, String> {
    let mut st = conn
        .prepare(&format!("SELECT * FROM {table}"))
        .map_err(|e| e.to_string())?;
    let cols: Vec<String> = st.column_names().iter().map(|s| s.to_string()).collect();
    let mut rows = st.query([]).map_err(|e| e.to_string())?;
    let mut out = Vec::new();
    while let Some(r) = rows.next().map_err(|e| e.to_string())? {
        let mut m = Map::new();
        for (i, c) in cols.iter().enumerate() {
            let v = r.get_ref(i).map_err(|e| e.to_string())?;
            let j = match v {
                rusqlite::types::ValueRef::Null => Value::Null,
                rusqlite::types::ValueRef::Integer(i) => json!(i),
                rusqlite::types::ValueRef::Real(f) => json!(f),
                rusqlite::types::ValueRef::Text(t) => {
                    json!(String::from_utf8_lossy(t).to_string())
                }
                rusqlite::types::ValueRef::Blob(b) => json!(b.to_vec()),
            };
            if table == "settings" && c == "key" {
                // settings 行需按 key 处理，见下方过滤
            }
            m.insert(c.clone(), j);
        }
        // 不导出管理员口令
        if table == "settings" && m.get("key").and_then(|x| x.as_str()) == Some("admin_token") {
            continue;
        }
        out.push(Value::Object(m));
    }
    Ok(out)
}

pub fn full_json(conn: &Connection) -> Result<Vec<u8>, String> {
    let mut tables = Map::new();
    for t in TABLES {
        tables.insert(t.to_string(), Value::Array(dump_table(conn, t)?));
    }
    let v = json!({
        "format": "workday-export",
        "version": 1,
        "exported_at": crate::clock::now().to_rfc3339(),
        "tables": tables,
    });
    serde_json::to_vec_pretty(&v).map_err(|e| e.to_string())
}
