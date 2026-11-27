//! 排班约束：最小休息、最大连续、月班次/工时上限（生成 + 手工指派）。

use rusqlite::{params, Connection};
use serde_json::json;
use std::collections::{HashMap, HashSet};
use workday_core::handlers as h;
use workday_core::scheduler as sc;

fn mem() -> Connection {
    let c = Connection::open_in_memory().unwrap();
    workday_core::db::init_conn(&c).unwrap();
    workday_core::db::invalidate_all();
    c
}
fn set(c: &Connection, k: &str, v: &str) {
    workday_core::db::set_setting(c, k, v).unwrap();
}
fn roster(c: &Connection, n: usize) {
    c.execute("INSERT INTO rosters(id,name) VALUES(1,'R')", []).unwrap();
    for i in 1..=n {
        c.execute(
            "INSERT INTO persons(id,roster_id,name,code,perm_ids,status) VALUES(?1,1,?2,?3,'[]','active')",
            params![i as i64, format!("P{i}"), format!("C{i}")],
        )
        .unwrap();
    }
}
fn task(c: &Connection, slots: &[(&str, &str)]) -> Vec<(i64, i64)> {
    c.execute("INSERT INTO tasks(id,name,roster_id) VALUES(1,'T',1)", []).unwrap();
    let mut out = Vec::new();
    for (i, (st, en)) in slots.iter().enumerate() {
        c.execute(
            "INSERT INTO slots(id,task_id,idx,start,\"end\") VALUES(?1,1,?2,?3,?4)",
            params![(i + 1) as i64, i as i64, st, en],
        )
        .unwrap();
        c.execute(
            "INSERT INTO positions(id,slot_id,name,perm_id,perm_ids) VALUES(?1,?2,'岗',NULL,'[]')",
            params![(i + 1) as i64, (i + 1) as i64],
        )
        .unwrap();
        out.push(((i + 1) as i64, (i + 1) as i64));
    }
    out
}
fn rows(c: &Connection) -> Vec<(String, i64, i64, i64)> {
    let mut st = c
        .prepare("SELECT date, slot_id, position_id, person_id FROM schedules")
        .unwrap();
    st.query_map([], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?)))
        .unwrap()
        .flatten()
        .collect()
}
fn dates_of(c: &Connection, pid: i64) -> Vec<String> {
    let mut v: Vec<String> = rows(c)
        .into_iter()
        .filter(|r| r.3 == pid)
        .map(|r| r.0)
        .collect();
    v.sort();
    v
}

#[test]
fn min_rest_blocks_short_gaps() {
    let c = mem();
    set(&c, "min_rest_hours", "11");
    roster(&c, 6);
    task(&c, &[("00:00", "08:00"), ("16:00", "24:00")]);
    sc::generate_month(&c, 1, 2026, 12, None, false).unwrap();
    let rs = rows(&c);
    // 同一天两班间隔 8 小时 < 11，应被禁止
    let mut per_day: HashMap<(String, i64), HashSet<i64>> = HashMap::new();
    for r in &rs {
        per_day.entry((r.0.clone(), r.3)).or_default().insert(r.1);
    }
    assert!(per_day.values().all(|s| s.len() <= 1), "同人同日不应上 2 个班（休息不足）");
    // 前一天 16-24 与次日 00-08 间隔 0
    for w in 1..=30 {
        let d1 = format!("2026-12-{:02}", w);
        let d2 = format!("2026-12-{:02}", w + 1);
        let a: HashSet<i64> = rs.iter().filter(|r| r.0 == d1 && r.1 == 2).map(|r| r.3).collect();
        let b: HashSet<i64> = rs.iter().filter(|r| r.0 == d2 && r.1 == 1).map(|r| r.3).collect();
        assert!(a.is_disjoint(&b), "{} 16-24 与 {} 00-08 不应同一人", d1, d2);
    }
    println!("  最小休息: OK（{} 行）", rs.len());
}

#[test]
fn max_consecutive_days_limits_runs() {
    let c = mem();
    set(&c, "max_consecutive_days", "2");
    set(&c, "avoid_repeat_slot", "0");
    set(&c, "multi_shift", "0");
    roster(&c, 2);
    task(&c, &[("08:00", "16:00")]);
    sc::generate_month(&c, 1, 2026, 12, None, false).unwrap();
    for pid in 1..=2 {
        let ds = dates_of(&c, pid);
        let mut run = 1;
        for w in ds.windows(2) {
            let d0 = chrono::NaiveDate::parse_from_str(&w[0], "%Y-%m-%d").unwrap();
            let d1 = chrono::NaiveDate::parse_from_str(&w[1], "%Y-%m-%d").unwrap();
            if (d1 - d0).num_days() == 1 {
                run += 1;
                assert!(run <= 2, "人员{} 连续上班 {} 天超过上限", pid, run);
            } else {
                run = 1;
            }
        }
    }
    println!("  最大连续天数: OK");
}

#[test]
fn max_month_shifts_caps_each_person() {
    let c = mem();
    set(&c, "max_month_shifts", "5");
    set(&c, "avoid_repeat_slot", "0");
    roster(&c, 4);
    task(&c, &[("08:00", "16:00")]);
    sc::generate_month(&c, 1, 2026, 12, None, false).unwrap();
    let mut per: HashMap<i64, i64> = HashMap::new();
    for r in rows(&c) {
        *per.entry(r.3).or_insert(0) += 1;
    }
    assert!(per.values().all(|n| *n <= 5), "{:?}", per);
    assert!(per.values().sum::<i64>() <= 20);
    println!("  月班次上限: {:?}", per);
}

#[test]
fn max_month_hours_caps_hours() {
    let c = mem();
    set(&c, "max_month_hours", "16");
    set(&c, "avoid_repeat_slot", "0");
    roster(&c, 2);
    task(&c, &[("08:00", "16:00")]);
    sc::generate_month(&c, 1, 2026, 12, None, false).unwrap();
    let mut per: HashMap<i64, i64> = HashMap::new();
    for r in rows(&c) {
        *per.entry(r.3).or_insert(0) += 1;
    }
    assert!(per.values().all(|n| *n <= 2), "8h/班，16h 上限 = 最多 2 班: {:?}", per);
    println!("  月工时上限: {:?}", per);
}

#[test]
fn manual_assign_respects_rest_and_consecutive() {
    let c = mem();
    set(&c, "min_rest_hours", "11");
    set(&c, "max_consecutive_days", "2");
    set(&c, "avoid_repeat_slot", "0");
    roster(&c, 2);
    let ids = task(&c, &[("00:00", "08:00"), ("16:00", "24:00")]);
    // 12-01 16-24 已有 A
    c.execute(
        "INSERT INTO schedules(task_id,date,slot_id,position_id,person_id) VALUES(1,'2026-12-01',2,2,1)",
        [],
    )
    .unwrap();
    let e = h::assign(
        &c,
        1,
        &json!({"date":"2026-12-02","position_id":ids[0].1,"person_id":1}),
    )
    .unwrap_err();
    assert!(format!("{:?}", e).contains("休息时间不足"), "{:?}", e);
    // 12-02/12-03 已有 A，连续 2 天后 12-04 不应再排
    c.execute(
        "INSERT INTO schedules(task_id,date,slot_id,position_id,person_id) VALUES(1,'2026-12-02',1,1,1)",
        [],
    )
    .unwrap();
    c.execute(
        "INSERT INTO schedules(task_id,date,slot_id,position_id,person_id) VALUES(1,'2026-12-03',1,1,1)",
        [],
    )
    .unwrap();
    let e = h::assign(
        &c,
        1,
        &json!({"date":"2026-12-04","position_id":ids[0].1,"person_id":1}),
    )
    .unwrap_err();
    assert!(format!("{:?}", e).contains("连续上班"), "{:?}", e);
    println!("  手工指派约束: OK");
}
