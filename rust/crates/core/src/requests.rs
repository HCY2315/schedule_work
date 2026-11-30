//! 请假 / 换班申请与审批。

use chrono::NaiveDate;
use rusqlite::{params, Connection};
use serde_json::{json, Value};

type RRes = Result<Value, (u16, String)>;

fn s500(e: impl std::fmt::Display) -> (u16, String) {
    eprintln!("[ERROR] requests: {}", e);
    (500, "服务器内部错误".to_string())
}
fn bad(msg: &str) -> (u16, String) {
    (400, msg.to_string())
}
fn sarg(b: &Value, k: &str) -> String {
    b.get(k).and_then(|x| x.as_str()).unwrap_or("").trim().to_string()
}
fn iarg(b: &Value, k: &str) -> Option<i64> {
    b.get(k).and_then(|x| x.as_i64())
}
fn now() -> String {
    crate::clock::now().format("%Y-%m-%d %H:%M:%S").to_string()
}

pub fn list(conn: &Connection, status: Option<&str>) -> RRes {
    let sql = "SELECT r.id, r.kind, r.person_id, p.name, r.date, r.att_kind, COALESCE(k.label,''), \
               r.target_person_id, COALESCE(tp.name,''), r.reason, r.status, r.created_by, r.created_at, \
               r.reviewed_by, r.reviewed_at, r.review_note \
               FROM requests r JOIN persons p ON p.id=r.person_id \
               LEFT JOIN persons tp ON tp.id=r.target_person_id \
               LEFT JOIN att_kinds k ON k.kind=r.att_kind \
               WHERE (?1='' OR r.status=?1) ORDER BY r.id DESC LIMIT 200";
    let mut st = conn.prepare(sql).map_err(s500)?;
    let it = st
        .query_map(params![status.unwrap_or("")], |r| {
            Ok(json!({
                "id": r.get::<_, i64>(0)?,
                "kind": r.get::<_, String>(1)?,
                "person_id": r.get::<_, i64>(2)?,
                "person_name": r.get::<_, String>(3)?,
                "date": r.get::<_, String>(4)?,
                "att_kind": r.get::<_, String>(5)?,
                "att_kind_label": r.get::<_, String>(6)?,
                "target_person_id": r.get::<_, Option<i64>>(7)?,
                "target_person_name": r.get::<_, String>(8)?,
                "reason": r.get::<_, String>(9)?,
                "status": r.get::<_, String>(10)?,
                "created_by": r.get::<_, String>(11)?,
                "created_at": r.get::<_, String>(12)?,
                "reviewed_by": r.get::<_, String>(13)?,
                "reviewed_at": r.get::<_, String>(14)?,
                "review_note": r.get::<_, String>(15)?,
            }))
        })
        .map_err(s500)?;
    let mut out = Vec::new();
    for x in it {
        out.push(x.map_err(s500)?);
    }
    Ok(json!(out))
}

pub fn create(conn: &Connection, body: &Value, actor: &str) -> RRes {
    let kind = sarg(body, "kind");
    if !matches!(kind.as_str(), "leave" | "swap") {
        return Err(bad("类型只能是 leave/swap"));
    }
    let person_id = iarg(body, "person_id").ok_or_else(|| bad("请选择人员"))?;
    let date = sarg(body, "date");
    if NaiveDate::parse_from_str(&date, "%Y-%m-%d").is_err() {
        return Err(bad("日期格式应为 YYYY-MM-DD"));
    }
    if conn
        .query_row("SELECT COUNT(*) FROM persons WHERE id=?1", params![person_id], |r| r.get::<_, i64>(0))
        .unwrap_or(0)
        == 0
    {
        return Err(bad("人员不存在"));
    }
    let mut att_kind = String::new();
    let mut target = None;
    if kind == "leave" {
        att_kind = sarg(body, "att_kind");
        if att_kind.is_empty() {
            att_kind = "a".to_string();
        }
        let ok: i64 = conn
            .query_row(
                "SELECT COUNT(*) FROM att_kinds WHERE kind=?1",
                params![att_kind],
                |r| r.get(0),
            )
            .unwrap_or(0);
        if ok == 0 {
            return Err(bad("考勤类型不存在"));
        }
    } else {
        let t = iarg(body, "target_person_id").ok_or_else(|| bad("请选择换班对象"))?;
        if t == person_id {
            return Err(bad("换班对象不能是本人"));
        }
        if conn
            .query_row("SELECT COUNT(*) FROM persons WHERE id=?1", params![t], |r| r.get::<_, i64>(0))
            .unwrap_or(0)
            == 0
        {
            return Err(bad("换班对象不存在"));
        }
        target = Some(t);
    }
    let reason = sarg(body, "reason");
    conn.execute(
        "INSERT INTO requests(kind,person_id,target_person_id,date,att_kind,reason,status,created_by,created_at) \
         VALUES(?1,?2,?3,?4,?5,?6,'pending',?7,?8)",
        params![kind, person_id, target, date, att_kind, reason, actor, now()],
    )
    .map_err(s500)?;
    Ok(json!({ "id": conn.last_insert_rowid() }))
}

pub fn review(conn: &Connection, id: i64, approve: bool, note: &str, actor: &str) -> RRes {
    let row = conn
        .query_row(
            "SELECT kind, person_id, target_person_id, date, att_kind, reason, status FROM requests WHERE id=?1",
            params![id],
            |r| {
                Ok((
                    r.get::<_, String>(0)?,
                    r.get::<_, i64>(1)?,
                    r.get::<_, Option<i64>>(2)?,
                    r.get::<_, String>(3)?,
                    r.get::<_, String>(4)?,
                    r.get::<_, String>(5)?,
                    r.get::<_, String>(6)?,
                ))
            },
        )
        .map_err(|_| (404u16, "申请不存在".to_string()))?;
    let (kind, person_id, target, date, att_kind, reason, status) = row;
    if status != "pending" {
        return Err(bad("该申请已处理，不能重复审批"));
    }
    let mut needs_cover: Vec<Value> = Vec::new();
    if approve {
        if kind == "leave" {
            conn.execute(
                "INSERT INTO attendance(person_id,date,kind,reason) VALUES(?1,?2,?3,?4) \
                 ON CONFLICT(person_id,date) DO UPDATE SET kind=excluded.kind, reason=excluded.reason",
                params![person_id, date, att_kind, reason],
            )
            .map_err(s500)?;
            let mut st = conn
                .prepare(
                    "SELECT sc.task_id, t.name, sc.slot_id, s.start, s.\"end\", sc.position_id, po.name \
                     FROM schedules sc JOIN tasks t ON t.id=sc.task_id JOIN slots s ON s.id=sc.slot_id \
                     JOIN positions po ON po.id=sc.position_id \
                     WHERE sc.person_id=?1 AND sc.date=?2 ORDER BY s.start, po.id",
                )
                .map_err(s500)?;
            let it = st
                .query_map(params![person_id, date], |r| {
                    Ok(json!({
                        "task_id": r.get::<_, i64>(0)?,
                        "task_name": r.get::<_, String>(1)?,
                        "slot_id": r.get::<_, i64>(2)?,
                        "start": r.get::<_, String>(3)?,
                        "end": r.get::<_, String>(4)?,
                        "position_id": r.get::<_, i64>(5)?,
                        "position_name": r.get::<_, String>(6)?,
                    }))
                })
                .map_err(s500)?;
            for x in it {
                needs_cover.push(x.map_err(s500)?);
            }
        } else {
            let other = target.ok_or_else(|| bad("换班申请缺少对象"))?;
            let kinds = crate::scheduler::Kinds::load(conn);
            for (pid, who) in [(person_id, "申请人"), (other, "换班对象")] {
                let k = crate::scheduler::attendance_kind(conn, pid, &date).map_err(s500)?;
                if kinds.absent(k.as_deref()) {
                    return Err(bad(&format!("{}当天已登记不在岗，请先处理考勤", who)));
                }
            }
            // 有顶班关系时不自动换班
            let covers: i64 = conn
                .query_row(
                    "SELECT COUNT(*) FROM schedules WHERE date=?1 AND \
                     ((person_id IN (?2,?3) AND cover_of IS NOT NULL) OR cover_of IN (?2,?3))",
                    params![date, person_id, other],
                    |r| r.get(0),
                )
                .unwrap_or(0);
            if covers > 0 {
                return Err(bad("该日期存在顶班关系，请先撤销顶班再换班"));
            }
            let rows: Vec<(i64, i64, i64, i64)> = {
                let mut st = conn
                    .prepare(
                        "SELECT task_id, slot_id, position_id, person_id FROM schedules \
                         WHERE date=?1 AND person_id IN (?2,?3) AND cover_of IS NULL",
                    )
                    .map_err(s500)?;
                let it = st
                    .query_map(params![date, person_id, other], |r| {
                        Ok((
                            r.get::<_, i64>(0)?,
                            r.get::<_, i64>(1)?,
                            r.get::<_, i64>(2)?,
                            r.get::<_, i64>(3)?,
                        ))
                    })
                    .map_err(s500)?;
                let mut v = Vec::new();
                for x in it {
                    v.push(x.map_err(s500)?);
                }
                v
            };
            let has_a = rows.iter().any(|r| r.3 == person_id);
            let has_b = rows.iter().any(|r| r.3 == other);
            if !has_a || !has_b {
                return Err(bad("两人当天都必须有排班才能换班"));
            }
            conn.execute(
                "DELETE FROM schedules WHERE date=?1 AND person_id IN (?2,?3) AND cover_of IS NULL",
                params![date, person_id, other],
            )
            .map_err(s500)?;
            for (tid, sid, pos, pid) in &rows {
                let new_pid = if *pid == person_id { other } else { person_id };
                crate::scheduler::insert_schedule(conn, *tid, &date, *sid, *pos, new_pid, None)
                    .map_err(s500)?;
            }
        }
    }
    for item in needs_cover.iter_mut() {
        let tid = item["task_id"].as_i64().unwrap_or(0);
        let pos = item["position_id"].as_i64().unwrap_or(0);
        let cands = crate::scheduler::suggest_covers(conn, tid, &date, pos, Some(3))
            .unwrap_or_default();
        if let Some(o) = item.as_object_mut() {
            o.insert("date".to_string(), json!(date));
            o.insert("candidates".to_string(), json!(cands));
        }
    }
    conn.execute(
        "UPDATE requests SET status=?1, reviewed_by=?2, reviewed_at=?3, review_note=?4 WHERE id=?5",
        params![
            if approve { "approved" } else { "rejected" },
            actor,
            now(),
            note,
            id
        ],
    )
    .map_err(s500)?;
    Ok(json!({
        "ok": true,
        "status": if approve { "approved" } else { "rejected" },
        "needs_cover": needs_cover,
    }))
}

pub fn revoke(conn: &Connection, id: i64, actor: &str) -> RRes {
    let row = conn
        .query_row(
            "SELECT kind, person_id, target_person_id, date, att_kind, status FROM requests WHERE id=?1",
            params![id],
            |r| {
                Ok((
                    r.get::<_, String>(0)?,
                    r.get::<_, i64>(1)?,
                    r.get::<_, Option<i64>>(2)?,
                    r.get::<_, String>(3)?,
                    r.get::<_, String>(4)?,
                    r.get::<_, String>(5)?,
                ))
            },
        )
        .map_err(|_| (404u16, "申请不存在".to_string()))?;
    let (kind, person_id, target, date, att_kind, status) = row;
    if status != "approved" {
        return Err(bad("只能撤销已通过的申请"));
    }
    if kind == "leave" {
        let covers: i64 = conn
            .query_row(
                "SELECT COUNT(*) FROM schedules WHERE date=?1 AND cover_of=?2",
                params![date, person_id],
                |r| r.get(0),
            )
            .unwrap_or(0);
        if covers > 0 {
            return Err(bad("该申请已有顶班安排，请先撤销顶班"));
        }
        let cur: Option<String> = conn
            .query_row(
                "SELECT kind FROM attendance WHERE person_id=?1 AND date=?2",
                params![person_id, date],
                |r| r.get(0),
            )
            .ok();
        if let Some(k) = cur {
            if k != att_kind {
                return Err(bad("考勤已被修改，无法自动撤销，请手工处理"));
            }
            conn.execute(
                "DELETE FROM attendance WHERE person_id=?1 AND date=?2",
                params![person_id, date],
            )
            .map_err(s500)?;
        }
    } else {
        let other = target.ok_or_else(|| bad("换班申请缺少对象"))?;
        let covers: i64 = conn
            .query_row(
                "SELECT COUNT(*) FROM schedules WHERE date=?1 AND \
                 ((person_id IN (?2,?3) AND cover_of IS NOT NULL) OR cover_of IN (?2,?3))",
                params![date, person_id, other],
                |r| r.get(0),
            )
            .unwrap_or(0);
        if covers > 0 {
            return Err(bad("该日期存在顶班关系，请先撤销顶班"));
        }
        let rows: Vec<(i64, i64, i64, i64)> = {
            let mut st = conn
                .prepare(
                    "SELECT task_id, slot_id, position_id, person_id FROM schedules \
                     WHERE date=?1 AND person_id IN (?2,?3) AND cover_of IS NULL",
                )
                .map_err(s500)?;
            let it = st
                .query_map(params![date, person_id, other], |r| {
                    Ok((
                        r.get::<_, i64>(0)?,
                        r.get::<_, i64>(1)?,
                        r.get::<_, i64>(2)?,
                        r.get::<_, i64>(3)?,
                    ))
                })
                .map_err(s500)?;
            let mut v = Vec::new();
            for x in it {
                v.push(x.map_err(s500)?);
            }
            v
        };
        let has_a = rows.iter().any(|r| r.3 == person_id);
        let has_b = rows.iter().any(|r| r.3 == other);
        if !has_a || !has_b {
            return Err(bad("排班已变化，无法自动撤销，请手工调整"));
        }
        conn.execute(
            "DELETE FROM schedules WHERE date=?1 AND person_id IN (?2,?3) AND cover_of IS NULL",
            params![date, person_id, other],
        )
        .map_err(s500)?;
        for (tid, sid, pos, pid) in &rows {
            let new_pid = if *pid == person_id { other } else { person_id };
            crate::scheduler::insert_schedule(conn, *tid, &date, *sid, *pos, new_pid, None)
                .map_err(s500)?;
        }
    }
    conn.execute(
        "UPDATE requests SET status='revoked', reviewed_by=?1, reviewed_at=?2, \
         review_note=TRIM(COALESCE(review_note,'') || ' [已撤销]') WHERE id=?3",
        params![actor, now(), id],
    )
    .map_err(s500)?;
    Ok(json!({ "ok": true, "status": "revoked" }))
}

pub fn cancel(conn: &Connection, id: i64, actor: &str) -> RRes {
    let n = conn
        .execute(
            "UPDATE requests SET status='cancelled', reviewed_by=?1, reviewed_at=?2 \
             WHERE id=?3 AND status='pending'",
            params![actor, now(), id],
        )
        .map_err(s500)?;
    if n == 0 {
        return Err(bad("只能撤销待审批的申请"));
    }
    Ok(json!({ "ok": true }))
}
