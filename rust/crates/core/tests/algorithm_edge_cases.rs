//! 排班算法边界与规则组合测试（商业化前回归）。
//! `cargo test -p workday-core --test algorithm_edge_cases -- --nocapture`

use rusqlite::{params, Connection};
use std::collections::{HashMap, HashSet};
use workday_core::calendar::{self, Resolver};
use workday_core::scheduler as sc;

fn mem() -> Connection {
    let c = Connection::open_in_memory().unwrap();
    workday_core::db::init_conn(&c).unwrap();
    workday_core::db::invalidate_all();
    c
}

fn roster(c: &Connection, n: usize, perm_ids: &[i64]) -> i64 {
    c.execute("INSERT INTO rosters(id,name) VALUES(1,'R')", []).unwrap();
    let pj = serde_json::to_string(perm_ids).unwrap();
    for i in 1..=n {
        c.execute(
            "INSERT INTO persons(id,roster_id,name,code,perm_ids,status) VALUES(?1,1,?2,?3,?4,'active')",
            params![i as i64, format!("P{i}"), format!("C{i:03}"), pj],
        )
        .unwrap();
    }
    1
}

fn task(c: &Connection, tid: i64, slots: &[(&str, &str)], positions: usize) -> Vec<i64> {
    c.execute(
        "INSERT INTO tasks(id,name,roster_id) VALUES(?1,?2,1)",
        params![tid, format!("T{tid}")],
    )
    .unwrap();
    let mut ids = Vec::new();
    for (i, (st, en)) in slots.iter().enumerate() {
        c.execute(
            "INSERT INTO slots(task_id,idx,start,\"end\") VALUES(?1,?2,?3,?4)",
            params![tid, i as i64, st, en],
        )
        .unwrap();
        let sid = c.last_insert_rowid();
        ids.push(sid);
        for j in 0..positions {
            c.execute(
                "INSERT INTO positions(slot_id,name,perm_id,perm_ids,only_days) VALUES(?1,?2,NULL,'[]','')",
                params![sid, format!("岗{}", j + 1)],
            )
            .unwrap();
        }
    }
    ids
}

fn set(c: &Connection, k: &str, v: &str) {
    workday_core::db::set_setting(c, k, v).unwrap();
}

fn schedule_rows(c: &Connection) -> Vec<(String, i64, i64, i64)> {
    let mut st = c
        .prepare("SELECT date, slot_id, position_id, person_id FROM schedules ORDER BY date, slot_id")
        .unwrap();
    st.query_map([], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?)))
        .unwrap()
        .flatten()
        .collect()
}

#[test]
fn leap_year_and_month_counts() {
    let c = mem();
    roster(&c, 4, &[]);
    task(&c, 1, &[("08:00", "16:00")], 1);
    for (y, m, days) in [(2028, 2, 29), (2028, 1, 31), (2028, 12, 31), (2026, 2, 28)] {
        let v = sc::generate_month(&c, 1, y, m, None, false).unwrap();
        assert_eq!(v["days"], days, "{}-{} 天数", y, m);
        let n: i64 = c
            .query_row(
                "SELECT COUNT(*) FROM schedules WHERE date LIKE ?1",
                params![format!("{:04}-{:02}-%", y, m)],
                |r| r.get(0),
            )
            .unwrap();
        assert_eq!(n, days as i64, "{}-{} 排班行数", y, m);
    }
    println!("  闰年/月边界: OK");
}

#[test]
fn makeup_saturday_is_workday() {
    let c = mem();
    roster(&c, 6, &[]);
    task(&c, 1, &[("08:00", "16:00")], 1);
    c.execute("UPDATE tasks SET staffing_mode='workdays' WHERE id=1", []).unwrap();
    calendar::seed_bundled(&c).unwrap();
    sc::generate_month(&c, 1, 2026, 10, None, false).unwrap();
    let dates: HashSet<String> = schedule_rows(&c).into_iter().map(|r| r.0).collect();
    assert!(dates.contains("2026-10-10"), "调休上班日应排班");
    assert!(!dates.contains("2026-10-17"), "普通周六应停排");
    assert!(!dates.contains("2026-10-01"), "国庆应停排");
    println!("  调休上班: OK");
}

#[test]
fn multi_shift_setting_across_tasks() {
    // 两个任务时段不重叠；multi_shift=0 时同一人一天只能上一班
    for (multi, expect_factor) in [("0", 1usize), ("1", 2usize)] {
        let c = mem();
        set(&c, "multi_shift", multi);
        set(&c, "avoid_repeat_slot", "0");
        roster(&c, 1, &[]);
        task(&c, 1, &[("00:00", "08:00")], 1);
        task(&c, 2, &[("08:00", "16:00")], 1);
        for tid in [1i64, 2] {
            sc::generate_month(&c, tid, 2026, 12, None, false).unwrap();
        }
        let n = schedule_rows(&c).len();
        let mut st = c.prepare("SELECT task_id, COUNT(*) FROM schedules GROUP BY task_id").unwrap();
        let per: Vec<(i64,i64)> = st.query_map([], |r| Ok((r.get(0)?, r.get(1)?))).unwrap().flatten().collect();
        println!("  multi_shift={} rows={} per_task={:?}", multi, n, per);
        assert_eq!(n, 31 * expect_factor, "multi_shift={} 总班次", multi);
    }
}

#[test]
fn avoid_repeat_alternates_when_enabled() {
    let c = mem();
    set(&c, "avoid_repeat_slot", "1");
    roster(&c, 2, &[]);
    task(&c, 1, &[("08:00", "16:00")], 1);
    sc::generate_month(&c, 1, 2026, 12, None, false).unwrap();
    let rows = schedule_rows(&c);
    assert_eq!(rows.len(), 31);
    for w in rows.windows(2) {
        assert_ne!(w[0].3, w[1].3, "开启轮动时不应连续两天同一人上同一班");
    }
    println!("  不连续同班次: OK");
}

#[test]
fn permissions_filter_candidates() {
    let c = mem();
    let perm: i64 = c
        .query_row("SELECT id FROM permissions WHERE name='消防'", [], |r| r.get(0))
        .unwrap();
    roster(&c, 6, &[]);
    task(&c, 1, &[("08:00", "16:00")], 1);
    // 仅 1、2 有该权限
    let pj = format!("[{}]", perm);
    c.execute(
        "UPDATE persons SET perm_ids=?1 WHERE id IN (1,2)",
        params![pj],
    )
    .unwrap();
    let pid: i64 = c
        .query_row("SELECT id FROM positions LIMIT 1", [], |r| r.get(0))
        .unwrap();
    c.execute(
        "UPDATE positions SET perm_id=?1, perm_ids=?2 WHERE id=?3",
        params![perm, pj, pid],
    )
    .unwrap();
    let v = sc::generate_month(&c, 1, 2026, 12, None, false).unwrap();
    assert!(v["warnings"].as_array().unwrap().is_empty(), "2 人应足够 1 个岗位");
    let persons: HashSet<i64> = schedule_rows(&c).into_iter().map(|r| r.3).collect();
    assert!(persons.iter().all(|p| *p == 1 || *p == 2), "只应排有权限的人");
    println!("  权限过滤: OK ({:?})", persons);
}

#[test]
fn special_period_later_overrides() {
    let c = mem();
    roster(&c, 6, &[]);
    task(&c, 1, &[("08:00", "16:00")], 1);
    c.execute("UPDATE tasks SET staffing_mode='all_days' WHERE id=1", []).unwrap();
    // 整月全天排；12-05/06 后设置改为仅工作日（覆盖）
    c.execute("INSERT INTO staffing_periods(task_id,start_date,end_date,staffing_mode,note) VALUES(1,'2026-12-01','2026-12-31','all_days','A')", []).unwrap();
    c.execute("INSERT INTO staffing_periods(task_id,start_date,end_date,staffing_mode,note) VALUES(1,'2026-12-05','2026-12-06','workdays','B')", []).unwrap();
    sc::generate_month(&c, 1, 2026, 12, None, false).unwrap();
    let dates: HashSet<String> = schedule_rows(&c).into_iter().map(|r| r.0).collect();
    assert!(!dates.contains("2026-12-05"), "后设置的时段应覆盖前者");
    assert!(!dates.contains("2026-12-06"));
    assert!(dates.contains("2026-12-07"));
    println!("  特殊时段覆盖优先级: OK");
}

#[test]
fn regenerate_is_reproducible() {
    let c = mem();
    roster(&c, 12, &[]);
    task(&c, 1, &[("00:00", "08:00"), ("08:00", "16:00"), ("16:00", "24:00")], 1);
    c.execute("UPDATE tasks SET rotation_mode='shift_cycle', rotation_work=2, rotation_rest=2, rotation_groups=4, rotation_anchor='2026-01-01' WHERE id=1", []).unwrap();
    sc::generate_month(&c, 1, 2026, 12, None, false).unwrap();
    let a = schedule_rows(&c);
    sc::generate_month(&c, 1, 2026, 12, None, false).unwrap();
    let b = schedule_rows(&c);
    assert_eq!(a, b, "同一数据下重复生成应完全一致");
    println!("  重复生成一致: {} 行", a.len());
}

#[test]
fn day_type_weight_changes_scores() {
    let c = mem();
    set(&c, "weight_by_daytype", "1");
    set(&c, "holiday_weight", "2.0");
    roster(&c, 4, &[]);
    task(&c, 1, &[("08:00", "16:00")], 1);
    calendar::seed_bundled(&c).unwrap();
    sc::generate_month(&c, 1, 2026, 10, None, false).unwrap();
    let kinds = sc::Kinds::load(&c);
    let on: f64 = sc::range_scores(&c, &kinds, "2026-01-01", "2026-12-31")
        .unwrap()
        .values()
        .map(|v| v.1)
        .sum();
    set(&c, "weight_by_daytype", "0");
    let off: f64 = sc::range_scores(&c, &kinds, "2026-01-01", "2026-12-31")
        .unwrap()
        .values()
        .map(|v| v.1)
        .sum();
    assert!(on > off, "开启日期加权后总分应更高: on={} off={}", on, off);
    println!("  日期加权: on={:.1} off={:.1}", on, off);
}

#[test]
fn disabled_person_not_scheduled() {
    let c = mem();
    roster(&c, 3, &[]);
    task(&c, 1, &[("08:00", "16:00")], 1);
    c.execute("UPDATE persons SET status='disabled' WHERE id=3", []).unwrap();
    sc::generate_month(&c, 1, 2026, 12, None, false).unwrap();
    let n = schedule_rows(&c).iter().filter(|r| r.3 == 3).count();
    assert_eq!(n, 0, "停用人员不应被自动排班");
    println!("  停用人员排除: OK");
}

#[test]
fn insufficient_positions_warns_and_fills_possible() {
    let c = mem();
    set(&c, "multi_shift", "0");
    set(&c, "avoid_repeat_slot", "0");
    roster(&c, 1, &[]);
    task(&c, 1, &[("08:00", "16:00")], 3);
    let v = sc::generate_month(&c, 1, 2026, 12, None, false).unwrap();
    let rows = schedule_rows(&c);
    println!("  insufficient rows={} warnings={}", rows.len(), v["warnings"].as_array().unwrap().len());
    assert_eq!(rows.len(), 31, "1 人每天只能补 1 个岗位");
    assert_eq!(v["warnings"].as_array().unwrap().len(), 50, "警告应被截断为 50");
    println!("  岗位不足: 31 行 + 50 条警告");
}

#[test]
fn rotation_with_single_person_does_not_panic() {
    let c = mem();
    roster(&c, 1, &[]);
    task(&c, 1, &[("00:00", "08:00"), ("08:00", "16:00"), ("16:00", "24:00")], 1);
    c.execute("UPDATE tasks SET rotation_mode='shift_cycle', rotation_work=2, rotation_rest=2, rotation_groups=4, rotation_anchor='2026-01-01' WHERE id=1", []).unwrap();
    let v = sc::generate_month(&c, 1, 2026, 12, None, false).unwrap();
    assert!(v["warnings"].as_array().unwrap().len() > 0);
    println!("  单人四班三运转: 警告 {} 条，未崩溃", v["warnings"].as_array().unwrap().len());
}
