//! 操作审计与撤销：写操作前后对相关表做行级快照，记录差异，支持回滚最近一步。

use rusqlite::types::ValueRef;
use rusqlite::{params, Connection};
use serde_json::{json, Map, Value};
use std::collections::HashMap;

pub const TABLES: &[&str] = &[
    "schedules",
    "attendance",
    "persons",
    "tasks",
    "slots",
    "positions",
    "rosters",
    "permissions",
    "categories",
    "att_kinds",
    "calendar_days",
    "staffing_periods",
    "scenarios",
];

fn vref_to_json(v: ValueRef) -> Value {
    match v {
        ValueRef::Null => Value::Null,
        ValueRef::Integer(i) => json!(i),
        ValueRef::Real(f) => json!(f),
        ValueRef::Text(t) => json!(String::from_utf8_lossy(t)),
        ValueRef::Blob(b) => json!(b.to_vec()),
    }
}

/// 读取整张表（含 rowid），每行是 JSON 对象，`_rowid` 为行标识。
pub fn snap_table(conn: &Connection, table: &str) -> Result<Vec<Value>, String> {
    if !TABLES.contains(&table) {
        return Err(format!("未知表: {table}"));
    }
    let mut st = conn
        .prepare(&format!("SELECT rowid AS _rowid, * FROM {table}"))
        .map_err(|e| e.to_string())?;
    let cols: Vec<String> = st.column_names().iter().map(|s| s.to_string()).collect();
    let mut rows = st.query([]).map_err(|e| e.to_string())?;
    let mut out = Vec::new();
    while let Some(r) = rows.next().map_err(|e| e.to_string())? {
        let mut m = Map::new();
        for (i, c) in cols.iter().enumerate() {
            m.insert(c.clone(), vref_to_json(r.get_ref(i).map_err(|e| e.to_string())?));
        }
        out.push(Value::Object(m));
    }
    Ok(out)
}

/// 只读取满足条件的行（用于按日期范围优化审计快照）。
pub fn snap_table_where(
    conn: &Connection,
    table: &str,
    where_sql: &str,
    start: &str,
    end: &str,
) -> Result<Vec<Value>, String> {
    if !TABLES.contains(&table) {
        return Err(format!("未知表: {table}"));
    }
    let mut st = conn
        .prepare(&format!(
            "SELECT rowid AS _rowid, * FROM {table} WHERE {where_sql}"
        ))
        .map_err(|e| e.to_string())?;
    let cols: Vec<String> = st.column_names().iter().map(|s| s.to_string()).collect();
    let mut rows = st.query(params![start, end]).map_err(|e| e.to_string())?;
    let mut out = Vec::new();
    while let Some(r) = rows.next().map_err(|e| e.to_string())? {
        let mut m = Map::new();
        for (i, c) in cols.iter().enumerate() {
            m.insert(c.clone(), vref_to_json(r.get_ref(i).map_err(|e| e.to_string())?));
        }
        out.push(Value::Object(m));
    }
    Ok(out)
}

pub fn snap(conn: &Connection, tables: &[&str]) -> Result<HashMap<String, Vec<Value>>, String> {
    let mut m = HashMap::new();
    for t in tables {
        m.insert((*t).to_string(), snap_table(conn, t)?);
    }
    Ok(m)
}

fn index_by_rowid(rows: &[Value]) -> HashMap<i64, &Value> {
    let mut m = HashMap::new();
    for r in rows {
        if let Some(id) = r.get("_rowid").and_then(|v| v.as_i64()) {
            m.insert(id, r);
        }
    }
    m
}

/// 对比前后快照，返回差异；无变化返回 None。
pub fn diff(
    before: &HashMap<String, Vec<Value>>,
    after: &HashMap<String, Vec<Value>>,
) -> Option<Value> {
    let mut tables = Vec::new();
    let mut names: Vec<&String> = before.keys().collect();
    names.sort();
    for name in names {
        let b = before.get(name).cloned().unwrap_or_default();
        let a = after.get(name).cloned().unwrap_or_default();
        let bi = index_by_rowid(&b);
        let ai = index_by_rowid(&a);
        let mut inserted = Vec::new();
        let mut deleted = Vec::new();
        let mut updated = Vec::new();
        for (id, row) in &ai {
            match bi.get(id) {
                None => inserted.push((*row).clone()),
                Some(old) => {
                    if *old != *row {
                        updated.push(json!({"rowid": id, "before": old, "after": row}));
                    }
                }
            }
        }
        for (id, row) in &bi {
            if !ai.contains_key(id) {
                deleted.push((*row).clone());
            }
        }
        if inserted.is_empty() && deleted.is_empty() && updated.is_empty() {
            continue;
        }
        inserted.sort_by_key(|r| r.get("_rowid").and_then(|v| v.as_i64()).unwrap_or(0));
        deleted.sort_by_key(|r| r.get("_rowid").and_then(|v| v.as_i64()).unwrap_or(0));
        tables.push(json!({
            "table": name,
            "inserted": inserted,
            "deleted": deleted,
            "updated": updated,
        }));
    }
    if tables.is_empty() {
        None
    } else {
        Some(json!({ "tables": tables }))
    }
}

pub fn record(
    conn: &Connection,
    action: &str,
    label: &str,
    changes: &Value,
) -> rusqlite::Result<i64> {
    conn.execute(
        "INSERT INTO audit(ts, action, label, changes, undone) VALUES(?1,?2,?3,?4,0)",
        params![
            crate::clock::now().format("%Y-%m-%d %H:%M:%S").to_string(),
            action,
            label,
            changes.to_string()
        ],
    )?;
    let id = conn.last_insert_rowid();
    // 保留最近 N 条（默认 5000），避免审计表无限增长
    let keep = crate::db::get_setting_uncached(conn, "audit_keep")
        .trim()
        .parse::<i64>()
        .unwrap_or(5000)
        .clamp(10, 100_000);
    if id > keep {
        conn.execute("DELETE FROM audit WHERE id <= ?1", params![id - keep])?;
    }
    Ok(id)
}

fn json_to_sql(v: &Value) -> rusqlite::types::Value {
    use rusqlite::types::Value as V;
    match v {
        Value::Null => V::Null,
        Value::Bool(b) => V::Integer(if *b { 1 } else { 0 }),
        Value::Number(n) => {
            if let Some(i) = n.as_i64() {
                V::Integer(i)
            } else {
                V::Real(n.as_f64().unwrap_or(0.0))
            }
        }
        Value::String(s) => V::Text(s.clone()),
        other => V::Text(other.to_string()),
    }
}

/// 直接带操作人/IP 记录（用于登录、登出等无事务场景）。
pub fn record_as(
    conn: &Connection,
    action: &str,
    label: &str,
    changes: &Value,
    actor: &str,
    ip: &str,
) -> rusqlite::Result<i64> {
    conn.execute(
        "INSERT INTO audit(ts, action, label, changes, undone, actor, ip) VALUES(?1,?2,?3,?4,0,?5,?6)",
        params![
            crate::clock::now().format("%Y-%m-%d %H:%M:%S").to_string(),
            action,
            label,
            changes.to_string(),
            actor,
            ip
        ],
    )?;
    let id = conn.last_insert_rowid();
    let keep = crate::db::get_setting_uncached(conn, "audit_keep")
        .trim()
        .parse::<i64>()
        .unwrap_or(5000)
        .clamp(10, 100_000);
    if id > keep {
        conn.execute("DELETE FROM audit WHERE id <= ?1", params![id - keep])?;
    }
    Ok(id)
}

/// 请求完成后补充操作人/IP（由服务端中间件调用）。
pub fn set_actor(conn: &Connection, id: i64, actor: &str, ip: &str) {
    let _ = conn.execute(
        "UPDATE audit SET actor=?1, ip=?2 WHERE id=?3",
        params![actor, ip, id],
    );
}

pub fn list(conn: &Connection, limit: i64) -> Result<Value, String> {
    let mut st = conn
        .prepare(
            "SELECT id, ts, action, label, changes, undone, actor, ip FROM audit ORDER BY id DESC LIMIT ?1",
        )
        .map_err(|e| e.to_string())?;
    let limit = limit.clamp(1, 200);
    let it = st
        .query_map(params![limit], |r| {
            let changes: String = r.get(4)?;
            let v: Value = serde_json::from_str(&changes).unwrap_or(json!({"tables":[]}));
            let mut ins = 0i64;
            let mut del = 0i64;
            let mut upd = 0i64;
            if let Some(ts) = v.get("tables").and_then(|x| x.as_array()) {
                for t in ts {
                    ins += t.get("inserted").and_then(|x| x.as_array()).map(|a| a.len()).unwrap_or(0) as i64;
                    del += t.get("deleted").and_then(|x| x.as_array()).map(|a| a.len()).unwrap_or(0) as i64;
                    upd += t.get("updated").and_then(|x| x.as_array()).map(|a| a.len()).unwrap_or(0) as i64;
                }
            }
            Ok(json!({
                "id": r.get::<_, i64>(0)?,
                "ts": r.get::<_, String>(1)?,
                "action": r.get::<_, String>(2)?,
                "label": r.get::<_, String>(3)?,
                "undone": r.get::<_, i64>(5)? != 0,
                "actor": r.get::<_, String>(6)?,
                "ip": r.get::<_, String>(7)?,
                "inserted": ins,
                "deleted": del,
                "updated": upd,
            }))
        })
        .map_err(|e| e.to_string())?;
    let mut out = Vec::new();
    for x in it {
        out.push(x.map_err(|e| e.to_string())?);
    }
    Ok(json!(out))
}

/// 撤销指定（默认最近一条未撤销）操作。返回 (id, action, label)。
pub fn undo(conn: &Connection, id: Option<i64>) -> Result<Option<(i64, String, String)>, String> {
    let row: Option<(i64, String, String, String)> = match id {
        Some(i) => conn
            .query_row(
                "SELECT id, action, label, changes FROM audit WHERE id=?1 AND undone=0",
                params![i],
                |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?)),
            )
            .ok(),
        None => conn
            .query_row(
                "SELECT id, action, label, changes FROM audit WHERE undone=0 ORDER BY id DESC LIMIT 1",
                [],
                |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?)),
            )
            .ok(),
    };
    let (aid, action, label, changes) = match row {
        Some(x) => x,
        None => return Ok(None),
    };
    let v: Value = serde_json::from_str(&changes).map_err(|e| e.to_string())?;
    let tables = v.get("tables").and_then(|x| x.as_array()).cloned().unwrap_or_default();
    for t in tables.iter().rev() {
        let name = t.get("table").and_then(|x| x.as_str()).unwrap_or("");
        if !TABLES.contains(&name) {
            return Err(format!("审计含未知表: {name}"));
        }
        // 1) 删除本步新增的行
        if let Some(arr) = t.get("inserted").and_then(|x| x.as_array()) {
            for row in arr {
                if let Some(rid) = row.get("_rowid").and_then(|x| x.as_i64()) {
                    conn.execute(&format!("DELETE FROM {name} WHERE rowid=?1"), params![rid])
                        .map_err(|e| e.to_string())?;
                }
            }
        }
        // 2) 恢复本步更新过的行为旧值
        if let Some(arr) = t.get("updated").and_then(|x| x.as_array()) {
            for upd in arr {
                let rid = upd.get("rowid").and_then(|x| x.as_i64()).unwrap_or(-1);
                let old = upd.get("before").and_then(|x| x.as_object()).cloned().unwrap_or_default();
                let cols: Vec<(&String, &Value)> = old
                    .iter()
                    .filter(|(k, _)| k.as_str() != "_rowid")
                    .collect();
                if cols.is_empty() {
                    continue;
                }
                let sets = cols
                    .iter()
                    .enumerate()
                    .map(|(i, (k, _))| format!("\"{}\"=?{}", k, i + 1))
                    .collect::<Vec<_>>()
                    .join(",");
                let mut vals: Vec<rusqlite::types::Value> =
                    cols.iter().map(|(_, v)| json_to_sql(v)).collect();
                vals.push(rusqlite::types::Value::Integer(rid));
                conn.execute(
                    &format!("UPDATE {name} SET {sets} WHERE rowid=?{}", vals.len()),
                    rusqlite::params_from_iter(vals),
                )
                .map_err(|e| e.to_string())?;
            }
        }
        // 3) 重新插入本步删除的行（含原 id/rowid）
        if let Some(arr) = t.get("deleted").and_then(|x| x.as_array()) {
            for row in arr {
                let obj = match row.as_object() {
                    Some(o) => o,
                    None => continue,
                };
                let cols: Vec<(&String, &Value)> = obj
                    .iter()
                    .filter(|(k, _)| k.as_str() != "_rowid")
                    .collect();
                if cols.is_empty() {
                    continue;
                }
                let names = cols
                    .iter()
                    .map(|(k, _)| format!("\"{}\"", k))
                    .collect::<Vec<_>>()
                    .join(",");
                let marks = (1..=cols.len())
                    .map(|i| format!("?{i}"))
                    .collect::<Vec<_>>()
                    .join(",");
                let vals: Vec<rusqlite::types::Value> =
                    cols.iter().map(|(_, v)| json_to_sql(v)).collect();
                conn.execute(
                    &format!("INSERT INTO {name}({names}) VALUES({marks})"),
                    rusqlite::params_from_iter(vals),
                )
                .map_err(|e| e.to_string())?;
            }
        }
    }
    conn.execute("UPDATE audit SET undone=1 WHERE id=?1", params![aid])
        .map_err(|e| e.to_string())?;
    Ok(Some((aid, action, label)))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn mem() -> Connection {
        let c = Connection::open_in_memory().unwrap();
        crate::db::init_conn(&c).unwrap();
        c
    }

    fn seed_cell(c: &Connection) {
        c.execute("INSERT INTO rosters(id,name) VALUES(1,'R')", []).unwrap();
        c.execute(
            "INSERT INTO persons(id,roster_id,name,code,perm_ids,status) VALUES(1,1,'张三','C1','[]','active')",
            [],
        )
        .unwrap();
        c.execute(
            "INSERT INTO persons(id,roster_id,name,code,perm_ids,status) VALUES(2,1,'李四','C2','[]','active')",
            [],
        )
        .unwrap();
        c.execute("INSERT INTO tasks(id,name,roster_id) VALUES(1,'T',1)", []).unwrap();
        c.execute(
            "INSERT INTO slots(id,task_id,idx,start,\"end\") VALUES(1,1,0,'00:00','08:00')",
            [],
        )
        .unwrap();
        c.execute(
            "INSERT INTO positions(id,slot_id,name,perm_id,perm_ids) VALUES(1,1,'值班长',NULL,'[]')",
            [],
        )
        .unwrap();
    }

    #[test]
    fn undo_deletes_inserted_schedule() {
        let c = mem();
        seed_cell(&c);
        let before = snap(&c, &["schedules"]).unwrap();
        c.execute(
            "INSERT INTO schedules(task_id,date,slot_id,position_id,person_id) VALUES(1,'2026-01-01',1,1,1)",
            [],
        )
        .unwrap();
        let after = snap(&c, &["schedules"]).unwrap();
        let d = diff(&before, &after).expect("应有差异");
        let id = record(&c, "调整排班", "测试", &d).unwrap();
        let n: i64 = c.query_row("SELECT COUNT(*) FROM schedules", [], |r| r.get(0)).unwrap();
        assert_eq!(n, 1);
        let r = undo(&c, Some(id)).unwrap().unwrap();
        assert_eq!(r.1, "调整排班");
        let n: i64 = c.query_row("SELECT COUNT(*) FROM schedules", [], |r| r.get(0)).unwrap();
        assert_eq!(n, 0, "撤销应删除新增行");
        assert!(undo(&c, None).unwrap().is_none(), "不应重复撤销");
    }

    #[test]
    fn undo_restores_deleted_and_updated() {
        let c = mem();
        seed_cell(&c);
        c.execute(
            "INSERT INTO schedules(id,task_id,date,slot_id,position_id,person_id) VALUES(7,1,'2026-01-02',1,1,1)",
            [],
        )
        .unwrap();
        // 删除 + 改人员姓名
        let before = snap(&c, &["schedules", "persons"]).unwrap();
        c.execute("DELETE FROM schedules WHERE id=7", []).unwrap();
        c.execute("UPDATE persons SET name='张三改' WHERE id=1", []).unwrap();
        let after = snap(&c, &["schedules", "persons"]).unwrap();
        let d = diff(&before, &after).unwrap();
        let id = record(&c, "混合操作", "删除+改名", &d).unwrap();

        undo(&c, Some(id)).unwrap();
        let n: i64 = c
            .query_row("SELECT COUNT(*) FROM schedules WHERE id=7", [], |r| r.get(0))
            .unwrap();
        assert_eq!(n, 1, "删除的排班应恢复且 id 不变");
        let name: String = c
            .query_row("SELECT name FROM persons WHERE id=1", [], |r| r.get(0))
            .unwrap();
        assert_eq!(name, "张三", "修改的姓名应回滚");
    }

    #[test]
    fn list_reports_counts_and_undone_flag() {
        let c = mem();
        seed_cell(&c);
        let before = snap(&c, &["schedules"]).unwrap();
        c.execute(
            "INSERT INTO schedules(task_id,date,slot_id,position_id,person_id) VALUES(1,'2026-02-01',1,1,2)",
            [],
        )
        .unwrap();
        let after = snap(&c, &["schedules"]).unwrap();
        let d = diff(&before, &after).unwrap();
        let id = record(&c, "调整排班", "新增一条", &d).unwrap();
        let v = list(&c, 10).unwrap();
        let arr = v.as_array().unwrap();
        assert_eq!(arr.len(), 1);
        assert_eq!(arr[0]["inserted"], 1);
        assert_eq!(arr[0]["undone"], false);
        undo(&c, Some(id)).unwrap();
        let v = list(&c, 10).unwrap();
        assert_eq!(v[0]["undone"], true);
    }

    #[test]
    fn prunes_to_audit_keep() {
        let c = mem();
        seed_cell(&c);
        crate::db::set_setting(&c, "audit_keep", "10").unwrap();
        let empty = json!({"tables": []});
        for _ in 0..15 {
            record(&c, "测试", "保留裁剪", &empty).unwrap();
        }
        let n: i64 = c.query_row("SELECT COUNT(*) FROM audit", [], |r| r.get(0)).unwrap();
        assert_eq!(n, 10, "应只保留最近 10 条");
        // 最新的仍在
        let last: i64 = c.query_row("SELECT MAX(id) FROM audit", [], |r| r.get(0)).unwrap();
        let has: i64 = c.query_row("SELECT COUNT(*) FROM audit WHERE id=?1", params![last], |r| r.get(0)).unwrap();
        assert_eq!(has, 1);
        crate::db::set_setting(&c, "audit_keep", "5000").unwrap();
    }

    #[test]
    fn diff_none_when_unchanged() {
        let c = mem();
        seed_cell(&c);
        let a = snap(&c, &["schedules"]).unwrap();
        let b = snap(&c, &["schedules"]).unwrap();
        assert!(diff(&a, &b).is_none());
    }
}
