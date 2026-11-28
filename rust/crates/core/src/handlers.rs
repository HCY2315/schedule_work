use crate::db;
use crate::scheduler as sc;
use rusqlite::{params, Connection};
use serde_json::{json, Value};
use std::collections::{HashMap, HashSet};

pub type Res = Result<Value, (u16, String)>;

pub fn ok(v: Value) -> Res {
    Ok(v)
}
pub fn err(msg: &str) -> Res {
    Err((400, msg.to_string()))
}
pub fn err_code(code: u16, msg: &str) -> Res {
    Err((code, msg.to_string()))
}
fn s500(e: impl std::fmt::Display) -> (u16, String) {
    eprintln!("[ERROR] internal: {}", e);
    (500, "服务器内部错误（详情见服务端日志）".to_string())
}

pub fn arg_i64(v: &Value, key: &str) -> Option<i64> {
    match v.get(key) {
        Some(Value::Number(n)) => n.as_i64(),
        Some(Value::String(s)) => s.trim().parse::<i64>().ok(),
        _ => None,
    }
}
pub fn arg_str<'a>(v: &'a Value, key: &str) -> String {
    match v.get(key) {
        Some(Value::String(s)) => s.trim().to_string(),
        Some(Value::Number(n)) => n.to_string(),
        Some(Value::Bool(b)) => b.to_string(),
        _ => String::new(),
    }
}
fn loads_any(raw: &str) -> Value {
    serde_json::from_str(raw).unwrap_or_else(|_| json!([]))
}
fn ints_of(v: &Value) -> Vec<i64> {
    v.as_array()
        .map(|a| a.iter().filter_map(|x| x.as_i64()).collect())
        .unwrap_or_default()
}

fn person_json(r: &rusqlite::Row) -> rusqlite::Result<Value> {
    let raw: Option<String> = r.get(6)?;
    Ok(json!({
        "id": r.get::<_, i64>(0)?,
        "roster_id": r.get::<_, i64>(1)?,
        "name": r.get::<_, String>(2)?,
        "code": r.get::<_, Option<String>>(3)?.unwrap_or_default(),
        "phone": r.get::<_, Option<String>>(4)?.unwrap_or_default(),
        "category_id": r.get::<_, Option<i64>>(5)?,
        "perm_ids": loads_any(&raw.unwrap_or_default()),
        "preferred_perm_id": r.get::<_, Option<i64>>(7)?,
        "remark": r.get::<_, Option<String>>(8)?.unwrap_or_default(),
        "status": r.get::<_, Option<String>>(9)?.unwrap_or_else(|| "active".into()),
        "deleted_at": r.get::<_, Option<String>>(10)?,
    }))
}

const PERSON_COLS: &str = "id, roster_id, name, code, phone, category_id, perm_ids, \
                           preferred_perm_id, remark, status, deleted_at";

pub fn get_permissions(conn: &Connection) -> Res {
    crate::api::permissions_json(conn).map(ok).map_err(s500)?
}
pub fn post_permissions(conn: &Connection, body: &Value) -> Res {
    let name = arg_str(body, "name");
    if name.is_empty() {
        return err("权限名称不能为空");
    }
    let sort = arg_i64(body, "sort").unwrap_or_else(|| {
        conn.query_row("SELECT COALESCE(MAX(sort),-1)+1 FROM permissions", [], |r| {
            r.get::<_, i64>(0)
        })
        .unwrap_or(0)
    });
    let id = conn
        .execute("INSERT INTO permissions(name, sort) VALUES(?1, ?2)", params![name, sort])
        .map_err(s500)?
        .to_string();
    ok(json!({ "id": id.parse::<i64>().unwrap_or(0), "name": name }))
}
pub fn put_permissions(conn: &Connection, pid: i64, body: &Value) -> Res {
    let name = arg_str(body, "name");
    if name.is_empty() {
        return err("权限名称不能为空");
    }
    conn.execute(
        "UPDATE permissions SET name=?1, sort=COALESCE(?2, sort) WHERE id=?3",
        params![name, arg_i64(body, "sort"), pid],
    )
    .map_err(s500)?;
    ok(json!({"ok": true}))
}
pub fn delete_permissions(conn: &Connection, pid: i64) -> Res {
    let affected = conn
        .execute(
            "UPDATE persons SET perm_ids = '[]' WHERE perm_ids LIKE ?1",
            params![format!("%{}%", pid)],
        )
        .map_err(s500)?;
    let _ = affected;
    conn.execute("DELETE FROM permissions WHERE id=?1", params![pid])
        .map_err(s500)?;
    ok(json!({"ok": true}))
}

pub fn get_categories(conn: &Connection) -> Res {
    crate::api::categories_json(conn).map(ok).map_err(s500)?
}
pub fn put_categories(conn: &Connection, cid: i64, body: &Value) -> Res {
    let name = arg_str(body, "name");
    if name.is_empty() {
        return err("类别名称不能为空");
    }
    let perm_ids = serde_json::to_string(&ints_of(
        body.get("perm_ids").unwrap_or(&json!([])),
    ))
    .unwrap_or_else(|_| "[]".into());
    conn.execute(
        "UPDATE categories SET name=?1, perm_ids=?2, preferred_perm_id=?3 WHERE id=?4",
        params![name, perm_ids, arg_i64(body, "preferred_perm_id"), cid],
    )
    .map_err(s500)?;
    ok(json!({"ok": true}))
}

pub fn get_rosters(conn: &Connection) -> Res {
    let mut st = conn
        .prepare("SELECT id, name FROM rosters ORDER BY id")
        .map_err(s500)?;
    let rows = st
        .query_map([], |r| Ok((r.get::<_, i64>(0)?, r.get::<_, String>(1)?)))
        .map_err(s500)?;
    let mut out = Vec::new();
    for r in rows {
        let (id, name) = r.map_err(s500)?;
        let count: i64 = conn
            .query_row(
                "SELECT COUNT(*) FROM persons WHERE roster_id=?1",
                params![id],
                |r| r.get(0),
            )
            .unwrap_or(0);
        out.push(json!({ "id": id, "name": name, "count": count }));
    }
    ok(Value::Array(out))
}
pub fn post_rosters(conn: &Connection, body: &Value) -> Res {
    let name = arg_str(body, "name");
    if name.is_empty() {
        return err("名单名称不能为空");
    }
    conn.execute("INSERT INTO rosters(name) VALUES(?1)", params![name])
        .map_err(s500)?;
    ok(json!({ "id": conn.last_insert_rowid(), "name": name }))
}
pub fn put_rosters(conn: &Connection, rid: i64, body: &Value) -> Res {
    let name = arg_str(body, "name");
    if name.is_empty() {
        return err("名单名称不能为空");
    }
    conn.execute("UPDATE rosters SET name=?1 WHERE id=?2", params![name, rid])
        .map_err(s500)?;
    ok(json!({"ok": true}))
}
pub fn delete_rosters(conn: &Connection, rid: i64) -> Res {
    let used: i64 = conn
        .query_row(
            "SELECT COUNT(*) FROM tasks WHERE roster_id=?1",
            params![rid],
            |r| r.get(0),
        )
        .map_err(s500)?;
    if used > 0 {
        return err(&format!("该名单正被 {} 个排班任务使用，不能删除", used));
    }
    let pids = {
        let mut st = conn
            .prepare("SELECT id FROM persons WHERE roster_id=?1")
            .map_err(s500)?;
        let it = st
            .query_map(params![rid], |r| r.get::<_, i64>(0))
            .map_err(s500)?;
        let mut v = Vec::new();
        for x in it {
            v.push(x.map_err(s500)?);
        }
        v
    };
    for pid in pids {
        conn.execute("DELETE FROM schedules WHERE person_id=?1", params![pid])
            .map_err(s500)?;
        conn.execute("DELETE FROM attendance WHERE person_id=?1", params![pid])
            .map_err(s500)?;
    }
    conn.execute("DELETE FROM persons WHERE roster_id=?1", params![rid])
        .map_err(s500)?;
    conn.execute("DELETE FROM rosters WHERE id=?1", params![rid])
        .map_err(s500)?;
    ok(json!({"ok": true}))
}

/// 全部在用人员（用于申请选择，跨名单）。
pub fn all_persons(conn: &Connection) -> Value {
    let mut st = match conn.prepare(
        "SELECT p.id, p.name, COALESCE(p.code,''), p.roster_id, COALESCE(r.name,'') \
         FROM persons p LEFT JOIN rosters r ON r.id=p.roster_id \
         WHERE p.status='active' ORDER BY p.roster_id, p.id",
    ) {
        Ok(x) => x,
        Err(_) => return json!([]),
    };
    let rows: Vec<Value> = st
        .query_map([], |r| {
            Ok(json!({
                "id": r.get::<_, i64>(0)?,
                "name": r.get::<_, String>(1)?,
                "code": r.get::<_, String>(2)?,
                "roster_id": r.get::<_, i64>(3)?,
                "roster_name": r.get::<_, String>(4)?,
            }))
        })
        .map(|it| it.flatten().collect())
        .unwrap_or_default();
    json!(rows)
}

pub fn get_persons(conn: &Connection, rid: i64) -> Res {
    let sql = if db::show_disabled_enabled(conn) {
        format!("SELECT {} FROM persons WHERE roster_id=?1 ORDER BY id", PERSON_COLS)
    } else {
        format!(
            "SELECT {} FROM persons WHERE roster_id=?1 AND status='active' ORDER BY id",
            PERSON_COLS
        )
    };
    let mut st = conn.prepare(&sql).map_err(s500)?;
    let rows = st.query_map(params![rid], person_json).map_err(s500)?;
    let mut out = Vec::new();
    for r in rows {
        out.push(r.map_err(s500)?);
    }
    ok(Value::Array(out))
}

fn person_values(body: &Value, roster_id: i64) -> Result<(i64, String, String, String, Option<i64>, String, Option<i64>, String), String> {
    let name = arg_str(body, "name");
    if name.is_empty() {
        return Err("姓名不能为空".into());
    }
    Ok((
        roster_id,
        name,
        arg_str(body, "code"),
        arg_str(body, "phone"),
        arg_i64(body, "category_id"),
        serde_json::to_string(&ints_of(body.get("perm_ids").unwrap_or(&json!([]))))
            .unwrap_or_else(|_| "[]".into()),
        arg_i64(body, "preferred_perm_id"),
        arg_str(body, "remark"),
    ))
}

pub fn post_persons(conn: &Connection, body: &Value) -> Res {
    let rid = match arg_i64(body, "roster_id") {
        Some(v) => v,
        None => return err("缺少名单"),
    };
    let v = match person_values(body, rid) {
        Ok(v) => v,
        Err(e) => return err(&e),
    };
    conn.execute(
        "INSERT INTO persons(roster_id, name, code, phone, category_id, perm_ids, preferred_perm_id, remark) \
         VALUES(?1,?2,?3,?4,?5,?6,?7,?8)",
        params![v.0, v.1, v.2, v.3, v.4, v.5, v.6, v.7],
    )
    .map_err(s500)?;
    ok(json!({ "id": conn.last_insert_rowid() }))
}

pub fn put_persons(conn: &Connection, pid: i64, body: &Value) -> Res {
    let existing_roster: Option<i64> = conn
        .query_row("SELECT roster_id FROM persons WHERE id=?1", params![pid], |r| r.get(0))
        .ok();
    let rid = match existing_roster {
        Some(r) => arg_i64(body, "roster_id").unwrap_or(r),
        None => return err("人员不存在"),
    };
    let v = match person_values(body, rid) {
        Ok(v) => v,
        Err(e) => return err(&e),
    };
    conn.execute(
        "UPDATE persons SET roster_id=?1, name=?2, code=?3, phone=?4, category_id=?5, \
         perm_ids=?6, preferred_perm_id=?7, remark=?8 WHERE id=?9",
        params![v.0, v.1, v.2, v.3, v.4, v.5, v.6, v.7, pid],
    )
    .map_err(s500)?;
    ok(json!({"ok": true}))
}

pub fn delete_persons(conn: &Connection, pid: i64) -> Res {
    let row: Option<(String, String)> = conn
        .query_row("SELECT name, status FROM persons WHERE id=?1", params![pid], |r| {
            Ok((r.get(0)?, r.get(1)?))
        })
        .ok();
    let (name, status) = match row {
        Some(x) => x,
        None => return err("人员不存在"),
    };
    if status == "disabled" {
        return err("该人员已停用");
    }
    conn.execute(
        "UPDATE persons SET status='disabled', deleted_at=datetime('now','localtime') WHERE id=?1",
        params![pid],
    )
    .map_err(s500)?;
    ok(json!({ "name": name }))
}

pub fn restore_persons(conn: &Connection, pid: i64) -> Res {
    let name: Option<String> = conn
        .query_row("SELECT name FROM persons WHERE id=?1", params![pid], |r| r.get(0))
        .ok();
    match name {
        Some(n) => {
            conn.execute(
                "UPDATE persons SET status='active', deleted_at=NULL WHERE id=?1",
                params![pid],
            )
            .map_err(s500)?;
            ok(json!({ "name": n }))
        }
        None => err("人员不存在"),
    }
}

pub fn get_settings(conn: &Connection) -> Res {
    let m = db::public_settings_map(conn).map_err(s500)?;
    ok(json!(m))
}

pub fn put_settings(conn: &Connection, body: &Value) -> Res {
    let obj = match body.as_object() {
        Some(o) => o,
        None => return err("参数错误"),
    };
    let known: HashSet<&str> = db::DEFAULT_SETTINGS.iter().map(|(k, _)| *k).collect();
    let mut unknown: Vec<&str> = obj.keys().filter(|k| !known.contains(k.as_str())).map(|s| s.as_str()).collect();
    if !unknown.is_empty() {
        unknown.sort();
        return err(&format!("未知设置项：{}", unknown.join("、")));
    }
    let bool_ok = |v: &str| matches!(v.to_ascii_lowercase().as_str(), "0" | "1" | "true" | "false" | "on" | "off" | "yes" | "no");
    for (k, v) in obj {
        let mut sv = match v {
            Value::String(s) => s.clone(),
            other => other.to_string(),
        };
        if k == "cover_window" {
            if !matches!(sv.trim(), "0" | "1" | "2" | "3" | "6" | "12") {
                return err("cover_window 只能取 0/1/2/3/6/12（月；0=按自然年）");
            }
        } else if k == "admin_token" {
            let t = sv.trim();
            if t.len() > 128 {
                return err("管理员口令过长（最多 128 字符）");
            }
            db::set_setting(conn, k, t).map_err(s500)?;
            continue;
        } else if k == "webhook_url" {
            let u = sv.trim();
            if !u.is_empty() && !(u.starts_with("http://") || u.starts_with("https://")) {
                return err("webhook_url 必须以 http:// 或 https:// 开头");
            }
            sv = u.to_string();
        } else if k == "backup_keep" {
            let n: i64 = sv.trim().parse().unwrap_or(-1);
            if !(1..=365).contains(&n) {
                return err("backup_keep 只能取 1~365");
            }
            sv = n.to_string();
        } else if k == "audit_keep" {
            let n: i64 = sv.trim().parse().unwrap_or(-1);
            if !(10..=100000).contains(&n) {
                return err("audit_keep 只能取 10~100000");
            }
            sv = n.to_string();
        } else if k == "weekend_mode" {
            if !matches!(sv.trim(), "sat_sun" | "alt" | "none") {
                return err("weekend_mode 只能取 sat_sun / alt / none");
            }
            sv = sv.trim().to_string();
        } else if k == "weekend_days" {
            let mut seen = std::collections::HashSet::new();
            let mut ok = true;
            for x in sv.split(',') {
                match x.trim().parse::<u32>() {
                    Ok(v) if (1..=7).contains(&v) => { seen.insert(v); }
                    _ => { ok = false; }
                }
            }
            if !ok || seen.is_empty() {
                return err("weekend_days 应为 1~7 的逗号列表（如 6,7）");
            }
            let mut v: Vec<u32> = seen.into_iter().collect();
            v.sort();
            sv = v.iter().map(|x| x.to_string()).collect::<Vec<_>>().join(",");
        } else if k == "alt_anchor" {
            if chrono::NaiveDate::parse_from_str(sv.trim(), "%Y-%m-%d").is_err() {
                return err("alt_anchor 应为 YYYY-MM-DD");
            }
            sv = sv.trim().to_string();
        } else if k == "weekend_weight" || k == "holiday_weight" {
            let n: f64 = sv.trim().parse().unwrap_or(-1.0);
            if !(0.0..=9.0).contains(&n) {
                return err(&format!("{} 只能取 0~9", k));
            }
            sv = n.to_string();
        } else if k == "night_weight" {
            let n: f64 = sv.trim().parse().unwrap_or(-1.0);
            if !(0.0..=9.0).contains(&n) {
                return err("night_weight 只能取 0~9");
            }
            sv = n.to_string();
        } else if k == "backup_mirror_dir" {
            let p = sv.trim();
            if !p.is_empty() && !p.starts_with('/') {
                return err("backup_mirror_dir 应为绝对路径（如 /mnt/nas/workday-backup），留空=关闭");
            }
            sv = p.to_string();
        } else if k == "min_rest_hours" {
            let n: i64 = sv.trim().parse().unwrap_or(-1);
            if !(0..=24).contains(&n) {
                return err("min_rest_hours 只能取 0~24");
            }
            sv = n.to_string();
        } else if k == "max_consecutive_days" {
            let n: i64 = sv.trim().parse().unwrap_or(-1);
            if !(0..=60).contains(&n) {
                return err("max_consecutive_days 只能取 0~60");
            }
            sv = n.to_string();
        } else if k == "max_month_shifts" {
            let n: i64 = sv.trim().parse().unwrap_or(-1);
            if !(0..=1000).contains(&n) {
                return err("max_month_shifts 只能取 0~1000");
            }
            sv = n.to_string();
        } else if k == "max_month_hours" {
            let n: i64 = sv.trim().parse().unwrap_or(-1);
            if !(0..=1000).contains(&n) {
                return err("max_month_hours 只能取 0~1000");
            }
            sv = n.to_string();
        } else if k == "night_start" || k == "night_end" {
            if crate::calendar::hhmm_to_min(&sv).is_none() {
                return err(&format!("{} 应为 HH:MM", k));
            }
            sv = sv.trim().to_string();
        } else if k == "holiday_source_url" {
            let u = sv.trim();
            if !u.is_empty() && !(u.starts_with("http://") || u.starts_with("https://")) {
                return err("holiday_source_url 必须以 http:// 或 https:// 开头");
            }
            sv = u.to_string();
        } else if !bool_ok(&sv) {
            return err(&format!("{} 只能取 0/1", k));
        }
        db::set_setting(conn, k, &sv).map_err(s500)?;
    }
    get_settings(conn)
}

pub fn get_att_kinds(conn: &Connection) -> Res {
    let list = db::att_kinds(conn).map_err(s500)?;
    ok(json!(list))
}

pub fn put_att_kinds(conn: &Connection, body: &Value) -> Res {
    let items = match body.get("kinds").and_then(|v| v.as_array()) {
        Some(a) if !a.is_empty() => a,
        _ => return err("参数错误：kinds 不能为空"),
    };
    let mut seen: HashSet<String> = HashSet::new();
    let mut clean: Vec<(String, String, f64, bool, i64)> = Vec::new();
    for (i, it) in items.iter().enumerate() {
        let kind = arg_str(it, "kind");
        let label = arg_str(it, "label");
        if kind.is_empty() || label.is_empty() {
            return err("类型代码与名称不能为空");
        }
        if kind != "normal"
            && !kind.chars().all(|c| c.is_ascii_alphanumeric() || c == '_')
        {
            return err("类型代码只能包含字母/数字/下划线");
        }
        if !seen.insert(kind.clone()) {
            return err("类型代码重复");
        }
        if kind == "normal" && !it.get("unavailable").map(|v| v.as_bool() == Some(false)).unwrap_or(true) {
            return err("「正常」必须可上岗");
        }
        let weight = it.get("weight").and_then(|v| v.as_f64()).unwrap_or(0.0);
        let unavailable = it.get("unavailable").and_then(|v| v.as_bool()).unwrap_or(false);
        clean.push((kind, label, weight, unavailable, i as i64));
    }
    conn.execute("DELETE FROM att_kinds", []).map_err(s500)?;
    for (kind, label, weight, un, sort) in clean {
        conn.execute(
            "INSERT INTO att_kinds(kind, label, weight, unavailable, sort) VALUES(?1,?2,?3,?4,?5)",
            params![kind, label, weight, if un { 1 } else { 0 }, sort],
        )
        .map_err(s500)?;
    }
    db::invalidate_kinds();
    get_att_kinds(conn)
}

pub fn get_tasks(conn: &Connection) -> Res {
    let mut roster_names: HashMap<i64, String> = HashMap::new();
    {
        let mut st = conn.prepare("SELECT id, name FROM rosters").map_err(s500)?;
        let it = st
            .query_map([], |r| Ok((r.get::<_, i64>(0)?, r.get::<_, String>(1)?)))
            .map_err(s500)?;
        for x in it {
            let (k, v) = x.map_err(s500)?;
            roster_names.insert(k, v);
        }
    }
    let mut slot_counts: HashMap<i64, i64> = HashMap::new();
    {
        let mut st = conn
            .prepare("SELECT task_id, COUNT(*) FROM slots GROUP BY task_id")
            .map_err(s500)?;
        let it = st
            .query_map([], |r| Ok((r.get::<_, i64>(0)?, r.get::<_, i64>(1)?)))
            .map_err(s500)?;
        for x in it {
            let (k, v) = x.map_err(s500)?;
            slot_counts.insert(k, v);
        }
    }
    let mut person_counts: HashMap<i64, i64> = HashMap::new();
    {
        let mut st = conn
            .prepare("SELECT roster_id, COUNT(*) FROM persons GROUP BY roster_id")
            .map_err(s500)?;
        let it = st
            .query_map([], |r| Ok((r.get::<_, i64>(0)?, r.get::<_, i64>(1)?)))
            .map_err(s500)?;
        for x in it {
            let (k, v) = x.map_err(s500)?;
            person_counts.insert(k, v);
        }
    }
    let mut task_minutes: HashMap<i64, i64> = HashMap::new();
    {
        let mut st = conn
            .prepare("SELECT task_id, start, \"end\" FROM slots")
            .map_err(s500)?;
        let it = st
            .query_map([], |r| {
                Ok((
                    r.get::<_, i64>(0)?,
                    r.get::<_, String>(1)?,
                    r.get::<_, String>(2)?,
                ))
            })
            .map_err(s500)?;
        for x in it {
            let (tid, st_, en) = x.map_err(s500)?;
            let a = crate::calendar::hhmm_to_min(&st_).unwrap_or(0);
            let mut b = crate::calendar::hhmm_to_min(&en).unwrap_or(a + 1);
            if b <= a {
                b = a + 1;
            }
            *task_minutes.entry(tid).or_insert(0) += b - a;
        }
    }
    let mut st = conn
        .prepare(
            "SELECT id, name, roster_id, COALESCE(staffing_mode,'all_days'), COALESCE(rotation_mode,'none') FROM tasks ORDER BY id",
        )
        .map_err(s500)?;
    let it = st
        .query_map([], |r| {
            Ok((
                r.get::<_, i64>(0)?,
                r.get::<_, String>(1)?,
                r.get::<_, i64>(2)?,
                r.get::<_, String>(3)?,
                r.get::<_, String>(4)?,
            ))
        })
        .map_err(s500)?;
    let mut out = Vec::new();
    for x in it {
        let (id, name, rid, smode, rmode) = x.map_err(s500)?;
        out.push(json!({
            "id": id,
            "name": name,
            "roster_id": rid,
            "staffing_mode": smode,
            "rotation_mode": rmode,
            "hours_per_day": (task_minutes.get(&id).copied().unwrap_or(0) as f64) / 60.0,
            "roster_name": roster_names.get(&rid).cloned().unwrap_or_else(|| "?".into()),
            "slot_count": slot_counts.get(&id).copied().unwrap_or(0),
            "person_count": person_counts.get(&rid).copied().unwrap_or(0),
        }));
    }
    ok(Value::Array(out))
}

pub fn get_task(conn: &Connection, tid: i64) -> Res {
    let task = match sc::load_task(conn, tid).map_err(s500)? {
        Some(t) => t,
        None => return err_code(404, "任务不存在"),
    };
    let roster_name: String = conn
        .query_row("SELECT name FROM rosters WHERE id=?1", params![task.roster_id], |r| r.get(0))
        .unwrap_or_else(|_| "?".into());
    let slots: Vec<Value> = task
        .slots
        .iter()
        .map(|s| {
            json!({
                "id": s.id, "task_id": s.task_id, "idx": s.idx, "start": s.start, "end": s.end,
                "positions": s.positions.iter().map(|p| json!({
                    "id": p.id, "slot_id": p.slot_id, "name": p.name,
                    "perm_id": p.perm_id, "perm_ids": p.perm_ids,
                    "only_days": p.only_days,
                })).collect::<Vec<_>>(),
            })
        })
        .collect();
    ok(json!({
        "id": task.id, "name": task.name, "roster_id": task.roster_id,
        "staffing_mode": task.staffing_mode,
        "skip_weekend": task.skip_weekend,
        "skip_holiday": task.skip_holiday,
        "weight_mode": task.weight_mode,
        "weekend_weight": task.weekend_weight,
        "holiday_weight": task.holiday_weight,
        "night_weight": task.night_weight,
        "rotation_mode": task.rotation_mode,
        "rotation_work": task.rotation_work,
        "rotation_rest": task.rotation_rest,
        "rotation_anchor": task.rotation_anchor,
        "rotation_groups": task.rotation_groups,
        "roster_name": roster_name, "slots": slots,
    }))
}

fn hhmm(mins: i64) -> String {
    format!("{:02}:{:02}", mins / 60, mins % 60)
}

struct SlotIn {
    id: Option<i64>,
    start: String,
    end: String,
    positions: Vec<PosIn>,
}
struct PosIn {
    id: Option<i64>,
    name: String,
    perm_id: Option<i64>,
    perm_ids: Vec<i64>,
    only_days: String,
}

fn validate_slots(slots: Option<&Value>) -> Result<Vec<SlotIn>, String> {
    let arr = match slots.and_then(|v| v.as_array()) {
        Some(a) if !a.is_empty() => a,
        _ => return Err("至少需要一个班次时段".into()),
    };
    let time_re = regex_lite();
    let mut out = Vec::new();
    for (i, s) in arr.iter().enumerate() {
        let start = arg_str(s, "start");
        let end = arg_str(s, "end");
        if !time_re(&start) || !time_re(&end) {
            return Err(format!("第{}个时段格式应为 HH:MM（如 08:00）", i + 1));
        }
        let sm = sc::tomin(&start);
        let em = sc::tomin(&end);
        if em <= sm {
            return Err(format!("第{}个时段的结束时间必须晚于开始时间", i + 1));
        }
        let positions = match s.get("positions").and_then(|v| v.as_array()) {
            Some(p) if !p.is_empty() => p,
            _ => return Err(format!("第{}个时段至少需要一个岗位", i + 1)),
        };
        let mut pn = Vec::new();
        for (j, p) in positions.iter().enumerate() {
            let mut name = arg_str(p, "name");
            if name.is_empty() {
                name = format!("岗位{}", j + 1);
            }
            let pids = match p.get("perm_ids") {
                Some(v) if !v.is_null() => ints_of(v),
                _ => arg_i64(p, "perm_id").into_iter().collect(),
            };
            let mut only = arg_str(p, "only_days");
            if !matches!(only.as_str(), "" | "holiday" | "weekend") {
                return Err(format!("第{}个时段岗位{}的仅排日期只能是空/holiday/weekend", i + 1, j + 1));
            }
            if only.is_empty() {
                only = String::new();
            }
            pn.push(PosIn {
                id: arg_i64(p, "id"),
                name,
                perm_id: pids.first().copied(),
                perm_ids: pids,
                only_days: only,
            });
        }
        out.push(SlotIn {
            id: arg_i64(s, "id"),
            start: hhmm(sm),
            end: hhmm(em),
            positions: pn,
        });
    }
    Ok(out)
}

fn regex_lite() -> impl Fn(&str) -> bool {
    |s: &str| {
        let b = s.as_bytes();
        b.len() == 5
            && b[2] == b':'
            && b[..2].iter().all(|c| c.is_ascii_digit())
            && b[3..].iter().all(|c| c.is_ascii_digit())
            && s[..2].parse::<i64>().map(|h| h <= 24).unwrap_or(false)
            && s[3..].parse::<i64>().map(|m| m < 60).unwrap_or(false)
    }
}

fn write_positions(conn: &Connection, slot_id: i64, positions: &[PosIn]) -> rusqlite::Result<()> {
    let mut existing: HashMap<i64, ()> = HashMap::new();
    {
        let mut st = conn.prepare("SELECT id FROM positions WHERE slot_id=?1")?;
        let it = st.query_map(params![slot_id], |r| r.get::<_, i64>(0))?;
        for x in it {
            existing.insert(x?, ());
        }
    }
    let mut kept: HashSet<i64> = HashSet::new();
    for p in positions {
        let pids = serde_json::to_string(&p.perm_ids).unwrap_or_else(|_| "[]".into());
        if let Some(pid) = p.id.filter(|x| existing.contains_key(x)) {
            conn.execute(
                "UPDATE positions SET name=?1, perm_id=?2, perm_ids=?3, only_days=?4 WHERE id=?5",
                params![p.name, p.perm_id, pids, p.only_days, pid],
            )?;
            kept.insert(pid);
        } else {
            conn.execute(
                "INSERT INTO positions(slot_id, name, perm_id, perm_ids, only_days) VALUES(?1,?2,?3,?4,?5)",
                params![slot_id, p.name, p.perm_id, pids, p.only_days],
            )?;
            kept.insert(conn.last_insert_rowid());
        }
    }
    for pid in existing.keys() {
        if !kept.contains(pid) {
            conn.execute("DELETE FROM schedules WHERE position_id=?1", params![pid])?;
            conn.execute("DELETE FROM positions WHERE id=?1", params![pid])?;
        }
    }
    Ok(())
}

fn write_task_config(
    conn: &Connection,
    task_id: i64,
    name: &str,
    roster_id: Option<i64>,
    slots: &[SlotIn],
    staffing_mode: &str,
    skip_weekend: bool,
    skip_holiday: bool,
    weight_mode: &str,
    weekend_weight: Option<f64>,
    holiday_weight: Option<f64>,
    night_weight: Option<f64>,
    rotation_mode: &str,
    rotation_work: i64,
    rotation_rest: i64,
    rotation_anchor: &str,
    rotation_groups: i64,
) -> Result<(), String> {
    if name.trim().is_empty() {
        return Err("任务名称不能为空".into());
    }
    let rid = roster_id.ok_or_else(|| "请选择名单".to_string())?;
    let exists: i64 = conn
        .query_row("SELECT COUNT(*) FROM rosters WHERE id=?1", params![rid], |r| r.get(0))
        .map_err(|e| e.to_string())?;
    if exists == 0 {
        return Err("名单不存在".into());
    }
    if !matches!(staffing_mode, "all_days" | "workdays" | "off_holiday" | "custom") {
        return Err("staffing_mode 只能取 all_days/workdays/off_holiday/custom".into());
    }
    if !rotation_anchor.trim().is_empty()
        && chrono::NaiveDate::parse_from_str(rotation_anchor.trim(), "%Y-%m-%d").is_err()
    {
        return Err("轮转锚点应为 YYYY-MM-DD".into());
    }
    conn.execute(
        "UPDATE tasks SET name=?1, roster_id=?2, staffing_mode=?3, skip_weekend=?4, skip_holiday=?5, \
         weight_mode=?6, weekend_weight=?7, holiday_weight=?8, night_weight=?9, \
         rotation_mode=?10, rotation_work=?11, rotation_rest=?12, rotation_anchor=?13, rotation_groups=?14 WHERE id=?15",
        params![
            name.trim(),
            rid,
            staffing_mode,
            skip_weekend as i64,
            skip_holiday as i64,
            weight_mode,
            weekend_weight,
            holiday_weight,
            night_weight,
            rotation_mode,
            rotation_work,
            rotation_rest,
            rotation_anchor,
            rotation_groups,
            task_id
        ],
    )
    .map_err(|e| e.to_string())?;

    let mut existing: HashMap<i64, ()> = HashMap::new();
    {
        let mut st = conn
            .prepare("SELECT id FROM slots WHERE task_id=?1")
            .map_err(|e| e.to_string())?;
        let it = st
            .query_map(params![task_id], |r| r.get::<_, i64>(0))
            .map_err(|e| e.to_string())?;
        for x in it {
            existing.insert(x.map_err(|e| e.to_string())?, ());
        }
    }
    let mut kept: HashSet<i64> = HashSet::new();
    for (idx, s) in slots.iter().enumerate() {
        let sid = if let Some(id) = s.id.filter(|x| existing.contains_key(x)) {
            conn.execute(
                "UPDATE slots SET idx=?1, start=?2, \"end\"=?3 WHERE id=?4",
                params![idx as i64, s.start, s.end, id],
            )
            .map_err(|e| e.to_string())?;
            id
        } else {
            conn.execute(
                "INSERT INTO slots(task_id, idx, start, \"end\") VALUES(?1,?2,?3,?4)",
                params![task_id, idx as i64, s.start, s.end],
            )
            .map_err(|e| e.to_string())?;
            conn.last_insert_rowid()
        };
        kept.insert(sid);
        write_positions(conn, sid, &s.positions).map_err(|e| e.to_string())?;
    }
    for sid in existing.keys() {
        if !kept.contains(sid) {
            let pids: Vec<i64> = {
                let mut st = conn
                    .prepare("SELECT id FROM positions WHERE slot_id=?1")
                    .map_err(|e| e.to_string())?;
                let it = st
                    .query_map(params![sid], |r| r.get::<_, i64>(0))
                    .map_err(|e| e.to_string())?;
                let mut v = Vec::new();
                for x in it {
                    v.push(x.map_err(|e| e.to_string())?);
                }
                v
            };
            for pid in pids {
                conn.execute("DELETE FROM schedules WHERE position_id=?1", params![pid])
                    .map_err(|e| e.to_string())?;
                conn.execute("DELETE FROM positions WHERE id=?1", params![pid])
                    .map_err(|e| e.to_string())?;
            }
            conn.execute("DELETE FROM slots WHERE id=?1", params![sid])
                .map_err(|e| e.to_string())?;
        }
    }
    Ok(())
}

fn rotation_of(body: &Value) -> (String, i64, i64, String, i64) {
    let mode = match body.get("rotation_mode").and_then(|x| x.as_str()) {
        Some(m) if matches!(m, "cycle" | "fixed_shift" | "shift_cycle") => m.to_string(),
        _ => "none".to_string(),
    };
    let w = body.get("rotation_work").and_then(|x| x.as_i64()).unwrap_or(1).clamp(1, 60);
    let r = body.get("rotation_rest").and_then(|x| x.as_i64()).unwrap_or(2).clamp(0, 60);
    let g = body.get("rotation_groups").and_then(|x| x.as_i64()).unwrap_or(4).clamp(1, 20);
    let anchor = body
        .get("rotation_anchor")
        .and_then(|x| x.as_str())
        .unwrap_or("")
        .trim()
        .to_string();
    (mode, w, r, anchor, g)
}

fn weights_of(body: &Value) -> (String, Option<f64>, Option<f64>, Option<f64>) {
    let mode = match body.get("weight_mode").and_then(|x| x.as_str()) {
        Some("custom") => "custom".to_string(),
        _ => "inherit".to_string(),
    };
    let f = |k: &str| {
        body.get(k)
            .and_then(|x| x.as_f64())
            .map(|v| v.clamp(0.0, 9.0))
    };
    (mode, f("weekend_weight"), f("holiday_weight"), f("night_weight"))
}

fn staffing_of(body: &Value) -> (String, bool, bool) {
    let mode = match body.get("staffing_mode").and_then(|x| x.as_str()) {
        Some(m) if matches!(m, "all_days" | "workdays" | "off_holiday" | "custom") => m.to_string(),
        _ => "all_days".to_string(),
    };
    let b = |k: &str| body.get(k).and_then(|x| x.as_bool()).unwrap_or(false);
    (mode, b("skip_weekend"), b("skip_holiday"))
}

pub fn post_tasks(conn: &Connection, body: &Value) -> Res {
    let slots = match validate_slots(body.get("slots")) {
        Ok(s) => s,
        Err(e) => return err(&e),
    };
    let name = arg_str(body, "name");
    let rid = arg_i64(body, "roster_id");
    let (smode, sw, sh) = staffing_of(body);
    let (wmode, ww, hw, nw) = weights_of(body);
    let (rmode, rw, rr, ra, rg) = rotation_of(body);
    let nm = if name.is_empty() { "未命名任务".to_string() } else { name.clone() };
    conn.execute(
        "INSERT INTO tasks(name, roster_id, staffing_mode, skip_weekend, skip_holiday, weight_mode, weekend_weight, holiday_weight, night_weight, rotation_mode, rotation_work, rotation_rest, rotation_anchor, rotation_groups) VALUES(?1,?2,?3,?4,?5,?6,?7,?8,?9,?10,?11,?12,?13,?14)",
        params![nm, rid, smode, sw as i64, sh as i64, wmode, ww, hw, nw, rmode, rw, rr, ra, rg],
    )
    .map_err(s500)?;
    let tid = conn.last_insert_rowid();
    if let Err(e) = write_task_config(conn, tid, &name, rid, &slots, &smode, sw, sh, &wmode, ww, hw, nw, &rmode, rw, rr, &ra, rg) {
        let _ = conn.execute("DELETE FROM tasks WHERE id=?1", params![tid]);
        return err(&e);
    }
    ok(json!({ "id": tid }))
}

pub fn put_task(conn: &Connection, tid: i64, body: &Value) -> Res {
    let exists: i64 = conn
        .query_row("SELECT COUNT(*) FROM tasks WHERE id=?1", params![tid], |r| r.get(0))
        .map_err(s500)?;
    if exists == 0 {
        return err_code(404, "任务不存在");
    }
    let slots = match validate_slots(body.get("slots")) {
        Ok(s) => s,
        Err(e) => return err(&e),
    };
    let (smode, sw, sh) = staffing_of(body);
    let (wmode, ww, hw, nw) = weights_of(body);
    let (rmode, rw, rr, ra, rg) = rotation_of(body);
    match write_task_config(
        conn,
        tid,
        &arg_str(body, "name"),
        arg_i64(body, "roster_id"),
        &slots,
        &smode,
        sw,
        sh,
        &wmode,
        ww,
        hw,
        nw,
        &rmode,
        rw,
        rr,
        &ra,
        rg,
    ) {
        Ok(()) => ok(json!({"ok": true})),
        Err(e) => err(&e),
    }
}

pub fn delete_task(conn: &Connection, tid: i64) -> Res {
    let _ = conn.execute("DELETE FROM staffing_periods WHERE task_id=?1", params![tid]);
    let pids: Vec<i64> = {
        let mut st = conn
            .prepare("SELECT p.id FROM positions p JOIN slots s ON s.id=p.slot_id WHERE s.task_id=?1")
            .map_err(s500)?;
        let it = st.query_map(params![tid], |r| r.get::<_, i64>(0)).map_err(s500)?;
        let mut v = Vec::new();
        for x in it {
            v.push(x.map_err(s500)?);
        }
        v
    };
    for pid in pids {
        conn.execute("DELETE FROM schedules WHERE position_id=?1", params![pid])
            .map_err(s500)?;
        conn.execute("DELETE FROM positions WHERE id=?1", params![pid])
            .map_err(s500)?;
    }
    conn.execute("DELETE FROM slots WHERE task_id=?1", params![tid])
        .map_err(s500)?;
    conn.execute("DELETE FROM schedules WHERE task_id=?1", params![tid])
        .map_err(s500)?;
    conn.execute("DELETE FROM tasks WHERE id=?1", params![tid])
        .map_err(s500)?;
    ok(json!({"ok": true}))
}

pub fn generate(conn: &Connection, tid: i64, body: &Value) -> Res {
    let year = arg_i64(body, "year").unwrap_or(0) as i32;
    let month = arg_i64(body, "month").unwrap_or(0) as u32;
    if year == 0 || !(1..=12).contains(&month) {
        return err("请指定年份和月份");
    }
    let mut start_date = arg_str(body, "start_date");
    let mut start_opt = if start_date.is_empty() {
        None
    } else {
        Some(start_date.clone())
    };
    let mut clamped = false;
    if db::lock_past_enabled(conn) {
        let today = db::today_iso();
        let last_day = last_day_of(year, month);
        let last = format!("{:04}-{:02}-{:02}", year, month, last_day);
        if last < today {
            return err(&format!(
                "该月（{}-{:02}）已全部过去，历史排班已锁定，不能重新生成",
                year, month
            ));
        }
        let first = format!("{:04}-{:02}-01", year, month);
        let need_clamp = today > first
            && start_opt.as_deref().map(|s| s < today.as_str()).unwrap_or(true);
        if need_clamp {
            clamped = true;
            start_opt = Some(today.clone());
        }
        start_date = start_opt.clone().unwrap_or_default();
    }
    let _ = start_date;
    let dry_run = body.get("dry_run").and_then(|x| x.as_bool()).unwrap_or(false);
    match sc::generate_month(conn, tid, year, month, start_opt.as_deref(), dry_run) {
        Ok(mut v) => {
            if clamped {
                v["locked_from"] = json!(start_opt);
            }
            ok(v)
        }
        Err(e) => err(&e),
    }
}

fn last_day_of(year: i32, month: u32) -> u32 {
    let (ny, nm) = if month == 12 { (year + 1, 1) } else { (year, month + 1) };
    let first_next = chrono::NaiveDate::from_ymd_opt(ny, nm, 1);
    let first_this = chrono::NaiveDate::from_ymd_opt(year, month, 1);
    match (first_next, first_this) {
        (Some(n), Some(_)) => (n - chrono::Duration::days(1)).day(),
        _ => 28,
    }
}
use chrono::Datelike;

pub fn perm_name(conn: &Connection, id: Option<i64>) -> String {
    match id {
        Some(i) => conn
            .query_row("SELECT name FROM permissions WHERE id=?1", params![i], |r| {
                r.get::<_, String>(0)
            })
            .unwrap_or_default(),
        None => String::new(),
    }
}

pub fn perm_names_str(conn: &Connection, ids: &[i64]) -> String {
    ids.iter()
        .map(|x| perm_name(conn, Some(*x)))
        .filter(|s| !s.is_empty())
        .collect::<Vec<_>>()
        .join("、")
}

fn absent_labels(kinds: &sc::Kinds) -> String {
    kinds
        .iter()
        .filter(|k| k.unavailable)
        .map(|k| k.label.clone())
        .collect::<Vec<_>>()
        .join("/")
}

pub fn get_schedule(conn: &Connection, tid: i64, year: i32, month: u32) -> Res {
    if year == 0 || !(1..=12).contains(&month) {
        return err("请指定年份和月份");
    }
    let kinds = sc::Kinds::load(conn);
    let task = match sc::load_task(conn, tid).map_err(s500)? {
        Some(t) => t,
        None => return err_code(404, "任务不存在"),
    };
    let n = last_day_of(year, month);
    let month_start = format!("{:04}-{:02}-01", year, month);
    let month_end = format!("{:04}-{:02}-{:02}", year, month, n);
    let cal = crate::calendar::Resolver::load(conn, Some(&month_start), Some(&month_end));
    let periods = crate::calendar::period_modes(conn, task.id, &month_start, &month_end);
    let mut days = Vec::new();
    for d in 1..=n {
        if let Some(date) = chrono::NaiveDate::from_ymd_opt(year, month, d) {
            let ds = date.format("%Y-%m-%d").to_string();
            let di = cal.info(&ds);
            let mode = periods
                .get(&ds)
                .map(|x| x.as_str())
                .unwrap_or(task.staffing_mode.as_str());
            let skip = sc::Task::skip_reason_with(mode, task.skip_weekend, task.skip_holiday, &cal, &ds);
            days.push(json!({
                "date": ds,
                "day": d,
                "weekday": date.weekday().num_days_from_monday(),
                "day_type": di.kind,
                "day_type_label": crate::calendar::kind_label(&di.kind),
                "holiday_name": di.name,
                "is_weekend": di.kind == crate::calendar::K_WEEKEND,
                "staffed": skip.is_none(),
                "skip_reason": skip.unwrap_or(""),
                "staffing_mode": mode,
            }));
        }
    }
    let d0 = days
        .first()
        .and_then(|v| v["date"].as_str())
        .unwrap_or("")
        .to_string();
    let d1 = format!("{}z", days.last().and_then(|v| v["date"].as_str()).unwrap_or(""));

    let mut att: HashMap<(i64, String), String> = HashMap::new();
    {
        let mut st = conn
            .prepare("SELECT person_id, date, kind FROM attendance WHERE date>=?1 AND date<?2")
            .map_err(s500)?;
        let it = st
            .query_map(params![d0, d1], |r| {
                Ok((
                    (r.get::<_, i64>(0)?, r.get::<_, String>(1)?),
                    r.get::<_, String>(2)?,
                ))
            })
            .map_err(s500)?;
        for x in it {
            let (k, v) = x.map_err(s500)?;
            att.insert(k, v);
        }
    }

    let mut cells: HashMap<String, HashMap<String, Vec<Value>>> = HashMap::new();
    {
        let mut st = conn
            .prepare(
                "SELECT sc.date, sc.slot_id, sc.position_id, sc.person_id, sc.cover_of, \
                 pe.name, pe.code FROM schedules sc JOIN persons pe ON pe.id=sc.person_id \
                 WHERE sc.task_id=?1 AND sc.date>=?2 AND sc.date<?3 ORDER BY sc.date, sc.id",
            )
            .map_err(s500)?;
        let it = st
            .query_map(params![tid, d0, d1], |r| {
                Ok((
                    r.get::<_, String>(0)?,
                    r.get::<_, i64>(1)?,
                    r.get::<_, i64>(2)?,
                    r.get::<_, i64>(3)?,
                    r.get::<_, Option<i64>>(4)?,
                    r.get::<_, String>(5)?,
                ))
            })
            .map_err(s500)?;
        for x in it {
            let (date, slot_id, pos_id, pid, cover_of, name) = x.map_err(s500)?;
            let kind = kinds.norm(att.get(&(pid, date.clone())).map(|s| s.as_str())).to_string();
            let entry = cells.entry(date).or_default().entry(pos_id.to_string()).or_default();
            entry.push(json!({
                "person_id": pid,
                "name": name,
                "cover_of": cover_of,
                "slot_id": slot_id,
                "kind": kind,
                "kind_label": kinds.label(Some(&kind)),
            }));
        }
    }

    let slots: Vec<Value> = task
        .slots
        .iter()
        .map(|s| {
            let positions: Vec<Value> = s
                .positions
                .iter()
                .map(|p| {
                    let joined = perm_names_str(conn, &p.perm_ids);
                    let pn = if joined.is_empty() { perm_name(conn, p.perm_id) } else { joined };
                    json!({
                        "id": p.id, "name": p.name, "perm_id": p.perm_id,
                        "perm_ids": p.perm_ids, "perm_name": pn,
                    })
                })
                .collect();
            json!({ "id": s.id, "start": s.start, "end": s.end, "positions": positions })
        })
        .collect();

    ok(json!({
        "days": days, "slots": slots, "cells": cells,
        "task": { "id": task.id, "name": task.name },
    }))
}

pub fn assign(conn: &Connection, tid: i64, body: &Value) -> Res {
    let date = arg_str(body, "date");
    let position_id = match arg_i64(body, "position_id") {
        Some(v) => v,
        None => return err("缺少参数"),
    };
    if date.is_empty() {
        return err("缺少参数");
    }
    if let Some((start, end)) = parse_date_span(&date) {
        let _ = (start, end);
    }
    let today = db::today_iso();
    if db::lock_past_enabled(conn) && date < today {
        return err(&format!(
            "历史排班已锁定：{} 早于今天，不允许修改（可在「设置 → 排班规则」关闭「锁定历史排班」）",
            date
        ));
    }
    let kinds = sc::Kinds::load(conn);

    let (slot_id, pos_perm_id, pos_perm_ids) = {
        let mut st = conn
            .prepare(
                "SELECT po.slot_id, po.perm_id, po.perm_ids, s.task_id \
                 FROM positions po JOIN slots s ON s.id=po.slot_id WHERE po.id=?1",
            )
            .map_err(s500)?;
        let mut rows = st.query(params![position_id]).map_err(s500)?;
        match rows.next().map_err(s500)? {
            Some(r) => {
                let task_of_slot: i64 = r.get(3).map_err(s500)?;
                if task_of_slot != tid {
                    return err("岗位不属于该任务");
                }
                (
                    r.get::<_, i64>(0).map_err(s500)?,
                    r.get::<_, Option<i64>>(1).map_err(s500)?,
                    loads_any(&r.get::<_, Option<String>>(2).map_err(s500)?.unwrap_or_default()),
                )
            }
            None => return err_code(404, "岗位不存在"),
        }
    };
    let (slot_start, slot_end) = {
        let mut st = conn
            .prepare("SELECT start, \"end\" FROM slots WHERE id=?1")
            .map_err(s500)?;
        st.query_row(params![slot_id], |r| {
            Ok((r.get::<_, String>(0)?, r.get::<_, String>(1)?))
        })
        .map_err(s500)?
    };

    let roster_id: i64 = conn
        .query_row("SELECT roster_id FROM tasks WHERE id=?1", params![tid], |r| r.get(0))
        .map_err(s500)?;
    let roster_ids: HashSet<i64> = {
        let mut st = conn
            .prepare("SELECT id FROM persons WHERE roster_id=?1")
            .map_err(s500)?;
        let it = st.query_map(params![roster_id], |r| r.get::<_, i64>(0)).map_err(s500)?;
        let mut s = HashSet::new();
        for x in it {
            s.insert(x.map_err(s500)?);
        }
        s
    };

    let cur: Option<i64> = {
        let mut st = conn
            .prepare(
                "SELECT person_id FROM schedules WHERE task_id=?1 AND date=?2 AND position_id=?3 \
                 AND cover_of IS NULL",
            )
            .map_err(s500)?;
        let mut rows = st.query(params![tid, date, position_id]).map_err(s500)?;
        match rows.next().map_err(s500)? {
            Some(r) => Some(r.get::<_, i64>(0).map_err(s500)?),
            None => None,
        }
    };

    let person_opt = arg_i64(body, "person_id");
    let person_id = match person_opt {
        None => {
            if let Some(cur_pid) = cur {
                conn.execute(
                    "DELETE FROM schedules WHERE task_id=?1 AND date=?2 AND position_id=?3 \
                     AND (person_id=?4 OR cover_of=?4)",
                    params![tid, date, position_id, cur_pid],
                )
                .map_err(s500)?;
            }
            return ok(json!({"ok": true}));
        }
        Some(p) => p,
    };

    if !roster_ids.contains(&person_id) {
        return err("该人员不在此任务名单中");
    }
    let person = match sc::load_person(conn, person_id).map_err(s500)? {
        Some(p) => p,
        None => return err_code(404, "人员不存在"),
    };
    if person.status == "disabled" {
        return err("该人员已停用，请先恢复后再排班");
    }
    let ak = sc::attendance_kind(conn, person_id, &date).map_err(s500)?;
    if kinds.absent(ak.as_deref()) {
        return err(&format!("该人员当天已登记不在岗（{}）", absent_labels(&kinds)));
    }
    let need: Vec<i64> = if pos_perm_ids.as_array().map(|a| !a.is_empty()).unwrap_or(false) {
        ints_of(&pos_perm_ids)
    } else {
        pos_perm_id.into_iter().collect()
    };
    if !need.is_empty() {
        let have: HashSet<i64> = person.perm_ids.iter().copied().collect();
        let missing: Vec<String> = need
            .iter()
            .filter(|x| !have.contains(x))
            .map(|x| perm_name(conn, Some(*x)))
            .collect();
        if !missing.is_empty() {
            return err(&format!("该人员缺少岗位所需权限：{}", missing.join("、")));
        }
    }
    let multi = db::multi_shift_enabled(conn);
    let others: Vec<sc::Interval> = sc::busy_intervals(conn, person_id, &date, None)
        .map_err(s500)?
        .into_iter()
        .filter(|b| b.task_id != tid)
        .collect();
    if sc::has_conflict(&others, &slot_start, &slot_end, None, multi) {
        return err(if multi {
            "该人员该时段已有排班"
        } else {
            "该人员当天已有排班"
        });
    }
    if db::avoid_repeat_slot_enabled(conn) {
        let y = sc::yesterday_slots(conn, tid, &date).map_err(s500)?;
        if y.get(&person_id) == Some(&slot_id) && cur != Some(person_id) {
            return err("该人员昨天上的是同一班次，需保持轮动");
        }
    }
    {
        let limits = sc::Limits::load(conn);
        if let Err(e) = sc::validate_limits(
            conn,
            person_id,
            &date,
            &slot_start,
            &slot_end,
            &limits,
            Some((tid, position_id)),
        ) {
            return err(&e);
        }
    }

    conn.execute(
        "DELETE FROM schedules WHERE task_id=?1 AND date=?2 AND person_id=?3 \
         AND NOT (position_id=?4 AND cover_of IS NULL)",
        params![tid, date, person_id, position_id],
    )
    .map_err(s500)?;
    let mut cur2 = cur;
    if let Some(c) = cur {
        if c != person_id {
            conn.execute(
                "DELETE FROM schedules WHERE task_id=?1 AND date=?2 AND position_id=?3 \
                 AND (person_id=?4 OR cover_of=?4)",
                params![tid, date, position_id, c],
            )
            .map_err(s500)?;
            cur2 = None;
        }
    }
    if cur2.is_none() {
        sc::insert_schedule(conn, tid, &date, slot_id, position_id, person_id, None)
            .map_err(s500)?;
    }
    ok(json!({"ok": true}))
}

fn parse_date_span(_d: &str) -> Option<(String, String)> {
    None
}

pub fn get_attendance(conn: &Connection, date: &str) -> Res {
    if date.is_empty() {
        return err("缺少日期");
    }
    let kinds = sc::Kinds::load(conn);
    let perms: HashMap<i64, String> = {
        let mut st = conn.prepare("SELECT id, name FROM permissions").map_err(s500)?;
        let it = st
            .query_map([], |r| Ok((r.get::<_, i64>(0)?, r.get::<_, String>(1)?)))
            .map_err(s500)?;
        let mut m = HashMap::new();
        for x in it {
            let (k, v) = x.map_err(s500)?;
            m.insert(k, v);
        }
        m
    };
    #[derive(Clone)]
    struct Row {
        task_id: i64,
        task_name: String,
        roster_id: i64,
        roster_name: String,
        slot_id: i64,
        start: String,
        end: String,
        position_id: i64,
        position_name: String,
        person_id: i64,
        person_name: String,
        cover_of: Option<i64>,
    }
    let rows: Vec<Row> = {
        let mut st = conn
            .prepare(
                "SELECT sc.task_id, t.name, t.roster_id, COALESCE(ro.name,''), sc.slot_id, \
                 s.start, s.\"end\", sc.position_id, po.name, po.perm_id, po.perm_ids, \
                 sc.person_id, pe.name, sc.cover_of \
                 FROM schedules sc JOIN tasks t ON t.id=sc.task_id \
                 LEFT JOIN rosters ro ON ro.id=t.roster_id \
                 JOIN slots s ON s.id=sc.slot_id \
                 JOIN positions po ON po.id=sc.position_id \
                 JOIN persons pe ON pe.id=sc.person_id \
                 WHERE sc.date=?1 ORDER BY t.id, s.idx, po.id, sc.id",
            )
            .map_err(s500)?;
        let it = st
            .query_map(params![date], |r| {
                Ok(Row {
                    task_id: r.get(0)?,
                    task_name: r.get(1)?,
                    roster_id: r.get(2)?,
                    roster_name: r.get(3)?,
                    slot_id: r.get(4)?,
                    start: r.get(5)?,
                    end: r.get(6)?,
                    position_id: r.get(7)?,
                    position_name: r.get(8)?,
                    person_id: r.get(11)?,
                    person_name: r.get(12)?,
                    cover_of: r.get(13)?,
                })
            })
            .map_err(s500)?;
        let mut v = Vec::new();
        for x in it {
            v.push(x.map_err(s500)?);
        }
        v
    };
    let _ = &perms;
    let mut grouped: HashMap<(i64, i64), Value> = HashMap::new();
    let mut order: Vec<(i64, i64)> = Vec::new();
    let mut perm_of: HashMap<(i64, i64), String> = HashMap::new();
    for r in &rows {
        let key = (r.task_id, r.position_id);
        if !grouped.contains_key(&key) {
            order.push(key);
            grouped.insert(
                key,
                json!({
                    "task_id": r.task_id, "task_name": r.task_name,
                    "roster_id": r.roster_id, "roster_name": r.roster_name,
                    "slot_id": r.slot_id, "start": r.start, "end": r.end,
                    "position_id": r.position_id, "position_name": r.position_name,
                    "perm_name": "", "base": Value::Null, "covers": [],
                }),
            );
        }
        let item = json!({
            "person_id": r.person_id, "name": r.person_name, "kind": Value::Null, "reason": "",
        });
        let g = grouped.get_mut(&key).unwrap();
        if r.cover_of.is_none() {
            g["base"] = item;
        } else {
            g["covers"].as_array_mut().unwrap().push(item);
        }
    }
    // perm_name per position
    {
        let mut st = conn
            .prepare("SELECT id, perm_id, perm_ids FROM positions")
            .map_err(s500)?;
        let it = st
            .query_map([], |r| {
                Ok((
                    r.get::<_, i64>(0)?,
                    r.get::<_, Option<i64>>(1)?,
                    r.get::<_, Option<String>>(2)?,
                ))
            })
            .map_err(s500)?;
        for x in it {
            let (pid, perm_id, raw) = x.map_err(s500)?;
            let ids = loads_any(&raw.unwrap_or_default());
            let joined = perm_names_str(conn, &ints_of(&ids));
            let name = if joined.is_empty() {
                perm_name(conn, perm_id)
            } else {
                joined
            };
            perm_of.insert((0, pid), name);
        }
    }
    let mut rec_map: HashMap<i64, (String, String, String, i64, String)> = HashMap::new();
    {
        let mut st = conn
            .prepare(
                "SELECT a.person_id, a.kind, a.reason, pe.name, pe.roster_id, \
                 COALESCE(ro.name,'') FROM attendance a JOIN persons pe ON pe.id=a.person_id \
                 LEFT JOIN rosters ro ON ro.id=pe.roster_id WHERE a.date=?1",
            )
            .map_err(s500)?;
        let it = st
            .query_map(params![date], |r| {
                Ok((
                    r.get::<_, i64>(0)?,
                    (
                        r.get::<_, String>(1)?,
                        r.get::<_, Option<String>>(2)?.unwrap_or_default(),
                        r.get::<_, String>(3)?,
                        r.get::<_, i64>(4)?,
                        r.get::<_, String>(5)?,
                    ),
                ))
            })
            .map_err(s500)?;
        for x in it {
            let (pid, v) = x.map_err(s500)?;
            rec_map.insert(pid, v);
        }
    }
    for key in &order {
        let g = grouped.get_mut(key).unwrap();
        if let Some(p) = perm_of.get(&(0, key.1)) {
            g["perm_name"] = json!(p);
        }
        let mut pids: Vec<i64> = Vec::new();
        if let Some(b) = g["base"].as_object() {
            if let Some(pid) = b.get("person_id").and_then(|v| v.as_i64()) {
                pids.push(pid);
            }
        }
        if let Some(cs) = g["covers"].as_array() {
            for c in cs {
                if let Some(pid) = c.get("person_id").and_then(|v| v.as_i64()) {
                    pids.push(pid);
                }
            }
        }
        for pid in pids {
            if let Some((kind, reason, _n, _r, _rn)) = rec_map.get(&pid) {
                let k = kinds.norm(Some(kind)).to_string();
                let set = |target: &mut Value| {
                    if target.get("person_id").and_then(|v| v.as_i64()) == Some(pid) {
                        target["kind"] = json!(k);
                        target["reason"] = json!(reason);
                    }
                };
                let mut base = g["base"].clone();
                set(&mut base);
                g["base"] = base;
                let mut covers = g["covers"].as_array().cloned().unwrap_or_default();
                for c in covers.iter_mut() {
                    set(c);
                }
                g["covers"] = Value::Array(covers);
            }
        }
    }
    let mut scheduled: HashSet<i64> = HashSet::new();
    for key in &order {
        let g = &grouped[key];
        if let Some(pid) = g["base"].get("person_id").and_then(|v| v.as_i64()) {
            scheduled.insert(pid);
        }
        if let Some(cs) = g["covers"].as_array() {
            for c in cs {
                if let Some(pid) = c.get("person_id").and_then(|v| v.as_i64()) {
                    scheduled.insert(pid);
                }
            }
        }
    }
    let mut extra = Vec::new();
    for (pid, (kind, reason, name, roster_id, roster_name)) in &rec_map {
        if scheduled.contains(pid) {
            continue;
        }
        extra.push(json!({
            "person_id": pid, "name": name, "roster_id": roster_id,
            "roster_name": roster_name, "kind": kinds.norm(Some(kind)),
            "reason": reason,
        }));
    }
    let groups: Vec<Value> = order.iter().map(|k| grouped[k].clone()).collect();
    ok(json!({ "date": date, "groups": groups, "extra_records": extra }))
}

pub fn post_attendance(conn: &Connection, body: &Value) -> Res {
    let person_id = match arg_i64(body, "person_id") {
        Some(v) => v,
        None => return err("参数错误"),
    };
    let date = arg_str(body, "date");
    let kind = arg_str(body, "kind");
    if date.is_empty() || kind.is_empty() {
        return err("参数错误");
    }
    let kinds = sc::Kinds::load(conn);
    if !kinds.iter().any(|k| k.kind == kind) {
        return err("参数错误");
    }
    if kind == "normal" {
        conn.execute(
            "DELETE FROM attendance WHERE person_id=?1 AND date=?2",
            params![person_id, date],
        )
        .map_err(s500)?;
        conn.execute(
            "DELETE FROM schedules WHERE cover_of=?1 AND date=?2",
            params![person_id, date],
        )
        .map_err(s500)?;
    } else {
        let reason = arg_str(body, "reason");
        let n = conn
            .execute(
                "UPDATE attendance SET kind=?1, reason=?2 WHERE person_id=?3 AND date=?4",
                params![kind, reason, person_id, date],
            )
            .map_err(s500)?;
        if n == 0 {
            conn.execute(
                "INSERT INTO attendance(person_id, date, kind, reason) VALUES(?1,?2,?3,?4)",
                params![person_id, date, kind, reason],
            )
            .map_err(s500)?;
        }
    }
    ok(json!({"ok": true}))
}

pub fn post_attendance_range(conn: &Connection, body: &Value) -> Res {
    let person_id = match arg_i64(body, "person_id") {
        Some(v) => v,
        None => return err("参数错误"),
    };
    let kind = arg_str(body, "kind");
    let kinds = sc::Kinds::load(conn);
    if !kinds.iter().any(|k| k.kind == kind) {
        return err("参数错误");
    }
    let (d0, d1) = match (
        chrono::NaiveDate::parse_from_str(&arg_str(body, "start"), "%Y-%m-%d"),
        chrono::NaiveDate::parse_from_str(&arg_str(body, "end"), "%Y-%m-%d"),
    ) {
        (Ok(a), Ok(b)) => (a, b),
        _ => return err("日期格式应为 YYYY-MM-DD"),
    };
    if d1 < d0 {
        return err("结束日期不能早于开始日期");
    }
    if (d1 - d0).num_days() > 366 {
        return err("时间范围过大（最多 366 天）");
    }
    let exists: i64 = conn
        .query_row("SELECT COUNT(*) FROM persons WHERE id=?1", params![person_id], |r| r.get(0))
        .map_err(s500)?;
    if exists == 0 {
        return err("人员不存在");
    }
    let reason = arg_str(body, "reason");
    let mut cur = d0;
    let mut days = 0;
    while cur <= d1 {
        let date = cur.format("%Y-%m-%d").to_string();
        if kind == "normal" {
            conn.execute(
                "DELETE FROM attendance WHERE person_id=?1 AND date=?2",
                params![person_id, date],
            )
            .map_err(s500)?;
        } else {
            let n = conn
                .execute(
                    "UPDATE attendance SET kind=?1, reason=?2 WHERE person_id=?3 AND date=?4",
                    params![kind, reason, person_id, date],
                )
                .map_err(s500)?;
            if n == 0 {
                conn.execute(
                    "INSERT INTO attendance(person_id, date, kind, reason) VALUES(?1,?2,?3,?4)",
                    params![person_id, date, kind, reason],
                )
                .map_err(s500)?;
            }
        }
        days += 1;
        cur += chrono::Duration::days(1);
    }
    ok(json!({ "days": days }))
}

pub fn delete_attendance(conn: &Connection, person_id: i64, date: &str) -> Res {
    if date.is_empty() {
        return err("缺少参数");
    }
    conn.execute(
        "DELETE FROM attendance WHERE person_id=?1 AND date=?2",
        params![person_id, date],
    )
    .map_err(s500)?;
    conn.execute(
        "DELETE FROM schedules WHERE cover_of=?1 AND date=?2",
        params![person_id, date],
    )
    .map_err(s500)?;
    ok(json!({"ok": true}))
}

pub fn cover_suggest(
    conn: &Connection,
    task_id: i64,
    date: &str,
    position_id: i64,
) -> Res {
    match sc::suggest_covers(conn, task_id, date, position_id, None) {
        Ok(v) => ok(Value::Array(v)),
        Err(e) => err(&e),
    }
}

pub fn cover_apply(conn: &Connection, body: &Value) -> Res {
    let task_id = arg_i64(body, "task_id");
    let date = arg_str(body, "date");
    let position_id = arg_i64(body, "position_id");
    let person_id = arg_i64(body, "person_id");
    let (tid, pos, pid) = match (task_id, position_id, person_id) {
        (Some(a), Some(b), Some(c)) if !date.is_empty() => (a, b, c),
        _ => return err("缺少参数"),
    };
    if db::lock_past_enabled(conn) && date.to_string() < db::today_iso() {
        return err(&format!(
            "历史排班已锁定：{} 早于今天，不允许修改（可在「设置 → 排班规则」关闭「锁定历史排班」）",
            date
        ));
    }
    match sc::apply_cover(conn, tid, &date, pos, pid) {
        Ok(()) => ok(json!({"ok": true})),
        Err(e) => err(&e),
    }
}

pub fn cover_remove(conn: &Connection, task_id: i64, date: &str, position_id: i64) -> Res {
    if db::lock_past_enabled(conn) && date.to_string() < db::today_iso() {
        return err(&format!(
            "历史排班已锁定：{} 早于今天，不允许修改（可在「设置 → 排班规则」关闭「锁定历史排班」）",
            date
        ));
    }
    sc::remove_cover(conn, task_id, date, position_id).map_err(s500)?;
    ok(json!({"ok": true}))
}

fn stats_range(year: i32, month: i64) -> (String, String) {
    if year > 0 {
        if (1..=12).contains(&month) {
            let last = last_day_of(year, month as u32);
            return (
                format!("{:04}-{:02}-01", year, month),
                format!("{:04}-{:02}-{:02}", year, month, last),
            );
        }
        return (format!("{:04}-01-01", year), format!("{:04}-12-31", year));
    }
    ("0000-01-01".to_string(), "9999-12-31".to_string())
}

pub fn get_stats(conn: &Connection, year: i32, month: i64) -> Res {
    let kinds = sc::Kinds::load(conn);
    let (y0, y1) = stats_range(year, month);
    let persons: Vec<sc::Person> = {
        let mut st = conn
            .prepare(&format!("SELECT {} FROM persons ORDER BY roster_id, id", PERSON_COLS))
            .map_err(s500)?;
        let it = st
            .query_map([], |r| {
                Ok(sc::Person {
                    id: r.get(0)?,
                    roster_id: r.get(1)?,
                    name: r.get(2)?,
                    code: r.get::<_, Option<String>>(3)?.unwrap_or_default(),
                    phone: r.get::<_, Option<String>>(4)?.unwrap_or_default(),
                    category_id: r.get(5)?,
                    perm_ids: Vec::new(),
                    preferred_perm_id: r.get(7)?,
                    remark: String::new(),
                    status: r.get::<_, Option<String>>(9)?.unwrap_or_else(|| "active".into()),
                    deleted_at: None,
                })
            })
            .map_err(s500)?;
        let mut v = Vec::new();
        for x in it {
            v.push(x.map_err(s500)?);
        }
        v
    };
    let mut roster_name: HashMap<i64, String> = HashMap::new();
    {
        let mut st = conn.prepare("SELECT id, name FROM rosters").map_err(s500)?;
        let it = st
            .query_map([], |r| Ok((r.get::<_, i64>(0)?, r.get::<_, String>(1)?)))
            .map_err(s500)?;
        for x in it {
            let (k, v) = x.map_err(s500)?;
            roster_name.insert(k, v);
        }
    }
    let att: HashMap<(i64, String), String> = {
        let mut st = conn
            .prepare("SELECT person_id, date, kind FROM attendance WHERE date>=?1 AND date<=?2")
            .map_err(s500)?;
        let it = st
            .query_map(params![y0, y1], |r| {
                Ok((
                    (r.get::<_, i64>(0)?, r.get::<_, String>(1)?),
                    r.get::<_, String>(2)?,
                ))
            })
            .map_err(s500)?;
        let mut m = HashMap::new();
        for x in it {
            let (k, v) = x.map_err(s500)?;
            m.insert(k, v);
        }
        m
    };
    // agg[(task,person)]
    #[derive(Clone)]
    struct Agg {
        counts: HashMap<String, i64>,
        total: f64,
        workday: i64,
        weekend: i64,
        holiday: i64,
    }
    let cal = crate::calendar::Resolver::load(conn, Some(&y0), Some(&y1));
    let tws = crate::calendar::load_task_weights(conn);
    let mut agg: HashMap<(i64, i64), Agg> = HashMap::new();
    {
        let mut st = conn
            .prepare(
                "SELECT sc.person_id, sc.task_id, sc.date, s.start, s.\"end\" \
                 FROM schedules sc JOIN slots s ON s.id=sc.slot_id \
                 WHERE sc.date>=?1 AND sc.date<=?2 \
                 ORDER BY sc.task_id, sc.person_id, sc.date, sc.id",
            )
            .map_err(s500)?;
        let it = st
            .query_map(params![y0, y1], |r| {
                Ok((
                    r.get::<_, i64>(0)?,
                    r.get::<_, i64>(1)?,
                    r.get::<_, String>(2)?,
                    r.get::<_, String>(3)?,
                    r.get::<_, String>(4)?,
                ))
            })
            .map_err(s500)?;
        for x in it {
            let (pid, tid, date, st_, en) = x.map_err(s500)?;
            let k = kinds.norm(att.get(&(pid, date.clone())).map(|s| s.as_str())).to_string();
            let mult = cal.multiplier(tws.get(&tid), &date, &st_, &en);
            let e = agg.entry((tid, pid)).or_insert_with(|| Agg {
                counts: kinds.iter().map(|x| (x.kind.clone(), 0i64)).collect(),
                total: 0.0,
                workday: 0,
                weekend: 0,
                holiday: 0,
            });
            *e.counts.entry(k.clone()).or_insert(0) += 1;
            e.total += kinds.weight(Some(&k)) * mult;
            match cal.group(&date) {
                "weekend" => e.weekend += 1,
                "holiday" => e.holiday += 1,
                _ => e.workday += 1,
            }
        }
    }
    let make_row = |p: &sc::Person, task_id: i64, task_name: &str| -> Value {
        let a = agg.get(&(task_id, p.id)).cloned().unwrap_or_else(|| Agg {
            counts: kinds.iter().map(|x| (x.kind.clone(), 0i64)).collect(),
            total: 0.0,
            workday: 0,
            weekend: 0,
            holiday: 0,
        });
        let count: i64 = a.counts.values().sum();
        let mut row = json!({
            "person_id": p.id, "name": p.name, "code": p.code,
            "roster_id": p.roster_id,
            "roster_name": roster_name.get(&p.roster_id).cloned().unwrap_or_default(),
            "task_id": task_id, "task_name": task_name,
            "count": count,
            "total": (a.total * 100.0).round() / 100.0,
            "workday": a.workday,
            "weekend": a.weekend,
            "holiday": a.holiday,
        });
        for k in kinds.iter() {
            row[k.kind.clone()] = json!(a.counts.get(&k.kind).copied().unwrap_or(0));
        }
        row
    };
    let mut by_roster: HashMap<i64, Vec<&sc::Person>> = HashMap::new();
    for p in &persons {
        by_roster.entry(p.roster_id).or_default().push(p);
    }
    let mut out: Vec<Value> = Vec::new();
    let mut used: HashSet<i64> = HashSet::new();
    let tasks: Vec<(i64, String, i64)> = {
        let mut st = conn
            .prepare("SELECT id, name, roster_id FROM tasks ORDER BY id")
            .map_err(s500)?;
        let it = st
            .query_map([], |r| {
                Ok((r.get::<_, i64>(0)?, r.get::<_, String>(1)?, r.get::<_, i64>(2)?))
            })
            .map_err(s500)?;
        let mut v = Vec::new();
        for x in it {
            v.push(x.map_err(s500)?);
        }
        v
    };
    for (tid, tname, rid) in &tasks {
        if let Some(list) = by_roster.get(rid) {
            for p in list {
                used.insert(p.id);
                out.push(make_row(p, *tid, tname));
            }
        }
    }
    for p in &persons {
        if !used.contains(&p.id) {
            out.push(make_row(p, 0, ""));
        }
    }
    ok(Value::Array(out))
}

pub fn get_stats_detail(
    conn: &Connection,
    person_id: i64,
    task_id: Option<i64>,
    year: i32,
    month: i64,
) -> Res {
    let kinds = sc::Kinds::load(conn);
    let (y0, y1) = stats_range(year, month);
    let cal = crate::calendar::Resolver::load(conn, Some(&y0), Some(&y1));
    let tws = crate::calendar::load_task_weights(conn);
    let mut sql = String::from(
        "SELECT sc.task_id, sc.date, sc.position_id, t.name, s.start, s.\"end\", po.name, \
         sc.cover_of, pc.name FROM schedules sc JOIN tasks t ON t.id=sc.task_id \
         JOIN slots s ON s.id=sc.slot_id JOIN positions po ON po.id=sc.position_id \
         LEFT JOIN persons pc ON pc.id=sc.cover_of \
         WHERE sc.person_id=?1 AND sc.date>=?2 AND sc.date<=?3",
    );
    if task_id.is_some() {
        sql.push_str(" AND sc.task_id=?4");
    }
    sql.push_str(" ORDER BY sc.date, s.idx");
    let mut st = conn.prepare(&sql).map_err(s500)?;
    let mapper = |r: &rusqlite::Row| -> rusqlite::Result<(i64, String, i64, String, String, String, String, Option<i64>, Option<String>)> {
        Ok((
            r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?, r.get(4)?, r.get(5)?,
            r.get(6)?, r.get(7)?, r.get(8)?,
        ))
    };
    let rows: Vec<_> = if let Some(t) = task_id {
        st.query_map(params![person_id, y0, y1, t], mapper)
            .map_err(s500)?
            .collect::<Result<Vec<_>, _>>()
            .map_err(s500)?
    } else {
        st.query_map(params![person_id, y0, y1], mapper)
            .map_err(s500)?
            .collect::<Result<Vec<_>, _>>()
            .map_err(s500)?
    };

    let mut att: HashMap<String, (String, String)> = HashMap::new();
    {
        let mut st = conn
            .prepare("SELECT date, kind, reason FROM attendance WHERE person_id=?1 AND date>=?2 AND date<=?3")
            .map_err(s500)?;
        let it = st
            .query_map(params![person_id, y0, y1], |r| {
                Ok((
                    r.get::<_, String>(0)?,
                    (
                        r.get::<_, String>(1)?,
                        r.get::<_, Option<String>>(2)?.unwrap_or_default(),
                    ),
                ))
            })
            .map_err(s500)?;
        for x in it {
            let (d, v) = x.map_err(s500)?;
            att.insert(d, v);
        }
    }
    let mut coverers: HashMap<(i64, String, i64), Vec<String>> = HashMap::new();
    {
        let mut sql = String::from(
            "SELECT sc.task_id, sc.date, sc.position_id, p.name FROM schedules sc \
             JOIN persons p ON p.id=sc.person_id WHERE sc.cover_of=?1 AND sc.date>=?2 AND sc.date<=?3",
        );
        if task_id.is_some() {
            sql.push_str(" AND sc.task_id=?4");
        }
        let mut st = conn.prepare(&sql).map_err(s500)?;
        let list: Vec<(i64, String, i64, String)> = if let Some(t) = task_id {
            let it = st
                .query_map(params![person_id, y0, y1, t], |r| {
                    Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?))
                })
                .map_err(s500)?;
            it.collect::<Result<Vec<_>, _>>().map_err(s500)?
        } else {
            let it = st
                .query_map(params![person_id, y0, y1], |r| {
                    Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?))
                })
                .map_err(s500)?;
            it.collect::<Result<Vec<_>, _>>().map_err(s500)?
        };
        for (tid, d, pid, name) in list {
            coverers.entry((tid, d, pid)).or_default().push(name);
        }
    }

    let mut out = Vec::new();
    for (tid, date, pos_id, task_name, start, end, pos_name, cover_of, cover_of_name) in rows {
        let (kind_raw, reason) = att.get(&date).cloned().unwrap_or(("normal".into(), String::new()));
        let kind = kinds.norm(Some(&kind_raw)).to_string();
        let di = cal.info(&date);
        let dw = cal.multiplier(tws.get(&tid), &date, &start, &end);
        out.push(json!({
            "date": date,
            "task_name": task_name,
            "time": format!("{}-{}", start, end),
            "position_name": pos_name,
            "day_type": di.kind,
            "day_type_label": crate::calendar::kind_label(&di.kind),
            "holiday_name": di.name,
            "day_weight": dw,
            "score": (kinds.weight(Some(&kind)) * dw * 100.0).round() / 100.0,
            "kind": kind,
            "kind_label": kinds.label(Some(&kind)),
            "weight": kinds.weight(Some(&kind)),
            "reason": reason,
            "is_cover": cover_of.is_some(),
            "cover_of_name": cover_of_name.unwrap_or_default(),
            "covered_by": coverers.get(&(tid, date.clone(), pos_id)).cloned().unwrap_or_default(),
        }));
    }
    ok(Value::Array(out))
}

pub fn repair_covers(conn: &Connection) -> Res {
    let (removed, promoted) = sc::repair_orphan_covers(conn).map_err(s500)?;
    ok(json!({ "removed": removed, "promoted": promoted }))
}

pub fn selfcheck(conn: &Connection) -> Res {
    let kinds = sc::Kinds::load(conn);
    let mut checks: Vec<Value> = Vec::new();
    let mut add = |name: &str, items: Vec<Value>| {
        checks.push(json!({ "name": name, "count": items.len(), "items": items.iter().take(10).cloned().collect::<Vec<_>>() }));
    };

    let tasks: HashSet<i64> = {
        let mut st = conn.prepare("SELECT id FROM tasks").unwrap();
        st.query_map([], |r| r.get::<_, i64>(0)).unwrap().filter_map(|x| x.ok()).collect()
    };
    let persons: HashSet<i64> = {
        let mut st = conn.prepare("SELECT id FROM persons").unwrap();
        st.query_map([], |r| r.get::<_, i64>(0)).unwrap().filter_map(|x| x.ok()).collect()
    };
    let perms: HashSet<i64> = {
        let mut st = conn.prepare("SELECT id FROM permissions").unwrap();
        st.query_map([], |r| r.get::<_, i64>(0)).unwrap().filter_map(|x| x.ok()).collect()
    };
    let mut slots: HashMap<i64, i64> = HashMap::new();
    {
        let mut st = conn.prepare("SELECT id, task_id FROM slots").unwrap();
        for x in st.query_map([], |r| Ok((r.get::<_, i64>(0)?, r.get::<_, i64>(1)?))).unwrap() {
            if let Ok((k, v)) = x { slots.insert(k, v); }
        }
    }
    let mut positions: HashMap<i64, (i64, Option<i64>)> = HashMap::new();
    {
        let mut st = conn.prepare("SELECT id, slot_id, perm_id FROM positions").unwrap();
        for x in st.query_map([], |r| Ok((r.get::<_, i64>(0)?, r.get::<_, i64>(1)?, r.get::<_, Option<i64>>(2)?))).unwrap() {
            if let Ok((k, a, b)) = x { positions.insert(k, (a, b)); }
        }
    }

    let mut orphan: Vec<Value> = Vec::new();
    {
        let mut st = conn
            .prepare("SELECT id, task_id, slot_id, position_id, person_id FROM schedules")
            .unwrap();
        let it = st
            .query_map([], |r| {
                Ok((
                    r.get::<_, i64>(0)?,
                    r.get::<_, i64>(1)?,
                    r.get::<_, i64>(2)?,
                    r.get::<_, i64>(3)?,
                    r.get::<_, i64>(4)?,
                ))
            })
            .unwrap();
        for x in it {
            if let Ok((id, tid, sid, pid, peid)) = x {
                if !tasks.contains(&tid) {
                    orphan.push(json!({"表":"schedules","行":id,"原因":format!("task_id={} 不存在", tid)}));
                }
                if !slots.contains_key(&sid) {
                    orphan.push(json!({"表":"schedules","行":id,"原因":format!("slot_id={} 不存在", sid)}));
                }
                if !positions.contains_key(&pid) {
                    orphan.push(json!({"表":"schedules","行":id,"原因":format!("position_id={} 不存在", pid)}));
                } else if positions.get(&pid).map(|x| x.0) != Some(sid) {
                    orphan.push(json!({"表":"schedules","行":id,"原因":format!("position {} 不属于 slot {}", pid, sid)}));
                }
                if !persons.contains(&peid) {
                    orphan.push(json!({"表":"schedules","行":id,"原因":format!("person_id={} 不存在", peid)}));
                }
            }
        }
    }
    add("孤立引用（记录指向已删除对象）", orphan);

    // per (person, date) rows
    let mut per_day: HashMap<(i64, String), Vec<(i64, i64, i64, String, String)>> = HashMap::new();
    {
        let mut st = conn
            .prepare("SELECT sc.person_id, sc.date, sc.task_id, sc.position_id, s.start, s.\"end\" FROM schedules sc JOIN slots s ON s.id=sc.slot_id")
            .unwrap();
        let it = st
            .query_map([], |r| {
                Ok((
                    r.get::<_, i64>(0)?,
                    r.get::<_, String>(1)?,
                    r.get::<_, i64>(2)?,
                    r.get::<_, i64>(3)?,
                    r.get::<_, String>(4)?,
                    r.get::<_, String>(5)?,
                ))
            })
            .unwrap();
        for x in it {
            if let Ok((pid, date, tid, pos, st_, en)) = x {
                per_day.entry((pid, date)).or_default().push((tid, pos, 0, st_, en));
            }
        }
    }
    let multi = db::multi_shift_enabled(conn);
    let mut cross: Vec<Value> = Vec::new();
    let mut multi_ok: Vec<Value> = Vec::new();
    let mut overlap: Vec<Value> = Vec::new();
    let mut long: Vec<Value> = Vec::new();
    for ((pid, date), rows) in &per_day {
        let total: i64 = rows
            .iter()
            .map(|r| {
                let a = sc::tomin(&r.3);
                let mut b = sc::tomin(&r.4);
                if b <= a {
                    b = a + 1;
                }
                b - a
            })
            .sum();
        if total >= 16 * 60 {
            long.push(json!({
                "person_id": pid,
                "date": date,
                "总时长(小时)": format!("{:.1}", total as f64 / 60.0),
                "班次数": rows.len(),
            }));
        }
        let tids: HashSet<i64> = rows.iter().map(|r| r.0).collect();
        if tids.len() > 1 {
            if multi {
                multi_ok.push(json!({"person_id":pid,"date":date,"任务":tids}));
            } else {
                cross.push(json!({"person_id":pid,"date":date,"说明":format!("同一天 {} 个任务，当前规则「每人每天最多一班」", tids.len()),"任务":tids}));
            }
        }
        for i in 0..rows.len() {
            for j in (i + 1)..rows.len() {
                if sc::overlaps((&rows[i].3, &rows[i].4), (&rows[j].3, &rows[j].4)) {
                    overlap.push(json!({"person_id":pid,"date":date,"时段1":format!("{} {}-{}", rows[i].0, rows[i].3, rows[i].4),"时段2":format!("{} {}-{}", rows[j].0, rows[j].3, rows[j].4)}));
                }
            }
        }
    }
    add("跨任务同日冲突（多班次关闭时计入问题）", cross);
    add("同人同日时间重叠", overlap);
    add("同日累计≥16小时（信息项，不计入问题）", long);
    add("已启用多班次（信息项，不计入问题）", multi_ok);

    let mut dup_base: Vec<Value> = Vec::new();
    {
        let mut st = conn
            .prepare("SELECT task_id, date, position_id, COUNT(*) FROM schedules WHERE cover_of IS NULL GROUP BY task_id, date, position_id HAVING COUNT(*)>1")
            .unwrap();
        for x in st.query_map([], |r| Ok((r.get::<_, i64>(0)?, r.get::<_, String>(1)?, r.get::<_, i64>(2)?, r.get::<_, i64>(3)?))).unwrap() {
            if let Ok((tid, d, pid, n)) = x {
                dup_base.push(json!({"task_id":tid,"date":d,"position_id":pid,"数量":n}));
            }
        }
    }
    add("同一岗位同日多条底班", dup_base);

    let mut dangling: Vec<Value> = Vec::new();
    {
        let mut st = conn
            .prepare("SELECT id, task_id, date, position_id, cover_of FROM schedules WHERE cover_of IS NOT NULL")
            .unwrap();
        for x in st.query_map([], |r| Ok((r.get::<_, i64>(0)?, r.get::<_, i64>(1)?, r.get::<_, String>(2)?, r.get::<_, i64>(3)?, r.get::<_, i64>(4)?))).unwrap() {
            if let Ok((id, tid, d, pos, cov)) = x {
                let n: i64 = conn
                    .query_row(
                        "SELECT COUNT(*) FROM schedules WHERE task_id=?1 AND date=?2 AND position_id=?3 AND person_id=?4 AND cover_of IS NULL",
                        params![tid, d, pos, cov],
                        |r| r.get(0),
                    )
                    .unwrap_or(0);
                if n == 0 {
                    dangling.push(json!({"行":id,"task_id":tid,"date":d,"position_id":pos,"cover_of":cov}));
                }
            }
        }
    }
    add("悬空顶班（cover_of 找不到底班）", dangling);

    let mut bad_kind: Vec<Value> = Vec::new();
    {
        let mut st = conn.prepare("SELECT person_id, date, kind FROM attendance").unwrap();
        for x in st.query_map([], |r| Ok((r.get::<_, i64>(0)?, r.get::<_, String>(1)?, r.get::<_, String>(2)?))).unwrap() {
            if let Ok((pid, d, k)) = x {
                if !kinds.iter().any(|x| x.kind == k) {
                    bad_kind.push(json!({"person_id":pid,"date":d,"kind":k}));
                }
            }
        }
    }
    add("非法考勤类型", bad_kind);

    let mut bad_perm: Vec<Value> = Vec::new();
    {
        let mut st = conn.prepare("SELECT id, perm_ids, preferred_perm_id FROM persons").unwrap();
        for x in st.query_map([], |r| Ok((r.get::<_, i64>(0)?, r.get::<_, Option<String>>(1)?, r.get::<_, Option<i64>>(2)?))).unwrap() {
            if let Ok((id, raw, pref)) = x {
                for pid in sc::loads_ids(&raw.unwrap_or_default()) {
                    if !perms.contains(&pid) {
                        bad_perm.push(json!({"表":"persons","行":id,"原因":format!("perm_ids 含已删权限 {}", pid)}));
                    }
                }
                if let Some(p) = pref {
                    if !perms.contains(&p) {
                        bad_perm.push(json!({"表":"persons","行":id,"原因":format!("preferred_perm_id={} 已删除", p)}));
                    }
                }
            }
        }
    }
    add("权限引用失效", bad_perm);

    // 岗位权限要求 vs 人员实际权限
    let mut p_perm: HashMap<i64, Vec<i64>> = HashMap::new();
    let mut p_status: HashMap<i64, String> = HashMap::new();
    {
        let mut st = conn
            .prepare("SELECT id, perm_ids, status FROM persons")
            .unwrap();
        for x in st
            .query_map([], |r| {
                Ok((
                    r.get::<_, i64>(0)?,
                    r.get::<_, String>(1)?,
                    r.get::<_, String>(2)?,
                ))
            })
            .unwrap()
        {
            if let Ok((id, raw, stt)) = x {
                p_perm.insert(id, sc::loads_ids(&raw));
                p_status.insert(id, stt);
            }
        }
    }
    let mut pos_need: HashMap<i64, Vec<i64>> = HashMap::new();
    {
        let mut st = conn
            .prepare("SELECT id, perm_id, perm_ids FROM positions")
            .unwrap();
        for x in st
            .query_map([], |r| {
                Ok((
                    r.get::<_, i64>(0)?,
                    r.get::<_, Option<i64>>(1)?,
                    r.get::<_, String>(2)?,
                ))
            })
            .unwrap()
        {
            if let Ok((id, p1, raw)) = x {
                let mut need = sc::loads_ids(&raw);
                if need.is_empty() {
                    if let Some(v) = p1 {
                        need.push(v);
                    }
                }
                pos_need.insert(id, need);
            }
        }
    }
    let mut perm_fit: Vec<Value> = Vec::new();
    let mut disabled_assigned: Vec<Value> = Vec::new();
    {
        let mut st = conn
            .prepare("SELECT id, person_id, position_id, date FROM schedules")
            .unwrap();
        for x in st
            .query_map([], |r| {
                Ok((
                    r.get::<_, i64>(0)?,
                    r.get::<_, i64>(1)?,
                    r.get::<_, i64>(2)?,
                    r.get::<_, String>(3)?,
                ))
            })
            .unwrap()
        {
            if let Ok((id, pid, pos, date)) = x {
                let have: HashSet<i64> = p_perm.get(&pid).cloned().unwrap_or_default().into_iter().collect();
                let need = pos_need.get(&pos).cloned().unwrap_or_default();
                let missing: Vec<i64> = need.iter().copied().filter(|x| !have.contains(x)).collect();
                if !missing.is_empty() {
                    perm_fit.push(json!({"行":id,"person_id":pid,"position_id":pos,"date":date,"缺少权限":missing}));
                }
                if p_status.get(&pid).map(|s| s.as_str()) != Some("active") {
                    disabled_assigned.push(json!({"行":id,"person_id":pid,"date":date}));
                }
            }
        }
    }
    add("岗位权限不满足（人员缺少所需权限）", perm_fit);
    add("排班中含已停用人员", disabled_assigned);

    let mut counts = serde_json::Map::new();
    for t in ["schedules", "attendance", "persons", "tasks", "slots", "positions", "rosters", "permissions"] {
        let n: i64 = conn
            .query_row(&format!("SELECT COUNT(*) FROM {}", t), [], |r| r.get(0))
            .unwrap_or(0);
        counts.insert(t.to_string(), json!(n));
    }
    let issues: i64 = checks
        .iter()
        .filter(|c| !c["name"].as_str().unwrap_or("").contains("信息项"))
        .map(|c| c["count"].as_i64().unwrap_or(0))
        .sum();
    ok(json!({
        "ok": issues == 0,
        "issues": issues,
        "settings": db::public_settings_map(conn).unwrap_or_default(),
        "checks": checks,
        "counts": counts,
    }))
}

fn parse_at(at: Option<&str>) -> Result<chrono::NaiveDateTime, String> {
    use chrono::NaiveDateTime;
    match at.map(|s| s.trim()).filter(|s| !s.is_empty()) {
        None => {
            let n = crate::clock::now().naive_local();
            NaiveDateTime::parse_from_str(&n.format("%Y-%m-%dT%H:%M").to_string(), "%Y-%m-%dT%H:%M")
                .map_err(|e| e.to_string())
        }
        Some(s) => NaiveDateTime::parse_from_str(s, "%Y-%m-%dT%H:%M")
            .or_else(|_| NaiveDateTime::parse_from_str(s, "%Y-%m-%d %H:%M"))
            .or_else(|_| NaiveDateTime::parse_from_str(&format!("{}T00:00", s), "%Y-%m-%dT%H:%M"))
            .map_err(|_| "at 格式应为 YYYY-MM-DDTHH:MM（或 YYYY-MM-DD）".to_string()),
    }
}

pub fn on_duty(conn: &Connection, task_id: i64, at: Option<&str>) -> Res {
    use chrono::Timelike;
    let kinds = sc::Kinds::load(conn);
    let now = match parse_at(at) {
        Ok(v) => v,
        Err(e) => return err(&e),
    };
    let date = now.format("%Y-%m-%d").to_string();
    let minutes = (now.hour() * 60 + now.minute()) as i64;
    let cal = crate::calendar::Resolver::load(conn, Some(&date), Some(&date));

    let task = match sc::load_task(conn, task_id).map_err(s500)? {
        Some(t) => t,
        None => return err_code(404, "任务不存在"),
    };

    // 该任务当天的排班行：position_id -> (base, covers)，covers 按 id 升序
    let mut rows_by_pos: HashMap<i64, (Option<Value>, Vec<Value>)> = HashMap::new();
    {
        let mut st = conn
            .prepare(
                "SELECT sc.position_id, sc.person_id, pe.name, pe.code, sc.cover_of, pc.name, pc.code \
                 FROM schedules sc JOIN persons pe ON pe.id=sc.person_id \
                 LEFT JOIN persons pc ON pc.id=sc.cover_of \
                 WHERE sc.task_id=?1 AND sc.date=?2 ORDER BY sc.position_id, sc.id",
            )
            .map_err(s500)?;
        let it = st
            .query_map(params![task_id, date], |r| {
                Ok((
                    r.get::<_, i64>(0)?,
                    r.get::<_, i64>(1)?,
                    r.get::<_, String>(2)?,
                    r.get::<_, Option<String>>(3)?.unwrap_or_default(),
                    r.get::<_, Option<i64>>(4)?,
                    r.get::<_, Option<String>>(5)?,
                    r.get::<_, Option<String>>(6)?,
                ))
            })
            .map_err(s500)?;
        for x in it {
            let (pos_id, pid, name, code, cover_of, cover_name, cover_code) = x.map_err(s500)?;
            let item = json!({
                "person_id": pid, "name": name, "code": code,
                "cover_of": cover_of, "covered_for": cover_name,
                "covered_for_code": cover_code,
            });
            let e = rows_by_pos.entry(pos_id).or_insert((None, Vec::new()));
            match cover_of {
                None => e.0 = Some(item),
                Some(_) => e.1.push(item),
            }
        }
    }

    let mut att: HashMap<i64, String> = HashMap::new();
    {
        let mut st = conn
            .prepare("SELECT person_id, kind FROM attendance WHERE date=?1")
            .map_err(s500)?;
        let it = st
            .query_map(params![date], |r| Ok((r.get::<_, i64>(0)?, r.get::<_, String>(1)?)))
            .map_err(s500)?;
        for x in it {
            let (k, v) = x.map_err(s500)?;
            att.insert(k, v);
        }
    }

    let mut duty: Vec<Value> = Vec::new();
    let mut slots_hit: Vec<Value> = Vec::new();
    for s in &task.slots {
        let start = sc::tomin(&s.start);
        let end = sc::tomin(&s.end);
        let hit = start <= minutes && minutes < end;
        if !hit {
            continue;
        }
        slots_hit.push(json!({ "slot_id": s.id, "start": s.start, "end": s.end }));
        for p in &s.positions {
            let (base, covers) = rows_by_pos
                .get(&p.id)
                .cloned()
                .unwrap_or((None, Vec::new()));
            let effective = covers.last().cloned().or(base.clone());
            let kind_raw = effective
                .as_ref()
                .and_then(|e| e["person_id"].as_i64())
                .and_then(|pid| att.get(&pid).cloned());
            let kind = kinds.norm(kind_raw.as_deref()).to_string();
            let absent = kinds.absent(Some(&kind));
            duty.push(json!({
                "slot_id": s.id,
                "slot": format!("{}-{}", s.start, s.end),
                "position_id": p.id,
                "position_name": p.name,
                "vacant": effective.is_none(),
                "person_id": effective.as_ref().and_then(|e| e["person_id"].as_i64()),
                "name": effective.as_ref().and_then(|e| e["name"].as_str()),
                "code": effective.as_ref().and_then(|e| e["code"].as_str()).unwrap_or(""),
                "is_cover": effective.as_ref().map(|e| e["cover_of"].is_i64()).unwrap_or(false),
                "covered_for": effective.as_ref().and_then(|e| e["covered_for"].as_str()),
                "covered_for_code": effective.as_ref().and_then(|e| e["covered_for_code"].as_str()),
                "base_name": base.as_ref().and_then(|b| b["name"].as_str()),
                "base_code": base.as_ref().and_then(|b| b["code"].as_str()).unwrap_or(""),
                "kind": kind,
                "kind_label": kinds.label(Some(&kind)),
                "absent": absent,
            }));
        }
    }

    let count = duty
        .iter()
        .filter(|d| !d["vacant"].as_bool().unwrap_or(true) && !d["absent"].as_bool().unwrap_or(false))
        .count();

    ok(json!({
        "task_id": task.id,
        "task_name": task.name,
        "now": now.format("%Y-%m-%dT%H:%M").to_string(),
        "date": date,
        "time": now.format("%H:%M").to_string(),
        "slot": slots_hit.first().cloned(),
        "slots": slots_hit,
        "day_type": cal.info(&date).kind,
        "day_type_label": crate::calendar::kind_label(&cal.info(&date).kind),
        "holiday_name": cal.info(&date).name,
        "on_duty_count": count,
        "on_duty": duty,
    }))
}

// ---------------------------------------------------------------- 人员导入

const IMPORT_HEADERS: &[(&str, &[&str])] = &[
    ("name", &["姓名", "名字", "人名", "人员", "name"]),
    ("code", &["工号", "编号", "员工号", "职工号", "code"]),
    ("phone", &["电话", "手机", "手机号", "联系方式", "phone", "mobile"]),
    ("category", &["类别", "类别名称", "岗类", "category"]),
    ("permissions", &["权限", "权限列表", "技能", "permissions", "skills"]),
    ("preferred", &["首选权限", "偏好权限", "首选", "preferred"]),
    ("remark", &["备注", "说明", "remark", "note"]),
];

fn norm_header(s: &str) -> String {
    s.chars()
        .filter(|c| !c.is_whitespace() && *c != '\u{3000}')
        .collect::<String>()
        .to_ascii_lowercase()
}

fn column_map(header: &[String]) -> HashMap<&'static str, usize> {
    let mut map = HashMap::new();
    for (key, names) in IMPORT_HEADERS {
        for (i, h) in header.iter().enumerate() {
            let n = norm_header(h);
            if names.iter().any(|alias| *alias == n.as_str()) {
                map.insert(*key, i);
                break;
            }
        }
    }
    map
}

fn str_at(row: &[String], idx: Option<usize>) -> String {
    idx.and_then(|i| row.get(i)).map(|s| s.trim().to_string()).unwrap_or_default()
}

fn split_names(s: &str) -> Vec<String> {
    s.split(|c: char| {
        matches!(c, ',' | '，' | '、' | ';' | '；' | '/' | '|' | '\n' | '\t') || c.is_whitespace()
    })
    .map(|x| x.trim().to_string())
    .filter(|x| !x.is_empty())
    .collect()
}

fn parse_csv(bytes: &[u8]) -> Result<Vec<Vec<String>>, String> {
    let (text, _, _) = encoding_rs::UTF_8.decode(bytes);
    let text = text.trim_start_matches('\u{feff}').to_string();
    let text = if text.contains('\u{fffd}') || text.is_empty() {
        let (gbk, _, _) = encoding_rs::GBK.decode(bytes);
        gbk.trim_start_matches('\u{feff}').to_string()
    } else {
        text
    };
    let delim = {
        let first = text.lines().next().unwrap_or("");
        if first.matches('\t').count() > first.matches(',').count() { '\t' } else { ',' }
    };
    let mut out: Vec<Vec<String>> = Vec::new();
    for line in text.lines() {
        if line.trim().is_empty() {
            continue;
        }
        let mut cells: Vec<String> = Vec::new();
        let mut cur = String::new();
        let mut quoted = false;
        let mut chars = line.chars().peekable();
        while let Some(c) = chars.next() {
            match c {
                '"' if quoted && chars.peek() == Some(&'"') => {
                    cur.push('"');
                    chars.next();
                }
                '"' => quoted = !quoted,
                _ if c == delim && !quoted => {
                    cells.push(cur.trim().to_string());
                    cur.clear();
                }
                _ => cur.push(c),
            }
        }
        cells.push(cur.trim().to_string());
        out.push(cells);
    }
    Ok(out)
}

fn parse_workbook(bytes: &[u8]) -> Result<Vec<Vec<String>>, String> {
    use calamine::Reader;
    let cursor = std::io::Cursor::new(bytes.to_vec());
    let mut wb = calamine::open_workbook_auto_from_rs(cursor).map_err(|e| e.to_string())?;
    let range = match wb.worksheet_range_at(0) {
        Some(r) => r.map_err(|e| e.to_string())?,
        None => return Err("工作簿中没有工作表".into()),
    };
    let mut out: Vec<Vec<String>> = Vec::new();
    for row in range.rows() {
        out.push(
            row.iter()
                .map(|c| match c {
                    calamine::Data::Empty => String::new(),
                    calamine::Data::Float(f) => {
                        if (*f - f.round()).abs() < f64::EPSILON {
                            format!("{}", *f as i64)
                        } else {
                            f.to_string()
                        }
                    }
                    other => other.to_string(),
                })
                .collect(),
        );
    }
    Ok(out)
}

pub fn import_persons(conn: &Connection, roster_id: i64, bytes: &[u8]) -> Res {
    if bytes.is_empty() {
        return err("文件为空");
    }
    let exists: i64 = conn
        .query_row("SELECT COUNT(*) FROM rosters WHERE id=?1", params![roster_id], |r| r.get(0))
        .map_err(s500)?;
    if exists == 0 {
        return err_code(404, "名单不存在");
    }
    let rows = if bytes.starts_with(b"PK") || bytes.starts_with(&[0xD0, 0xCF, 0x11, 0xE0]) {
        parse_workbook(bytes).map_err(|e| (400u16, format!("解析 Excel 失败: {}", e)))?
    } else {
        parse_csv(bytes).map_err(|e| (400u16, e))?
    };
    if rows.is_empty() {
        return err("未读到任何数据行");
    }
    let header_idx = rows
        .iter()
        .position(|r| column_map(r).contains_key("name"))
        .ok_or_else(|| (400u16, format!("未找到「姓名」列。支持的表头：{}", IMPORT_HEADERS.iter().map(|(_, a)| a.join("/")).collect::<Vec<_>>().join("、"))));
    let header_idx = match header_idx {
        Ok(v) => v,
        Err((code, msg)) => return Err((code, msg)),
    };
    let cmap = column_map(&rows[header_idx]);

    let mut cats: HashMap<String, i64> = HashMap::new();
    {
        let mut st = conn.prepare("SELECT id, name FROM categories").map_err(s500)?;
        let it = st
            .query_map([], |r| Ok((r.get::<_, i64>(0)?, r.get::<_, String>(1)?)))
            .map_err(s500)?;
        for x in it {
            let (k, v) = x.map_err(s500)?;
            cats.insert(norm_header(&v), k);
        }
    }
    let mut perms: HashMap<String, i64> = HashMap::new();
    {
        let mut st = conn.prepare("SELECT id, name FROM permissions").map_err(s500)?;
        let it = st
            .query_map([], |r| Ok((r.get::<_, i64>(0)?, r.get::<_, String>(1)?)))
            .map_err(s500)?;
        for x in it {
            let (k, v) = x.map_err(s500)?;
            perms.insert(norm_header(&v), k);
        }
    }
    let mut existing_codes: HashSet<String> = HashSet::new();
    {
        let mut st = conn
            .prepare("SELECT code FROM persons WHERE roster_id=?1")
            .map_err(s500)?;
        let it = st.query_map(params![roster_id], |r| r.get::<_, Option<String>>(0)).map_err(s500)?;
        for x in it {
            if let Ok(Some(c)) = x {
                if !c.trim().is_empty() {
                    existing_codes.insert(c.trim().to_string());
                }
            }
        }
    }

    let mut imported = 0;
    let mut skipped = 0;
    let mut warnings: Vec<String> = Vec::new();
    for (offset, row) in rows.iter().enumerate().skip(header_idx + 1) {
        let line_no = offset + 1;
        let name = str_at(row, cmap.get("name").copied());
        if name.is_empty() {
            skipped += 1;
            continue;
        }
        let code = str_at(row, cmap.get("code").copied());
        if !code.is_empty() && existing_codes.contains(&code) {
            skipped += 1;
            warnings.push(format!("第{}行：工号 {} 已存在，跳过", line_no, code));
            continue;
        }
        let cat_name = str_at(row, cmap.get("category").copied());
        let category_id = if cat_name.is_empty() {
            None
        } else {
            match cats.get(&norm_header(&cat_name)) {
                Some(id) => Some(*id),
                None => {
                    warnings.push(format!("第{}行：类别「{}」不存在，已留空", line_no, cat_name));
                    None
                }
            }
        };
        let mut perm_ids: Vec<i64> = Vec::new();
        for nm in split_names(&str_at(row, cmap.get("permissions").copied())) {
            match perms.get(&norm_header(&nm)) {
                Some(id) => {
                    if !perm_ids.contains(id) {
                        perm_ids.push(*id);
                    }
                }
                None => warnings.push(format!("第{}行：权限「{}」不存在，已忽略", line_no, nm)),
            }
        }
        let pref_name = str_at(row, cmap.get("preferred").copied());
        let preferred = if pref_name.is_empty() {
            None
        } else {
            match perms.get(&norm_header(&pref_name)) {
                Some(id) => Some(*id),
                None => {
                    warnings.push(format!("第{}行：首选权限「{}」不存在，已留空", line_no, pref_name));
                    None
                }
            }
        };
        let phone = str_at(row, cmap.get("phone").copied());
        let remark = str_at(row, cmap.get("remark").copied());
        conn.execute(
            "INSERT INTO persons(roster_id, name, code, phone, category_id, perm_ids, \
             preferred_perm_id, remark) VALUES(?1,?2,?3,?4,?5,?6,?7,?8)",
            params![
                roster_id,
                name,
                code,
                phone,
                category_id,
                serde_json::to_string(&perm_ids).unwrap_or_else(|_| "[]".into()),
                preferred,
                remark
            ],
        )
        .map_err(s500)?;
        imported += 1;
        if !code.is_empty() {
            existing_codes.insert(code);
        }
    }
    warnings.truncate(50);
    ok(json!({
        "imported": imported,
        "skipped": skipped,
        "warnings": warnings,
    }))
}

pub fn persons_template_csv() -> String {
    let header = "姓名,工号,电话,类别,权限,首选权限,备注";
    let sample = "张三,XF2024001,13800000000,操作岗,\"消防、急救、驾驶\",驾驶,示例行（导入前请删除）";
    format!("\u{feff}{}\n{}\n", header, sample)
}

// ---------------------------------------------------------------- 导出与备份

pub type BytesRes = Result<Vec<u8>, (u16, String)>;

fn xl_err(e: impl std::fmt::Display) -> (u16, String) {
    eprintln!("[ERROR] xlsx: {}", e);
    (500, "生成 Excel 失败".to_string())
}

pub fn export_persons(conn: &Connection, roster_id: i64) -> BytesRes {
    use rust_xlsxwriter::{Format, Workbook};
    let exist: i64 = conn
        .query_row("SELECT COUNT(*) FROM rosters WHERE id=?1", params![roster_id], |r| r.get(0))
        .map_err(s500)?;
    if exist == 0 {
        return Err((404, "名单不存在".into()));
    }
    let roster_name: String = conn
        .query_row("SELECT name FROM rosters WHERE id=?1", params![roster_id], |r| r.get(0))
        .map_err(s500)?;
    let rows: Vec<sc::Person> = sc::load_roster(conn, roster_id, false).map_err(s500)?;
    let mut wb = Workbook::new();
    let ws = wb.add_worksheet();
    ws.set_name(&roster_name).map_err(xl_err)?;
    let head = Format::new().set_bold();
    let headers = ["姓名", "工号", "电话", "类别", "权限", "首选权限", "备注", "状态"];
    for (c, t) in headers.iter().enumerate() {
        ws.write_string_with_format(0, c as u16, *t, &head).map_err(xl_err)?;
    }
    for (r, p) in rows.iter().enumerate() {
        let row = (r + 1) as u32;
        ws.write_string(row, 0, &p.name).map_err(xl_err)?;
        ws.write_string(row, 1, &p.code).map_err(xl_err)?;
        ws.write_string(row, 2, &p.phone).map_err(xl_err)?;
        ws.write_string(row, 3, &crate::handlers::cat_name_of(conn, p.category_id)).map_err(xl_err)?;
        ws.write_string(row, 4, &perm_names_str(conn, &p.perm_ids)).map_err(xl_err)?;
        ws.write_string(row, 5, &perm_name(conn, p.preferred_perm_id)).map_err(xl_err)?;
        ws.write_string(row, 6, &p.remark).map_err(xl_err)?;
        ws.write_string(row, 7, if p.status == "disabled" { "已停用" } else { "在用" }).map_err(xl_err)?;
    }
    for (c, w) in [14.0, 14.0, 16.0, 10.0, 24.0, 12.0, 20.0, 8.0].iter().enumerate() {
        ws.set_column_width(c as u16, *w).map_err(xl_err)?;
    }
    wb.save_to_buffer().map_err(xl_err)
}

pub fn cat_name_of(conn: &Connection, id: Option<i64>) -> String {
    match id {
        Some(i) => conn
            .query_row("SELECT name FROM categories WHERE id=?1", params![i], |r| r.get::<_, String>(0))
            .unwrap_or_default(),
        None => String::new(),
    }
}

pub fn export_stats(conn: &Connection, year: i32, month: i64) -> BytesRes {
    use rust_xlsxwriter::{Format, Workbook};
    let kinds = sc::Kinds::load(conn);
    let (y0, y1) = stats_range(year, month);
    let persons: Vec<(i64, i64, String, String)> = {
        let mut st = conn
            .prepare("SELECT id, roster_id, name, COALESCE(code,'') FROM persons ORDER BY roster_id, id")
            .map_err(s500)?;
        let it = st
            .query_map([], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?)))
            .map_err(s500)?;
        let mut v = Vec::new();
        for x in it {
            v.push(x.map_err(s500)?);
        }
        v
    };
    let cal = crate::calendar::Resolver::load(conn, Some(&y0), Some(&y1));
    let tws = crate::calendar::load_task_weights(conn);
    let mut agg: HashMap<(i64, i64), (HashMap<String, i64>, f64, i64, i64, i64)> = HashMap::new();
    {
        let mut st = conn
            .prepare(
                "SELECT sc.person_id, sc.task_id, sc.date, s.start, s.\"end\" \
                 FROM schedules sc JOIN slots s ON s.id=sc.slot_id \
                 WHERE sc.date>=?1 AND sc.date<=?2",
            )
            .map_err(s500)?;
        let it = st
            .query_map(params![y0, y1], |r| {
                Ok((
                    r.get::<_, i64>(0)?,
                    r.get::<_, i64>(1)?,
                    r.get::<_, String>(2)?,
                    r.get::<_, String>(3)?,
                    r.get::<_, String>(4)?,
                ))
            })
            .map_err(s500)?;
        let att: HashMap<(i64, String), String> = {
            let mut st2 = conn
                .prepare("SELECT person_id, date, kind FROM attendance WHERE date>=?1 AND date<=?2")
                .map_err(s500)?;
            let it2 = st2
                .query_map(params![y0, y1], |r| {
                    Ok(((r.get::<_, i64>(0)?, r.get::<_, String>(1)?), r.get::<_, String>(2)?))
                })
                .map_err(s500)?;
            let mut m = HashMap::new();
            for x in it2 {
                let (k, v) = x.map_err(s500)?;
                m.insert(k, v);
            }
            m
        };
        for x in it {
            let (pid, tid, date, st_, en) = x.map_err(s500)?;
            let k = kinds.norm(att.get(&(pid, date.clone())).map(|s| s.as_str())).to_string();
            let mult = cal.multiplier(tws.get(&tid), &date, &st_, &en);
            let e = agg.entry((tid, pid)).or_insert_with(|| {
                (
                    kinds.iter().map(|x| (x.kind.clone(), 0i64)).collect(),
                    0.0,
                    0,
                    0,
                    0,
                )
            });
            *e.0.entry(k.clone()).or_insert(0) += 1;
            e.1 += kinds.weight(Some(&k)) * mult;
            match cal.group(&date) {
                "weekend" => e.3 += 1,
                "holiday" => e.4 += 1,
                _ => e.2 += 1,
            }
        }
    }
    let tasks: Vec<(i64, String, i64)> = {
        let mut st = conn
            .prepare("SELECT id, name, roster_id FROM tasks ORDER BY id")
            .map_err(s500)?;
        let it = st
            .query_map([], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)))
            .map_err(s500)?;
        let mut v = Vec::new();
        for x in it {
            v.push(x.map_err(s500)?);
        }
        v
    };
    let mut wb = Workbook::new();
    let ws = wb.add_worksheet();
    ws.set_name("统计").map_err(xl_err)?;
    let head = Format::new().set_bold();
    let kind_list: Vec<String> = kinds.iter().map(|k| k.label.clone()).collect();
    let mut headers: Vec<String> = vec!["排班表".into(), "姓名".into(), "工号".into()];
    headers.extend(kind_list.iter().cloned());
    headers.push("工作日班次".into());
    headers.push("周末班次".into());
    headers.push("节假日班次".into());
    headers.push("总班次".into());
    headers.push("总分数".into());
    for (c, t) in headers.iter().enumerate() {
        ws.write_string_with_format(0, c as u16, t, &head).map_err(xl_err)?;
    }
    let mut row = 1u32;
    let mut used: HashSet<i64> = HashSet::new();
    let mut write_row = |ws: &mut rust_xlsxwriter::Worksheet, task_name: &str, pid: i64, pname: &str, pcode: &str, tid: i64| -> Result<(), (u16, String)> {
        let (counts, total, wd, we, hol) = agg
            .get(&(tid, pid))
            .cloned()
            .unwrap_or_else(|| (kinds.iter().map(|x| (x.kind.clone(), 0i64)).collect(), 0.0, 0, 0, 0));
        ws.write_string(row, 0, task_name).map_err(xl_err)?;
        ws.write_string(row, 1, pname).map_err(xl_err)?;
        ws.write_string(row, 2, pcode).map_err(xl_err)?;
        let mut c = 3u16;
        for k in kinds.iter() {
            ws.write_number(row, c, *counts.get(&k.kind).unwrap_or(&0) as f64).map_err(xl_err)?;
            c += 1;
        }
        ws.write_number(row, c, wd as f64).map_err(xl_err)?;
        ws.write_number(row, c + 1, we as f64).map_err(xl_err)?;
        ws.write_number(row, c + 2, hol as f64).map_err(xl_err)?;
        ws.write_number(row, c + 3, counts.values().sum::<i64>() as f64).map_err(xl_err)?;
        ws.write_number(row, c + 4, (total * 100.0).round() / 100.0).map_err(xl_err)?;
        row += 1;
        Ok(())
    };
    for (tid, tname, rid) in &tasks {
        for (pid, proster, pname, pcode) in &persons {
            if proster == rid {
                used.insert(*pid);
                write_row(ws, tname, *pid, pname, pcode, *tid)?;
            }
        }
    }
    for (pid, _rid, pname, pcode) in &persons {
        if !used.contains(pid) {
            write_row(ws, "未参与排班", *pid, pname, pcode, 0)?;
        }
    }
    ws.set_column_width(0, 22.0).map_err(xl_err)?;
    ws.set_column_width(1, 12.0).map_err(xl_err)?;
    ws.set_column_width(2, 14.0).map_err(xl_err)?;
    wb.save_to_buffer().map_err(xl_err)
}

pub fn export_schedule(conn: &Connection, tid: i64, year: i32, month: u32) -> BytesRes {
    use rust_xlsxwriter::{Format, Workbook};
    let task = match sc::load_task(conn, tid).map_err(s500)? {
        Some(t) => t,
        None => return Err((404, "任务不存在".into())),
    };
    let sched = get_schedule(conn, tid, year, month)?;
    let cells = sched["cells"].clone();
    let n = last_day_of(year, month);
    let mut wb = Workbook::new();
    let ws = wb.add_worksheet();
    ws.set_name("排班表").map_err(xl_err)?;
    let head = Format::new().set_bold();
    let mut headers: Vec<String> = vec!["日期".into(), "星期".into()];
    let mut cols: Vec<(i64, i64, String)> = Vec::new(); // slot_id, position_id, label
    for s in &task.slots {
        for p in &s.positions {
            headers.push(format!("{}-{} {}", s.start, s.end, p.name));
            cols.push((s.id, p.id, format!("{}-{} {}", s.start, s.end, p.name)));
        }
    }
    for (c, t) in headers.iter().enumerate() {
        ws.write_string_with_format(0, c as u16, t, &head).map_err(xl_err)?;
    }
    let wd = ["一", "二", "三", "四", "五", "六", "日"];
    for d in 1..=n {
        if let Some(date) = chrono::NaiveDate::from_ymd_opt(year, month, d) {
            let ds = date.format("%Y-%m-%d").to_string();
            let row = d;
            ws.write_string(row, 0, &ds).map_err(xl_err)?;
            ws.write_string(row, 1, format!("周{}", wd[date.weekday().num_days_from_monday() as usize])).map_err(xl_err)?;
            let day = cells.get(&ds).cloned().unwrap_or(json!({}));
            for (i, (_sid, pid, _lbl)) in cols.iter().enumerate() {
                let rows = day.get(pid.to_string()).and_then(|v| v.as_array()).cloned().unwrap_or_default();
                if rows.is_empty() {
                    continue;
                }
                let base = rows.iter().find(|r| r["cover_of"].is_null());
                let covers: Vec<Value> = rows.iter().filter(|r| !r["cover_of"].is_null()).cloned().collect();
                let eff = covers.last().or(base);
                let text = match eff {
                    Some(e) => {
                        let mut s = e["name"].as_str().unwrap_or("").to_string();
                        if !covers.is_empty() {
                            s.push_str("（代）");
                        }
                        s
                    }
                    None => String::new(),
                };
                if !text.is_empty() {
                    ws.write_string(row, (i + 2) as u16, &text).map_err(xl_err)?;
                }
            }
        }
    }
    ws.set_column_width(0, 12.0).map_err(xl_err)?;
    ws.set_column_width(1, 6.0).map_err(xl_err)?;
    wb.save_to_buffer().map_err(xl_err)
}

pub fn backup_db(conn: &Connection) -> BytesRes {
    let path = std::env::temp_dir().join(format!("workday-backup-{}-{}.db", std::process::id(), crate::clock::now().timestamp_millis()));
    let _ = std::fs::remove_file(&path);
    let sql = format!("VACUUM INTO '{}'", path.to_string_lossy().replace('\'', "''"));
    conn.execute_batch(&sql).map_err(|e| {
        eprintln!("[ERROR] vacuum into: {}", e);
        (500, "生成备份失败".to_string())
    })?;
    let bytes = std::fs::read(&path).map_err(|e| {
        eprintln!("[ERROR] read backup: {}", e);
        (500, "读取备份失败".to_string())
    })?;
    let _ = std::fs::remove_file(&path);
    Ok(bytes)
}

// ---------------------------------------------------------------- 场景向导

pub struct ScenarioDef {
    pub key: &'static str,
    pub label: &'static str,
    pub group: &'static str,
    pub desc: &'static str,
    pub weekend_mode: &'static str,
    pub weekend_days: Option<&'static str>,
    pub weekend_weight: f64,
    pub holiday_weight: f64,
    pub night_weight: f64,
    pub staffing: &'static str,
    pub rotation_mode: &'static str,
    pub rotation_work: i64,
    pub rotation_rest: i64,
    pub rotation_groups: i64,
    pub boost: Option<&'static str>,
}

pub const SCENARIOS: &[ScenarioDef] = &[
    ScenarioDef { key: "admin_double", label: "标准双休行政班", group: "行政",
        desc: "周末双休、法定节假日停排；节假日值班按高系数计分",
        weekend_mode: "sat_sun", weekend_days: Some("6,7"),
        weekend_weight: 1.5, holiday_weight: 2.0, night_weight: 1.0, staffing: "workdays",
        rotation_mode: "none", rotation_work: 1, rotation_rest: 2, rotation_groups: 4, boost: None },
    ScenarioDef { key: "admin_single", label: "单休（仅周日休）", group: "行政",
        desc: "每周只休周日；法定节假日停排",
        weekend_mode: "sat_sun", weekend_days: Some("7"),
        weekend_weight: 1.5, holiday_weight: 2.0, night_weight: 1.0, staffing: "workdays",
        rotation_mode: "none", rotation_work: 1, rotation_rest: 2, rotation_groups: 4, boost: None },
    ScenarioDef { key: "admin_alt", label: "大小周", group: "行政",
        desc: "大周双休、小周周六上班；法定节假日停排",
        weekend_mode: "alt", weekend_days: None,
        weekend_weight: 1.5, holiday_weight: 2.0, night_weight: 1.0, staffing: "workdays",
        rotation_mode: "none", rotation_work: 1, rotation_rest: 2, rotation_groups: 4, boost: None },
    ScenarioDef { key: "statutory_only", label: "法定假休·周末上班", group: "行政",
        desc: "周末照常上班，只在法定/公司节假日停排",
        weekend_mode: "none", weekend_days: None,
        weekend_weight: 1.5, holiday_weight: 2.0, night_weight: 1.0, staffing: "off_holiday",
        rotation_mode: "none", rotation_work: 1, rotation_rest: 2, rotation_groups: 4, boost: None },
    ScenarioDef { key: "always_3shift", label: "全年无休·四班三运转", group: "倒班值守",
        desc: "4 组轮换 3 个班次：每班连续 2 天→换班，6 天后休 2 天；节假日×2、夜班×1.3",
        weekend_mode: "none", weekend_days: None,
        weekend_weight: 1.5, holiday_weight: 2.0, night_weight: 1.3, staffing: "all_days",
        rotation_mode: "shift_cycle", rotation_work: 2, rotation_rest: 2, rotation_groups: 4, boost: None },
    ScenarioDef { key: "always_2shift", label: "全年无休·两班倒(12h)", group: "倒班值守",
        desc: "2 组按天轮换白/夜班（每班 12 小时）；节假日×2、夜班×1.3",
        weekend_mode: "none", weekend_days: None,
        weekend_weight: 1.5, holiday_weight: 2.0, night_weight: 1.3, staffing: "all_days",
        rotation_mode: "shift_cycle", rotation_work: 1, rotation_rest: 0, rotation_groups: 2, boost: None },
    ScenarioDef { key: "always_day", label: "全年无休·固定白班", group: "倒班值守",
        desc: "人员固定白班、每天排班；节假日×2、无夜班加成",
        weekend_mode: "none", weekend_days: None,
        weekend_weight: 1.5, holiday_weight: 2.0, night_weight: 1.0, staffing: "all_days",
        rotation_mode: "fixed_shift", rotation_work: 1, rotation_rest: 0, rotation_groups: 4, boost: None },
    ScenarioDef { key: "rotate_4_3", label: "四班三运转", group: "倒班值守",
        desc: "4 组轮换 3 个班次（每班 2 天，6 上 2 休）；节假日×2、夜班×1.3",
        weekend_mode: "none", weekend_days: None,
        weekend_weight: 1.5, holiday_weight: 2.0, night_weight: 1.3, staffing: "all_days",
        rotation_mode: "shift_cycle", rotation_work: 2, rotation_rest: 2, rotation_groups: 4, boost: None },
    ScenarioDef { key: "rotate_1_2", label: "上一休二（消防/值守）", group: "倒班值守",
        desc: "上 1 天休 2 天、人员错峰；节假日×2、夜班×1.3",
        weekend_mode: "none", weekend_days: None,
        weekend_weight: 1.5, holiday_weight: 2.0, night_weight: 1.3, staffing: "all_days",
        rotation_mode: "cycle", rotation_work: 1, rotation_rest: 2, rotation_groups: 4, boost: None },
    ScenarioDef { key: "peak_season", label: "旺季加强", group: "特殊",
        desc: "平日行政班，旺季用「特殊时段」临时改为 24 小时",
        weekend_mode: "sat_sun", weekend_days: Some("6,7"),
        weekend_weight: 1.5, holiday_weight: 2.0, night_weight: 1.0, staffing: "workdays",
        rotation_mode: "none", rotation_work: 1, rotation_rest: 2, rotation_groups: 4, boost: None },
    ScenarioDef { key: "holiday_boost", label: "节假日加强岗", group: "特殊",
        desc: "每天排班，并在节假日为每个时段自动添加「仅节假日」加强岗",
        weekend_mode: "sat_sun", weekend_days: Some("6,7"),
        weekend_weight: 1.5, holiday_weight: 2.0, night_weight: 1.0, staffing: "all_days",
        rotation_mode: "none", rotation_work: 1, rotation_rest: 2, rotation_groups: 4, boost: Some("holiday") },
    ScenarioDef { key: "project_temp", label: "项目制临时值守", group: "特殊",
        desc: "每天排班、节假日×2；临时日期用日历批量设置",
        weekend_mode: "none", weekend_days: None,
        weekend_weight: 1.5, holiday_weight: 2.0, night_weight: 1.0, staffing: "all_days",
        rotation_mode: "none", rotation_work: 1, rotation_rest: 2, rotation_groups: 4, boost: None },
];

#[derive(Clone)]
struct Profile {
    weekend_mode: String,
    weekend_days: Option<String>,
    weekend_weight: f64,
    holiday_weight: f64,
    night_weight: f64,
    staffing: String,
    rotation: Option<(String, i64, i64, i64)>,
    boost: Option<String>,
}

const SNAP_KEYS: &[&str] = &[
    "weekend_mode",
    "weekend_days",
    "weekend_weight",
    "holiday_weight",
    "night_weight",
    "weight_by_daytype",
];

fn profile_snapshot(conn: &Connection) -> Result<Value, String> {
    let s = db::settings_map(conn).map_err(|e| e.to_string())?;
    let mut sm = serde_json::Map::new();
    for k in SNAP_KEYS {
        if let Some(v) = s.get(*k) {
            sm.insert((*k).to_string(), json!(v));
        }
    }
    let mut tasks = Vec::new();
    {
        let mut st = conn
            .prepare(
                "SELECT id, COALESCE(staffing_mode,'all_days'), COALESCE(rotation_mode,'none'), \
                 COALESCE(rotation_work,1), COALESCE(rotation_rest,2), COALESCE(rotation_groups,4) \
                 FROM tasks ORDER BY id",
            )
            .map_err(|e| e.to_string())?;
        let it = st
            .query_map([], |r| {
                Ok(json!({
                    "id": r.get::<_, i64>(0)?,
                    "staffing_mode": r.get::<_, String>(1)?,
                    "rotation_mode": r.get::<_, String>(2)?,
                    "rotation_work": r.get::<_, i64>(3)?,
                    "rotation_rest": r.get::<_, i64>(4)?,
                    "rotation_groups": r.get::<_, i64>(5)?,
                }))
            })
            .map_err(|e| e.to_string())?;
        for x in it {
            tasks.push(x.map_err(|e| e.to_string())?);
        }
    }
    Ok(json!({ "settings": sm, "tasks": tasks }))
}

fn restore_profile_snapshot(conn: &Connection, v: &Value) -> Result<(), String> {
    if let Some(obj) = v.get("settings").and_then(|x| x.as_object()) {
        for (k, val) in obj {
            if let Some(sv) = val.as_str() {
                db::set_setting(conn, k, sv).map_err(|e| e.to_string())?;
            }
        }
    }
    if let Some(arr) = v.get("tasks").and_then(|x| x.as_array()) {
        for t in arr {
            let id = match t.get("id").and_then(|x| x.as_i64()) {
                Some(x) => x,
                None => continue,
            };
            conn.execute(
                "UPDATE tasks SET staffing_mode=?1, rotation_mode=?2, rotation_work=?3, rotation_rest=?4, rotation_groups=?5 WHERE id=?6",
                params![
                    t.get("staffing_mode").and_then(|x| x.as_str()).unwrap_or("all_days"),
                    t.get("rotation_mode").and_then(|x| x.as_str()).unwrap_or("none"),
                    t.get("rotation_work").and_then(|x| x.as_i64()).unwrap_or(1),
                    t.get("rotation_rest").and_then(|x| x.as_i64()).unwrap_or(2),
                    t.get("rotation_groups").and_then(|x| x.as_i64()).unwrap_or(4),
                    id
                ],
            )
            .map_err(|e| e.to_string())?;
        }
    }
    Ok(())
}

pub fn webhook_logs(conn: &Connection, limit: i64) -> Res {
    let limit = limit.clamp(1, 100);
    let mut st = conn
        .prepare(
            "SELECT id, ts, ok, status, platform, content, error FROM webhook_log \
             ORDER BY id DESC LIMIT ?1",
        )
        .map_err(s500)?;
    let it = st
        .query_map(params![limit], |r| {
            Ok(json!({
                "id": r.get::<_, i64>(0)?,
                "ts": r.get::<_, String>(1)?,
                "ok": r.get::<_, i64>(2)? != 0,
                "status": r.get::<_, i64>(3)?,
                "platform": r.get::<_, String>(4)?,
                "content": r.get::<_, String>(5)?,
                "error": r.get::<_, String>(6)?,
            }))
        })
        .map_err(s500)?;
    let mut out = Vec::new();
    for x in it {
        out.push(x.map_err(s500)?);
    }
    ok(Value::Array(out))
}

pub fn scenario_history(conn: &Connection, limit: i64) -> Res {
    let limit = limit.clamp(1, 50);
    let mut st = conn
        .prepare("SELECT id, ts, label FROM scenario_history ORDER BY id DESC LIMIT ?1")
        .map_err(s500)?;
    let it = st
        .query_map(params![limit], |r| {
            Ok(json!({
                "id": r.get::<_, i64>(0)?,
                "ts": r.get::<_, String>(1)?,
                "label": r.get::<_, String>(2)?,
            }))
        })
        .map_err(s500)?;
    let mut out = Vec::new();
    for x in it {
        out.push(x.map_err(s500)?);
    }
    ok(Value::Array(out))
}

/// 撤销最近一次场景应用（恢复应用前的周末规则/系数与各排班表的停排/轮转）。
pub fn revert_scenario(conn: &Connection) -> Res {
    let row: Option<(i64, String, String)> = conn
        .query_row(
            "SELECT id, label, before_json FROM scenario_history ORDER BY id DESC LIMIT 1",
            [],
            |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)),
        )
        .ok();
    let (id, label, before) = match row {
        Some(x) => x,
        None => return err("没有可撤销的场景应用"),
    };
    let v: Value = match serde_json::from_str(&before) {
        Ok(x) => x,
        Err(e) => return Err(s500(e)),
    };
    if let Err(e) = restore_profile_snapshot(conn, &v) {
        return Err(s500(e));
    }
    let _ = conn.execute("DELETE FROM scenario_history WHERE id=?1", params![id]);
    ok(json!({ "ok": true, "reverted": label }))
}

fn parse_profile(v: &Value) -> Result<Profile, String> {
    let wm = v
        .get("weekend_mode")
        .and_then(|x| x.as_str())
        .unwrap_or("sat_sun")
        .to_string();
    if !matches!(wm.as_str(), "sat_sun" | "alt" | "none") {
        return Err("weekend_mode 只能取 sat_sun/alt/none".into());
    }
    let wd = v
        .get("weekend_days")
        .and_then(|x| x.as_str())
        .map(|x| x.trim().to_string())
        .filter(|x| !x.is_empty());
    let f = |k: &str, d: f64| {
        v.get(k)
            .and_then(|x| x.as_f64())
            .unwrap_or(d)
            .clamp(0.0, 9.0)
    };
    let staffing = v
        .get("staffing_mode")
        .and_then(|x| x.as_str())
        .unwrap_or("all_days")
        .to_string();
    if !matches!(staffing.as_str(), "all_days" | "workdays" | "off_holiday" | "keep") {
        return Err("staffing_mode 不合法".into());
    }
    let rotation = match v.get("rotation_mode").and_then(|x| x.as_str()) {
        Some(m) if matches!(m, "none" | "cycle" | "fixed_shift" | "shift_cycle") => Some((
            m.to_string(),
            v.get("rotation_work").and_then(|x| x.as_i64()).unwrap_or(1).clamp(1, 30),
            v.get("rotation_rest").and_then(|x| x.as_i64()).unwrap_or(2).clamp(0, 30),
            v.get("rotation_groups").and_then(|x| x.as_i64()).unwrap_or(4).clamp(1, 20),
        )),
        _ => None,
    };
    let boost = v
        .get("boost")
        .and_then(|x| x.as_str())
        .filter(|x| matches!(*x, "holiday" | "weekend"))
        .map(|x| x.to_string());
    Ok(Profile {
        weekend_mode: wm,
        weekend_days: wd,
        weekend_weight: f("weekend_weight", 1.5),
        holiday_weight: f("holiday_weight", 2.0),
        night_weight: f("night_weight", 1.0),
        staffing,
        rotation,
        boost,
    })
}

fn apply_profile(conn: &Connection, p: &Profile) -> Result<i64, String> {
    db::set_setting(conn, "weekend_mode", &p.weekend_mode).map_err(|e| e.to_string())?;
    if let Some(days) = &p.weekend_days {
        db::set_setting(conn, "weekend_days", days).map_err(|e| e.to_string())?;
    }
    db::set_setting(conn, "weight_by_daytype", "1").map_err(|e| e.to_string())?;
    db::set_setting(conn, "weekend_weight", &p.weekend_weight.to_string()).map_err(|e| e.to_string())?;
    db::set_setting(conn, "holiday_weight", &p.holiday_weight.to_string()).map_err(|e| e.to_string())?;
    db::set_setting(conn, "night_weight", &p.night_weight.to_string()).map_err(|e| e.to_string())?;
    let n = if p.staffing == "keep" {
        conn.query_row("SELECT COUNT(*) FROM tasks", [], |r| r.get::<_, i64>(0))
            .unwrap_or(0)
    } else {
        conn.execute("UPDATE tasks SET staffing_mode=?1", params![p.staffing])
            .map_err(|e| e.to_string())? as i64
    };
    if p.staffing != "keep" {
        if let Some((m, w, r, g)) = &p.rotation {
        conn.execute(
            "UPDATE tasks SET rotation_mode=?1, rotation_work=?2, rotation_rest=?3, rotation_groups=?4",
            params![m, w, r, g],
        )
        .map_err(|e| e.to_string())?;
        }
    }
    if let Some(scope) = &p.boost {
        let tids: Vec<i64> = {
            let mut st = conn
                .prepare("SELECT id FROM tasks")
                .map_err(|e| e.to_string())?;
            let it = st.query_map([], |r| r.get::<_, i64>(0)).map_err(|e| e.to_string())?;
            it.flatten().collect()
        };
        for tid in tids {
            let body = json!({ "scope": scope, "count": 1 });
            let _ = add_boost_positions(conn, tid, &body);
        }
    }
    Ok(n as i64)
}

pub fn get_scenarios(conn: &Connection) -> Res {
    let mut items: Vec<Value> = SCENARIOS
        .iter()
        .map(|x| {
            json!({
                "key": x.key, "label": x.label, "group": x.group, "desc": x.desc,
                "weekend_mode": x.weekend_mode, "weekend_days": x.weekend_days,
                "weekend_weight": x.weekend_weight, "holiday_weight": x.holiday_weight,
                "night_weight": x.night_weight, "staffing_mode": x.staffing,
                "rotation_mode": x.rotation_mode, "rotation_work": x.rotation_work,
                "rotation_rest": x.rotation_rest, "rotation_groups": x.rotation_groups,
                "boost": x.boost,
                "custom": false,
            })
        })
        .collect();
    if let Ok(mut st) = conn.prepare("SELECT id, name, config FROM scenarios ORDER BY id") {
        if let Ok(it) = st.query_map([], |r| {
            Ok((
                r.get::<_, i64>(0)?,
                r.get::<_, String>(1)?,
                r.get::<_, String>(2)?,
            ))
        }) {
            for x in it.flatten() {
                let (id, name, cfg) = x;
                let v: Value = serde_json::from_str(&cfg).unwrap_or(json!({}));
                let p = parse_profile(&v).unwrap_or(Profile {
                    weekend_mode: "sat_sun".into(),
                    weekend_days: None,
                    weekend_weight: 1.5,
                    holiday_weight: 2.0,
                    night_weight: 1.0,
                    staffing: "all_days".into(),
                    rotation: None,
                    boost: None,
                });
                items.push(json!({
                    "key": format!("custom:{}", id),
                    "label": name,
                    "group": "自定义",
                    "desc": "自定义场景",
                    "weekend_mode": p.weekend_mode, "weekend_days": p.weekend_days,
                    "weekend_weight": p.weekend_weight, "holiday_weight": p.holiday_weight,
                    "night_weight": p.night_weight, "staffing_mode": p.staffing,
                    "rotation_mode": p.rotation.as_ref().map(|x| x.0.clone()),
                    "boost": p.boost,
                    "custom": true, "id": id,
                }));
            }
        }
    }
    ok(Value::Array(items))
}

pub fn save_scenario(conn: &Connection, body: &Value) -> Res {
    let name = arg_str(body, "name");
    if name.trim().is_empty() {
        return err("请输入场景名称");
    }
    if name.chars().count() > 40 {
        return err("场景名称最多 40 字");
    }
    let cfg = body.get("config").cloned().unwrap_or(json!({}));
    let p = match parse_profile(&cfg) {
        Ok(x) => x,
        Err(e) => return err(&e),
    };
    let mut cfg_json = json!({
        "weekend_mode": p.weekend_mode, "weekend_days": p.weekend_days,
        "weekend_weight": p.weekend_weight, "holiday_weight": p.holiday_weight,
        "night_weight": p.night_weight, "staffing_mode": p.staffing,
    });
    if let Some((m, w, r, g)) = &p.rotation {
        cfg_json["rotation_mode"] = json!(m);
        cfg_json["rotation_work"] = json!(w);
        cfg_json["rotation_rest"] = json!(r);
        cfg_json["rotation_groups"] = json!(g);
    }
    if let Some(b) = &p.boost {
        cfg_json["boost"] = json!(b);
    }
    conn.execute(
        "INSERT INTO scenarios(name, config, created_at) VALUES(?1,?2,?3) \
         ON CONFLICT(name) DO UPDATE SET config=excluded.config",
        params![name.trim(), cfg_json.to_string(), chrono::Local::now().format("%Y-%m-%d %H:%M:%S").to_string()],
    )
    .map_err(s500)?;
    let id: i64 = conn
        .query_row("SELECT id FROM scenarios WHERE name=?1", params![name.trim()], |r| r.get(0))
        .map_err(s500)?;
    ok(json!({ "ok": true, "id": id, "name": name.trim() }))
}

pub fn delete_scenario(conn: &Connection, id: i64) -> Res {
    let n = conn
        .execute("DELETE FROM scenarios WHERE id=?1", params![id])
        .map_err(s500)?;
    ok(json!({ "ok": true, "removed": n }))
}

/// 一键应用公司排班场景：周末规则 + 加权 + 停排 + 轮转 + 加强岗。
pub fn apply_scenario(conn: &Connection, body: &Value) -> Res {
    let key = arg_str(body, "scenario");
    let (prof, label, desc) = if let Some(idstr) = key.strip_prefix("custom:") {
        let id: i64 = match idstr.parse() {
            Ok(v) => v,
            Err(_) => return err("自定义场景编号非法"),
        };
        let (name, cfg): (String, String) = match conn.query_row(
            "SELECT name, config FROM scenarios WHERE id=?1",
            params![id],
            |r| Ok((r.get(0)?, r.get(1)?)),
        ) {
            Ok(x) => x,
            Err(_) => return err_code(404, "自定义场景不存在"),
        };
        let v: Value = serde_json::from_str(&cfg).unwrap_or(json!({}));
        let p = match parse_profile(&v) {
            Ok(x) => x,
            Err(e) => return err(&e),
        };
        (p, name, "自定义场景".to_string())
    } else {
        let def = match SCENARIOS.iter().find(|x| x.key == key) {
            Some(x) => x,
            None => return err("未知场景"),
        };
        (
            Profile {
                weekend_mode: def.weekend_mode.to_string(),
                weekend_days: def.weekend_days.map(|s| s.to_string()),
                weekend_weight: def.weekend_weight,
                holiday_weight: def.holiday_weight,
                night_weight: def.night_weight,
                staffing: def.staffing.to_string(),
                rotation: Some((
                    def.rotation_mode.to_string(),
                    def.rotation_work,
                    def.rotation_rest,
                    def.rotation_groups,
                )),
                boost: def.boost.map(|s| s.to_string()),
            },
            def.label.to_string(),
            def.desc.to_string(),
        )
    };
    let before = match profile_snapshot(conn) {
        Ok(x) => x,
        Err(e) => return Err(s500(e)),
    };
    let n = match apply_profile(conn, &prof) {
        Ok(n) => n,
        Err(e) => return Err(s500(e)),
    };
    if let Ok(after) = profile_snapshot(conn) {
        let _ = conn.execute(
            "INSERT INTO scenario_history(ts, label, before_json, after_json) VALUES(?1,?2,?3,?4)",
            params![
                chrono::Local::now().format("%Y-%m-%d %H:%M:%S").to_string(),
                label,
                before.to_string(),
                after.to_string()
            ],
        );
        let _ = conn.execute(
            "DELETE FROM scenario_history WHERE id <= (SELECT IFNULL(MAX(id),0)-50 FROM scenario_history)",
            [],
        );
    }
    ok(json!({
        "ok": true, "scenario": key, "label": label, "desc": desc,
        "staffing_mode": prof.staffing, "tasks": n,
        "rotation_mode": prof.rotation.as_ref().map(|x| x.0.clone()),
        "boost": prof.boost,
        "profile": {
            "weekend_mode": prof.weekend_mode, "weekend_days": prof.weekend_days,
            "weekend_weight": prof.weekend_weight, "holiday_weight": prof.holiday_weight,
            "night_weight": prof.night_weight,
        }
    }))
}

// ---------------------------------------------------------------- 加强岗自动生成

/// 为任务的每个时段自动添加“仅节假日/仅周末”的加强岗（已存在则跳过）。
pub fn add_boost_positions(conn: &Connection, task_id: i64, body: &Value) -> Res {
    let scope = match arg_str(body, "scope").as_str() {
        "weekend" => "weekend",
        _ => "holiday",
    };
    let count = arg_i64(body, "count").unwrap_or(1).clamp(1, 5);
    let name = {
        let n = arg_str(body, "name");
        if n.trim().is_empty() {
            if scope == "weekend" { "周末加强岗".to_string() } else { "节假日加强岗".to_string() }
        } else {
            n.trim().to_string()
        }
    };
    let exists: i64 = conn
        .query_row("SELECT COUNT(*) FROM tasks WHERE id=?1", params![task_id], |r| r.get(0))
        .map_err(s500)?;
    if exists == 0 {
        return err_code(404, "任务不存在");
    }
    let slots: Vec<(i64, Option<i64>, String)> = {
        let mut st = conn
            .prepare(
                "SELECT id, (SELECT perm_id FROM positions WHERE slot_id=slots.id ORDER BY id LIMIT 1), \
                 (SELECT COALESCE(perm_ids,'[]') FROM positions WHERE slot_id=slots.id ORDER BY id LIMIT 1) \
                 FROM slots WHERE task_id=?1 ORDER BY idx",
            )
            .map_err(s500)?;
        let it = st
            .query_map(params![task_id], |r| {
                Ok((
                    r.get::<_, i64>(0)?,
                    r.get::<_, Option<i64>>(1)?,
                    r.get::<_, Option<String>>(2)?.unwrap_or_else(|| "[]".into()),
                ))
            })
            .map_err(s500)?;
        it.flatten().collect()
    };
    let mut added = 0i64;
    let mut skipped = 0i64;
    for (slot_id, perm_id, perm_ids) in slots {
        let dup: i64 = conn
            .query_row(
                "SELECT COUNT(*) FROM positions WHERE slot_id=?1 AND only_days=?2 AND name=?3",
                params![slot_id, scope, name],
                |r| r.get(0),
            )
            .unwrap_or(0);
        if dup > 0 {
            skipped += 1;
            continue;
        }
        for k in 0..count {
            let nm = if count == 1 {
                name.clone()
            } else {
                format!("{}{}", name, k + 1)
            };
            conn.execute(
                "INSERT INTO positions(slot_id, name, perm_id, perm_ids, only_days) VALUES(?1,?2,?3,?4,?5)",
                params![slot_id, nm, perm_id, perm_ids, scope],
            )
            .map_err(s500)?;
            added += 1;
        }
    }
    ok(json!({ "ok": true, "added": added, "skipped": skipped, "scope": scope }))
}

// ---------------------------------------------------------------- 特殊时段

pub fn get_periods(conn: &Connection, task_id: i64) -> Res {
    let mut st = conn
        .prepare(
            "SELECT id, task_id, start_date, end_date, staffing_mode, note \
             FROM staffing_periods WHERE task_id=?1 ORDER BY start_date, id",
        )
        .map_err(s500)?;
    let it = st
        .query_map(params![task_id], |r| {
            Ok(json!({
                "id": r.get::<_, i64>(0)?,
                "task_id": r.get::<_, i64>(1)?,
                "start": r.get::<_, String>(2)?,
                "end": r.get::<_, String>(3)?,
                "staffing_mode": r.get::<_, String>(4)?,
                "note": r.get::<_, String>(5)?,
            }))
        })
        .map_err(s500)?;
    let mut out = Vec::new();
    for x in it {
        out.push(x.map_err(s500)?);
    }
    ok(Value::Array(out))
}

pub fn post_period(conn: &Connection, task_id: i64, body: &Value) -> Res {
    let start = arg_str(body, "start");
    let end = arg_str(body, "end");
    let mode = arg_str(body, "staffing_mode");
    let note = arg_str(body, "note");
    let a = match chrono::NaiveDate::parse_from_str(&start, "%Y-%m-%d") {
        Ok(x) => x,
        Err(_) => return err("开始日期格式应为 YYYY-MM-DD"),
    };
    let b = match chrono::NaiveDate::parse_from_str(&end, "%Y-%m-%d") {
        Ok(x) => x,
        Err(_) => return err("结束日期格式应为 YYYY-MM-DD"),
    };
    if b < a {
        return err("结束日期早于开始日期");
    }
    if !matches!(mode.as_str(), "all_days" | "workdays" | "off_holiday") {
        return err("特殊时段的覆盖策略只能是 all_days/workdays/off_holiday");
    }
    let exists: i64 = conn
        .query_row("SELECT COUNT(*) FROM tasks WHERE id=?1", params![task_id], |r| r.get(0))
        .map_err(s500)?;
    if exists == 0 {
        return err_code(404, "任务不存在");
    }
    conn.execute(
        "INSERT INTO staffing_periods(task_id, start_date, end_date, staffing_mode, note) VALUES(?1,?2,?3,?4,?5)",
        params![task_id, start, end, mode, note],
    )
    .map_err(s500)?;
    let id = conn.last_insert_rowid();
    ok(json!({ "id": id }))
}

pub fn delete_period(conn: &Connection, period_id: i64) -> Res {
    let n = conn
        .execute("DELETE FROM staffing_periods WHERE id=?1", params![period_id])
        .map_err(s500)?;
    ok(json!({ "ok": true, "removed": n }))
}

// ---------------------------------------------------------------- 日历 / 节假日

pub fn get_calendar(conn: &Connection, year: i32, month: Option<u32>) -> Res {
    if !(1970..=2999).contains(&year) {
        return err("请指定年份");
    }
    if let Some(m) = month {
        if !(1..=12).contains(&m) {
            return err("月份应为 1~12");
        }
    }
    let list = crate::calendar::list(conn, year, month).map_err(s500)?;
    let items: Vec<Value> = list.iter().map(|d| d.to_json()).collect();
    ok(json!({
        "year": year,
        "month": month,
        "settings": {
            "weekend_mode": db::get_setting(conn, "weekend_mode"),
            "weekend_days": db::get_setting(conn, "weekend_days"),
            "alt_anchor": db::get_setting(conn, "alt_anchor"),
            "weight_by_daytype": db::get_setting(conn, "weight_by_daytype"),
            "weekend_weight": db::get_setting(conn, "weekend_weight"),
            "holiday_weight": db::get_setting(conn, "holiday_weight"),
        },
        "items": items,
    }))
}

pub fn put_calendar(conn: &Connection, date: &str, body: &Value) -> Res {
    let kind = arg_str(body, "kind");
    let name = arg_str(body, "name");
    let note = arg_str(body, "note");
    crate::calendar::upsert(conn, date, &kind, &name, &note).map_err(|e| (400u16, e))?;
    ok(json!({ "ok": true, "date": date, "kind": kind }))
}

pub fn delete_calendar(conn: &Connection, date: &str) -> Res {
    let n = crate::calendar::remove(conn, date).map_err(s500)?;
    ok(json!({ "ok": true, "removed": n }))
}

pub fn batch_calendar(conn: &Connection, body: &Value) -> Res {
    let start = arg_str(body, "start");
    let end = arg_str(body, "end");
    let kind = arg_str(body, "kind");
    let name = arg_str(body, "name");
    let n = crate::calendar::batch(conn, &start, &end, &kind, &name).map_err(|e| (400u16, e))?;
    ok(json!({ "ok": true, "days": n }))
}

fn preset_days_from(body: &Value) -> Result<Vec<crate::calendar::PresetDay>, String> {
    let arr = body
        .get("days")
        .and_then(|x| x.as_array())
        .ok_or_else(|| "缺少 days 数组".to_string())?;
    let mut out = Vec::new();
    for d in arr {
        let date = d
            .get("date")
            .and_then(|x| x.as_str())
            .ok_or_else(|| "days 中存在缺少 date 的项".to_string())?;
        let kind = d.get("kind").and_then(|x| x.as_str()).unwrap_or("");
        let is_off = if !kind.is_empty() {
            kind == crate::calendar::K_HOLIDAY
        } else {
            d.get("isOffDay").and_then(|x| x.as_bool()).unwrap_or(true)
        };
        out.push(crate::calendar::PresetDay {
            date: date.to_string(),
            name: d.get("name").and_then(|x| x.as_str()).unwrap_or("").to_string(),
            is_off,
        });
    }
    Ok(out)
}

/// 从网络（或内置）拉取节假日；save=true 时写入。
pub fn fetch_calendar(conn: &Connection, body: &Value) -> Res {
    let year = arg_i64(body, "year").unwrap_or(0) as i32;
    if year == 0 {
        return err("缺少 year");
    }
    let month = arg_i64(body, "month").filter(|m| (1..=12).contains(m)).map(|m| m as u32);
    let save = body.get("save").and_then(|x| x.as_bool()).unwrap_or(false);
    let mut source = body
        .get("source")
        .and_then(|x| x.as_str())
        .unwrap_or("network")
        .to_string();
    let mut warning: Option<String> = body
        .get("warning")
        .and_then(|x| x.as_str())
        .map(|x| x.to_string());
    // 已由调用方（服务端）预先拉取好数据时，直接使用，避免在数据库事务里做网络请求
    let days = if body.get("days").is_some() {
        preset_days_from(body).map_err(|e| (400u16, e))?
    } else {
        match crate::calendar::fetch_preset(conn, year) {
            Ok(d) => d,
            Err(e) => {
                warning = Some(format!("在线获取失败：{e}"));
                source = "bundled".to_string();
                match crate::calendar::bundled_preset(year) {
                    Some(d) => d,
                    None => {
                        return err(&format!("在线获取失败，且未内置 {} 年数据：{}", year, e))
                    }
                }
            }
        }
    };
    let total = days.len();
    let items: Vec<Value> = days
        .iter()
        .filter(|d| {
            month
                .map(|m| d.date.get(5..7).and_then(|x| x.parse::<u32>().ok()) == Some(m))
                .unwrap_or(true)
        })
        .map(|d| {
            json!({
                "date": d.date,
                "name": d.name,
                "kind": if d.is_off { crate::calendar::K_HOLIDAY } else { crate::calendar::K_MAKEUP },
            })
        })
        .collect();
    let mut applied = 0;
    let mut skipped = 0;
    if save {
        let (a, _c, s) = crate::calendar::apply_preset(conn, &days, year, month).map_err(s500)?;
        applied = a;
        skipped = s;
    }
    ok(json!({
        "ok": true, "source": source, "year": year, "month": month,
        "total": total, "applied": applied, "skipped": skipped,
        "warning": warning, "items": items,
    }))
}

pub fn import_calendar(conn: &Connection, body: &Value) -> Res {
    let year = arg_i64(body, "year").unwrap_or(0) as i32;
    if year == 0 {
        return err("缺少 year");
    }
    let month = arg_i64(body, "month").filter(|m| (1..=12).contains(m)).map(|m| m as u32);
    let days = match preset_days_from(body) {
        Ok(d) => d,
        Err(e) => return err(&e),
    };
    let (applied, _c, skipped) = crate::calendar::apply_preset(conn, &days, year, month).map_err(s500)?;
    ok(json!({ "ok": true, "applied": applied, "skipped": skipped }))
}

pub fn reset_calendar(conn: &Connection, body: &Value) -> Res {
    let year = arg_i64(body, "year").unwrap_or(0) as i32;
    if year == 0 {
        return err("缺少 year");
    }
    let month = arg_i64(body, "month").filter(|m| (1..=12).contains(m)).map(|m| m as u32);
    let n = crate::calendar::reset_preset(conn, year, month).map_err(s500)?;
    ok(json!({ "ok": true, "removed": n }))
}

pub fn export_calendar(conn: &Connection, year: i32, month: Option<u32>) -> BytesRes {
    let list = crate::calendar::list(conn, year, month).map_err(s500)?;
    let mut out = String::from("日期,类型,名称,来源\n");
    for d in list {
        out.push_str(&format!(
            "{},{},{},{}\n",
            d.date,
            crate::calendar::kind_label(&d.kind),
            d.name.replace(',', "，"),
            d.source
        ));
    }
    Ok(out.into_bytes())
}
