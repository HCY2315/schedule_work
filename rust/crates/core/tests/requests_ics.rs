//! 申请审批、ICS、月报。

use rusqlite::{params, Connection};
use serde_json::json;
use workday_core::{ics, report, requests};

fn mem() -> Connection {
    let c = Connection::open_in_memory().unwrap();
    workday_core::db::init_conn(&c).unwrap();
    workday_core::db::invalidate_all();
    c
}
fn base(c: &Connection) {
    c.execute("INSERT INTO rosters(id,name) VALUES(1,'R')", []).unwrap();
    for i in 1..=2 {
        c.execute(
            "INSERT INTO persons(id,roster_id,name,code,perm_ids,status) VALUES(?1,1,?2,?3,'[]','active')",
            params![i as i64, format!("P{i}"), format!("C{i}")],
        )
        .unwrap();
    }
    c.execute("INSERT INTO tasks(id,name,roster_id) VALUES(1,'T',1)", []).unwrap();
    for (i, (st, en)) in [("00:00", "08:00"), ("08:00", "16:00")].iter().enumerate() {
        let sid = (i + 1) as i64;
        c.execute(
            "INSERT INTO slots(id,task_id,idx,start,\"end\") VALUES(?1,1,?2,?3,?4)",
            params![sid, i as i64, st, en],
        )
        .unwrap();
        c.execute(
            "INSERT INTO positions(id,slot_id,name,perm_id,perm_ids) VALUES(?1,?2,'岗',NULL,'[]')",
            params![sid, sid],
        )
        .unwrap();
    }
}

#[test]
fn leave_flow_writes_attendance_and_cover_list() {
    let c = mem();
    base(&c);
    c.execute(
        "INSERT INTO schedules(task_id,date,slot_id,position_id,person_id) VALUES(1,'2026-12-01',1,1,1)",
        [],
    )
    .unwrap();
    let r = requests::create(
        &c,
        &json!({"kind":"leave","person_id":1,"date":"2026-12-01","att_kind":"a","reason":"有事"}),
        "sched",
    )
    .unwrap();
    let id = r["id"].as_i64().unwrap();
    let out = requests::review(&c, id, true, "同意", "admin").unwrap();
    assert_eq!(out["status"], "approved");
    let need = out["needs_cover"].as_array().unwrap();
    assert_eq!(need.len(), 1);
    assert_eq!(need[0]["date"], "2026-12-01");
    assert!(need[0]["candidates"].as_array().map(|a| a.iter().any(|x| x["person_id"] == 2)).unwrap_or(false));
    let (kind, reason): (String, String) = c
        .query_row(
            "SELECT kind, reason FROM attendance WHERE person_id=1 AND date='2026-12-01'",
            [],
            |r| Ok((r.get(0)?, r.get(1)?)),
        )
        .unwrap();
    assert_eq!((kind.as_str(), reason.as_str()), ("a", "有事"));
    // 重复审批被拒绝
    assert!(requests::review(&c, id, true, "", "admin").is_err());
    println!("  请假审批: OK");
}

#[test]
fn swap_flow_swaps_schedules() {
    let c = mem();
    base(&c);
    c.execute(
        "INSERT INTO schedules(task_id,date,slot_id,position_id,person_id) VALUES(1,'2026-12-02',1,1,1)",
        [],
    )
    .unwrap();
    c.execute(
        "INSERT INTO schedules(task_id,date,slot_id,position_id,person_id) VALUES(1,'2026-12-02',2,2,2)",
        [],
    )
    .unwrap();
    let r = requests::create(
        &c,
        &json!({"kind":"swap","person_id":1,"target_person_id":2,"date":"2026-12-02"}),
        "sched",
    )
    .unwrap();
    let out = requests::review(&c, r["id"].as_i64().unwrap(), true, "", "admin").unwrap();
    assert_eq!(out["status"], "approved");
    let rows: Vec<(i64, i64)> = c
        .prepare("SELECT person_id, position_id FROM schedules WHERE date='2026-12-02' ORDER BY position_id")
        .unwrap()
        .query_map([], |r| Ok((r.get(0)?, r.get(1)?)))
        .unwrap()
        .flatten()
        .collect();
    assert_eq!(rows, vec![(2, 1), (1, 2)], "换班后人员应对调");
    // 同一人换自己
    assert!(requests::create(
        &c,
        &json!({"kind":"swap","person_id":1,"target_person_id":1,"date":"2026-12-03"}),
        "sched"
    )
    .is_err());
    println!("  换班审批: OK");
}

#[test]
fn revoke_leave_and_swap_rolls_back() {
    let c = mem();
    base(&c);
    c.execute(
        "INSERT INTO schedules(task_id,date,slot_id,position_id,person_id) VALUES(1,'2026-12-05',1,1,1)",
        [],
    )
    .unwrap();
    let r = requests::create(
        &c,
        &json!({"kind":"leave","person_id":1,"date":"2026-12-05","att_kind":"a"}),
        "sched",
    )
    .unwrap();
    let id = r["id"].as_i64().unwrap();
    requests::review(&c, id, true, "", "admin").unwrap();
    let rv = requests::revoke(&c, id, "admin").unwrap();
    assert_eq!(rv["status"], "revoked");
    let n: i64 = c
        .query_row("SELECT COUNT(*) FROM attendance WHERE person_id=1 AND date='2026-12-05'", [], |r| r.get(0))
        .unwrap();
    assert_eq!(n, 0, "撤销请假应删除考勤");

    c.execute(
        "INSERT INTO schedules(task_id,date,slot_id,position_id,person_id) VALUES(1,'2026-12-06',1,1,1)",
        [],
    )
    .unwrap();
    c.execute(
        "INSERT INTO schedules(task_id,date,slot_id,position_id,person_id) VALUES(1,'2026-12-06',2,2,2)",
        [],
    )
    .unwrap();
    let r2 = requests::create(
        &c,
        &json!({"kind":"swap","person_id":1,"target_person_id":2,"date":"2026-12-06"}),
        "sched",
    )
    .unwrap();
    let id2 = r2["id"].as_i64().unwrap();
    requests::review(&c, id2, true, "", "admin").unwrap();
    let rv2 = requests::revoke(&c, id2, "admin").unwrap();
    assert_eq!(rv2["status"], "revoked");
    let rows: Vec<(i64, i64)> = c
        .prepare("SELECT person_id, position_id FROM schedules WHERE date='2026-12-06' ORDER BY position_id")
        .unwrap()
        .query_map([], |r| Ok((r.get(0)?, r.get(1)?)))
        .unwrap()
        .flatten()
        .collect();
    assert_eq!(rows, vec![(1, 1), (2, 2)], "撤销换班应换回");
    println!("  撤销审批回滚: OK");
}

#[test]
fn revoke_blocked_by_cover_and_swap_rejects_absent() {
    let c = mem();
    base(&c);
    c.execute(
        "INSERT INTO schedules(task_id,date,slot_id,position_id,person_id) VALUES(1,'2026-12-07',1,1,1)",
        [],
    )
    .unwrap();
    let r = requests::create(
        &c,
        &json!({"kind":"leave","person_id":1,"date":"2026-12-07","att_kind":"a"}),
        "sched",
    )
    .unwrap();
    let id = r["id"].as_i64().unwrap();
    requests::review(&c, id, true, "", "admin").unwrap();
    workday_core::scheduler::apply_cover(&c, 1, "2026-12-07", 1, 2).unwrap();
    assert!(requests::revoke(&c, id, "admin").is_err(), "已有顶班时应拒绝撤销");

    c.execute(
        "INSERT INTO attendance(person_id,date,kind) VALUES(2,'2026-12-08','a')",
        [],
    )
    .unwrap();
    let r2 = requests::create(
        &c,
        &json!({"kind":"swap","person_id":1,"target_person_id":2,"date":"2026-12-08"}),
        "sched",
    )
    .unwrap();
    assert!(
        requests::review(&c, r2["id"].as_i64().unwrap(), true, "", "admin").is_err(),
        "对方当天不在岗时不应自动换班"
    );
    println!("  撤销保护/换班不在岗校验: OK");
}

#[test]
fn cancel_and_reject() {
    let c = mem();
    base(&c);
    let r = requests::create(
        &c,
        &json!({"kind":"leave","person_id":1,"date":"2026-12-04","att_kind":"b"}),
        "sched",
    )
    .unwrap();
    let id = r["id"].as_i64().unwrap();
    requests::cancel(&c, id, "sched").unwrap();
    let st: String = c
        .query_row("SELECT status FROM requests WHERE id=?1", params![id], |r| r.get(0))
        .unwrap();
    assert_eq!(st, "cancelled");
    assert!(requests::cancel(&c, id, "sched").is_err());
    let r2 = requests::create(
        &c,
        &json!({"kind":"leave","person_id":2,"date":"2026-12-04"}),
        "sched",
    )
    .unwrap();
    let out = requests::review(&c, r2["id"].as_i64().unwrap(), false, "不批", "admin").unwrap();
    assert_eq!(out["status"], "rejected");
    let n: i64 = c
        .query_row("SELECT COUNT(*) FROM attendance WHERE person_id=2", [], |r| r.get(0))
        .unwrap();
    assert_eq!(n, 0, "拒绝不应写考勤");
    println!("  撤销/拒绝: OK");
}

#[test]
fn ics_and_report() {
    let c = mem();
    base(&c);
    c.execute(
        "INSERT INTO schedules(task_id,date,slot_id,position_id,person_id) VALUES(1,'2026-12-05',1,1,1)",
        [],
    )
    .unwrap();
    let t = ics::task_ics(&c, 1, "2026-12-01", "2026-12-31").unwrap();
    assert!(t.contains("BEGIN:VCALENDAR") && t.contains("BEGIN:VEVENT"));
    assert!(t.contains("DTSTART:20261205T000000"), "{}", &t[..200.min(t.len())]);
    assert!(t.contains("SUMMARY:"));
    let p = ics::person_ics(&c, 1, "2026-12-01", "2026-12-31").unwrap();
    assert!(p.contains("BEGIN:VEVENT"));
    let p2 = ics::person_ics(&c, 2, "2026-12-01", "2026-12-31").unwrap();
    assert!(!p2.contains("BEGIN:VEVENT"), "人员2 无排班不应有事件");
    let x = report::monthly_xlsx(&c, 2026, 12).unwrap();
    assert!(x.len() > 5000 && x.starts_with(b"PK"), "xlsx 结构异常 {}", x.len());
    println!("  ICS/月报: OK（ICS {}B，月报 {}B）", t.len(), x.len());
}
