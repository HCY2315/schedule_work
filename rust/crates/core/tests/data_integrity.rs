//! 数据完整性与自检/修复/导出测试。
//! `cargo test -p workday-core --test data_integrity -- --nocapture`

use rusqlite::{params, Connection};
use serde_json::Value;
use workday_core::handlers as h;

fn mem() -> Connection {
    let c = Connection::open_in_memory().unwrap();
    workday_core::db::init_conn(&c).unwrap();
    workday_core::db::invalidate_all();
    c
}

fn base(c: &Connection) -> (i64, i64, i64) {
    c.execute("INSERT INTO rosters(id,name) VALUES(1,'R')", []).unwrap();
    for i in 1..=2 {
        c.execute(
            "INSERT INTO persons(id,roster_id,name,code,perm_ids,status) VALUES(?1,1,?2,?3,'[]','active')",
            params![i as i64, format!("P{i}"), format!("C{i}")],
        )
        .unwrap();
    }
    c.execute("INSERT INTO tasks(id,name,roster_id) VALUES(1,'T',1)", []).unwrap();
    c.execute(
        "INSERT INTO slots(id,task_id,idx,start,\"end\") VALUES(1,1,0,'00:00','08:00')",
        [],
    )
    .unwrap();
    c.execute(
        "INSERT INTO positions(id,slot_id,name,perm_id,perm_ids) VALUES(1,1,'岗',NULL,'[]')",
        [],
    )
    .unwrap();
    (1, 1, 1)
}

fn check_count(v: &Value, name_part: &str) -> i64 {
    v["checks"]
        .as_array()
        .unwrap()
        .iter()
        .find(|c| c["name"].as_str().unwrap_or("").contains(name_part))
        .map(|c| c["count"].as_i64().unwrap_or(-1))
        .unwrap_or_else(|| panic!("未找到检查项: {}", name_part))
}

#[test]
fn selfcheck_clean_db_is_ok() {
    let c = mem();
    base(&c);
    c.execute(
        "INSERT INTO schedules(task_id,date,slot_id,position_id,person_id) VALUES(1,'2026-01-01',1,1,1)",
        [],
    )
    .unwrap();
    let v = h::selfcheck(&c).unwrap();
    assert_eq!(v["issues"], 0, "{}", v);
    assert_eq!(v["ok"], true);
    println!("  干净库自检: ok");
}

#[test]
fn selfcheck_detects_corruption() {
    let c = mem();
    base(&c);
    // 孤立引用
    c.execute(
        "INSERT INTO schedules(task_id,date,slot_id,position_id,person_id) VALUES(999,'2026-01-01',999,999,999)",
        [],
    )
    .unwrap();
    // 非法考勤类型
    c.execute(
        "INSERT INTO attendance(person_id,date,kind) VALUES(1,'2026-01-02','zzz')",
        [],
    )
    .unwrap();
    // 悬空顶班
    c.execute(
        "INSERT INTO schedules(task_id,date,slot_id,position_id,person_id,cover_of) VALUES(1,'2026-01-03',1,1,1,999)",
        [],
    )
    .unwrap();
    // 同一岗位同日多条底班
    c.execute(
        "INSERT INTO schedules(task_id,date,slot_id,position_id,person_id) VALUES(1,'2026-01-04',1,1,1)",
        [],
    )
    .unwrap();
    c.execute(
        "INSERT INTO schedules(task_id,date,slot_id,position_id,person_id) VALUES(1,'2026-01-04',1,1,2)",
        [],
    )
    .unwrap();
    // 同人同日重叠：加一个 04:00-12:00 的时段与岗位
    c.execute(
        "INSERT INTO slots(id,task_id,idx,start,\"end\") VALUES(2,1,1,'04:00','12:00')",
        [],
    )
    .unwrap();
    c.execute(
        "INSERT INTO positions(id,slot_id,name,perm_id,perm_ids) VALUES(2,2,'岗2',NULL,'[]')",
        [],
    )
    .unwrap();
    c.execute(
        "INSERT INTO schedules(task_id,date,slot_id,position_id,person_id) VALUES(1,'2026-01-05',1,1,1)",
        [],
    )
    .unwrap();
    c.execute(
        "INSERT INTO schedules(task_id,date,slot_id,position_id,person_id) VALUES(1,'2026-01-05',2,2,1)",
        [],
    )
    .unwrap();

    let v = h::selfcheck(&c).unwrap();
    assert_eq!(v["ok"], false);
    assert!(check_count(&v, "孤立引用") >= 1);
    assert!(check_count(&v, "非法考勤类型") >= 1);
    assert!(check_count(&v, "悬空顶班") >= 1);
    assert!(check_count(&v, "同一岗位同日多条底班") >= 1);
    assert!(check_count(&v, "同人同日时间重叠") >= 1);
    println!(
        "  检出问题: 孤立{} 非法考勤{} 悬空{} 多条底班{} 重叠{}",
        check_count(&v, "孤立引用"),
        check_count(&v, "非法考勤类型"),
        check_count(&v, "悬空顶班"),
        check_count(&v, "同一岗位同日多条底班"),
        check_count(&v, "同人同日时间重叠")
    );
}

#[test]
fn repair_promotes_or_removes_orphan_covers() {
    let c = mem();
    base(&c);
    // 场景A：无底班 -> 升为底班
    c.execute(
        "INSERT INTO schedules(id,task_id,date,slot_id,position_id,person_id,cover_of) VALUES(1,1,'2026-02-01',1,1,1,999)",
        [],
    )
    .unwrap();
    let r = h::repair_covers(&c).unwrap();
    assert_eq!(r["promoted"], 1, "{:?}", r);
    let cover: Option<i64> = c
        .query_row("SELECT cover_of FROM schedules WHERE id=1", [], |x| x.get(0))
        .unwrap();
    assert!(cover.is_none(), "应升为底班");

    // 场景B：同岗位已有底班 -> 删除悬空顶班
    c.execute(
        "INSERT INTO schedules(id,task_id,date,slot_id,position_id,person_id) VALUES(2,1,'2026-02-02',1,1,2)",
        [],
    )
    .unwrap();
    c.execute(
        "INSERT INTO schedules(id,task_id,date,slot_id,position_id,person_id,cover_of) VALUES(3,1,'2026-02-02',1,1,1,999)",
        [],
    )
    .unwrap();
    let r = h::repair_covers(&c).unwrap();
    assert_eq!(r["removed"], 1, "{:?}", r);
    let n: i64 = c
        .query_row("SELECT COUNT(*) FROM schedules WHERE id=3", [], |x| x.get(0))
        .unwrap();
    assert_eq!(n, 0);
    println!("  悬空顶班修复: 升底/删除 均正确");
}

#[test]
fn delete_task_cascades_related_rows() {
    let c = mem();
    base(&c);
    c.execute(
        "INSERT INTO schedules(task_id,date,slot_id,position_id,person_id) VALUES(1,'2026-03-01',1,1,1)",
        [],
    )
    .unwrap();
    c.execute(
        "INSERT INTO staffing_periods(task_id,start_date,end_date,staffing_mode,note) VALUES(1,'2026-03-01','2026-03-02','all_days','x')",
        [],
    )
    .unwrap();
    h::delete_task(&c, 1).unwrap();
    for (table, col) in [
        ("tasks", "id"),
        ("slots", "task_id"),
        ("positions", "slot_id"),
        ("schedules", "task_id"),
        ("staffing_periods", "task_id"),
    ] {
        let n: i64 = match table {
            "positions" => c
                .query_row("SELECT COUNT(*) FROM positions", [], |x| x.get(0))
                .unwrap(),
            _ => c
                .query_row(
                    &format!("SELECT COUNT(*) FROM {} WHERE {}=1", table, col),
                    [],
                    |x| x.get(0),
                )
                .unwrap(),
        };
        assert_eq!(n, 0, "{} 未级联清理", table);
    }
    println!("  删除任务级联清理: OK");
}

#[test]
fn export_contains_all_tables_without_secret() {
    let c = mem();
    base(&c);
    workday_core::db::set_setting(&c, "admin_token", "topsecret").unwrap();
    c.execute(
        "INSERT INTO schedules(task_id,date,slot_id,position_id,person_id) VALUES(1,'2026-04-01',1,1,1)",
        [],
    )
    .unwrap();
    let bytes = workday_core::export::full_json(&c).unwrap();
    let v: Value = serde_json::from_slice(&bytes).unwrap();
    for t in [
        "permissions",
        "persons",
        "tasks",
        "slots",
        "positions",
        "schedules",
        "attendance",
        "settings",
        "calendar_days",
    ] {
        assert!(v["tables"].get(t).is_some(), "缺少表 {}", t);
    }
    let leaked = v["tables"]["settings"]
        .as_array()
        .unwrap()
        .iter()
        .any(|r| r["key"].as_str() == Some("admin_token"));
    assert!(!leaked, "导出不应包含管理员口令");
    assert_eq!(v["tables"]["schedules"].as_array().unwrap().len(), 1);
    println!("  全量导出: 表齐全、无口令、{} 字节", bytes.len());
}
