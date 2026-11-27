//! 排班算法场景矩阵：覆盖停排、轮转、四班三运转、固定班别、加强岗、特殊时段、
//! 人手不足、请假、权限与加权公平性。运行：
//! `cargo test -p workday-core --test scenario_matrix -- --nocapture`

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

fn add_roster(c: &Connection, n: usize, perm_ids: Option<&[i64]>) -> i64 {
    c.execute("INSERT INTO rosters(id,name) VALUES(1,'R')", []).unwrap();
    let pj = serde_json::to_string(&perm_ids.unwrap_or(&[])).unwrap();
    for i in 1..=n {
        c.execute(
            "INSERT INTO persons(id,roster_id,name,code,perm_ids,status) VALUES(?1,1,?2,?3,?4,'active')",
            params![i as i64, format!("P{i}"), format!("C{i:03}"), pj],
        )
        .unwrap();
    }
    1
}

fn add_task(c: &Connection, slots: &[(&str, &str)], positions_per_slot: usize) -> (i64, Vec<i64>) {
    c.execute("INSERT INTO tasks(id,name,roster_id) VALUES(1,'T',1)", []).unwrap();
    let mut slot_ids = Vec::new();
    for (i, (st, en)) in slots.iter().enumerate() {
        c.execute(
            "INSERT INTO slots(task_id,idx,start,\"end\") VALUES(1,?1,?2,?3)",
            params![i as i64, st, en],
        )
        .unwrap();
        let sid = c.last_insert_rowid();
        slot_ids.push(sid);
        for j in 0..positions_per_slot {
            c.execute(
                "INSERT INTO positions(slot_id,name,perm_id,perm_ids,only_days) VALUES(?1,?2,NULL,'[]','')",
                params![sid, format!("岗{}", j + 1)],
            )
            .unwrap();
        }
    }
    (1, slot_ids)
}

fn configure(c: &Connection, staffing: &str, rotation: &str, work: i64, rest: i64, groups: i64) {
    c.execute(
        "UPDATE tasks SET staffing_mode=?1, rotation_mode=?2, rotation_work=?3, rotation_rest=?4, rotation_groups=?5, rotation_anchor='2026-01-01' WHERE id=1",
        params![staffing, rotation, work, rest, groups],
    )
    .unwrap();
}

#[derive(Clone, Debug)]
struct Row {
    date: String,
    slot_id: i64,
    position_id: i64,
    person_id: i64,
}

fn rows(c: &Connection) -> Vec<Row> {
    let mut st = c
        .prepare("SELECT date, slot_id, position_id, person_id FROM schedules ORDER BY date, slot_id")
        .unwrap();
    st.query_map([], |r| {
        Ok(Row {
            date: r.get(0)?,
            slot_id: r.get(1)?,
            position_id: r.get(2)?,
            person_id: r.get(3)?,
        })
    })
    .unwrap()
    .flatten()
    .collect()
}

fn gen(c: &Connection, year: i32, month: u32) -> serde_json::Value {
    sc::generate_month(c, 1, year, month, None, false).unwrap()
}

fn assert_no_overlap_same_person(c: &Connection) {
    // 同一人同一天不能在同一时段出现两次（position 不重复）
    let mut st = c
        .prepare("SELECT date, slot_id, person_id, COUNT(*) FROM schedules GROUP BY date, slot_id, person_id HAVING COUNT(*)>1")
        .unwrap();
    let bad: Vec<(String, i64, i64, i64)> = st
        .query_map([], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?)))
        .unwrap()
        .flatten()
        .collect();
    assert!(bad.is_empty(), "同一人同一时段重复: {:?}", bad);
}

#[test]
fn staffing_modes_skip_correct_days() {
    println!("\n== 停排模式矩阵 ==");
    for (mode, rot) in [
        ("all_days", "none"),
        ("workdays", "none"),
        ("off_holiday", "none"),
        ("workdays", "cycle"),
    ] {
        let c = mem();
        add_roster(&c, 12, None);
        add_task(&c, &[("00:00", "08:00"), ("08:00", "16:00"), ("16:00", "24:00")], 1);
        configure(&c, mode, rot, 1, 2, 4);
        let v = gen(&c, 2026, 10);
        let scheduled_days: HashSet<String> = rows(&c).into_iter().map(|r| r.date).collect();
        let cal = Resolver::load(&c, Some("2026-10-01"), Some("2026-10-31"));
        let task = sc::load_task(&c, 1).unwrap().unwrap();
        for day in 1..=31 {
            let d = format!("2026-10-{:02}", day);
            let expect_skip = task.skip_reason(&cal, &d).is_some();
            if expect_skip {
                assert!(!scheduled_days.contains(&d), "{} 应停排但有排班", d);
            }
        }
        let skipped = v["skipped_count"].as_i64().unwrap();
        println!(
            "  {:<11} 轮转={:<6} 排班日={:>2} 停排={:>2} 行数={}",
            mode,
            rot,
            v["days"].as_i64().unwrap(),
            skipped,
            rows(&c).len()
        );
        assert!(rows(&c).len() > 0);
        assert_no_overlap_same_person(&c);
    }
}

#[test]
fn shift_cycle_covers_every_slot_and_follows_rotation() {
    println!("\n== 四班三运转 ==");
    let c = mem();
    add_roster(&c, 12, None);
    let (_tid, slot_ids) = add_task(
        &c,
        &[("00:00", "08:00"), ("08:00", "16:00"), ("16:00", "24:00")],
        1,
    );
    configure(&c, "all_days", "shift_cycle", 2, 2, 4);
    let v = sc::generate_month(&c, 1, 2026, 12, None, false).unwrap();
    println!(
        "  avoid_repeat={} warnings={}",
        workday_core::db::avoid_repeat_slot_enabled(&c),
        v["warnings"].as_array().map(|a| a.len()).unwrap_or(0)
    );
    let task = sc::load_task(&c, 1).unwrap().unwrap();
    let roster = sc::load_roster(&c, 1, true).unwrap();
    let idx: HashMap<i64, i64> = roster.iter().enumerate().map(|(i, p)| (p.id, i as i64)).collect();
    let rs = rows(&c);
    // 每天 3 个时段各 1 人
    let mut per_day: HashMap<String, HashSet<i64>> = HashMap::new();
    for r in &rs {
        per_day.entry(r.date.clone()).or_default().insert(r.slot_id);
    }
    for (d, slots) in &per_day {
        assert_eq!(slots.len(), 3, "{} 应覆盖 3 个时段，实际 {:?}", d, slots);
    }
    // 每个人的时段必须符合 rotation_state
    for r in &rs {
        let states = task.rotation_state_with_len(&r.date, *idx.get(&r.person_id).unwrap(), roster.len() as i64, &slot_ids);
        match states {
            sc::RotState::Only(sid) => assert_eq!(
                sid, r.slot_id,
                "{} 人员{} 应按轮转在时段{}，实际{}",
                r.date, r.person_id, sid, r.slot_id
            ),
            other => panic!("{} 人员{} 轮转状态异常: {:?}", r.date, r.person_id, other),
        }
    }
    // 检查是否存在「同一人连续两天同一时段」（四班三运转每班连续 2 天，应存在）
    let mut per_person: HashMap<i64, Vec<(String, i64)>> = HashMap::new();
    for r in &rs {
        per_person.entry(r.person_id).or_default().push((r.date.clone(), r.slot_id));
    }
    let mut consec = 0;
    for list in per_person.values_mut() {
        list.sort();
        for w in list.windows(2) {
            let d0 = chrono::NaiveDate::parse_from_str(&w[0].0, "%Y-%m-%d").unwrap();
            let d1 = chrono::NaiveDate::parse_from_str(&w[1].0, "%Y-%m-%d").unwrap();
            if (d1 - d0).num_days() == 1 && w[0].1 == w[1].1 {
                consec += 1;
            }
        }
    }
    println!("  排班 {} 行，连续同班次人日 {} 对", rs.len(), consec);
    assert!(consec > 0, "四班三运转应存在连续两天同班次");
}

#[test]
fn fixed_shift_keeps_person_on_same_slot() {
    println!("\n== 固定班别 ==");
    let c = mem();
    add_roster(&c, 9, None);
    let (_tid, slot_ids) = add_task(
        &c,
        &[("00:00", "08:00"), ("08:00", "16:00"), ("16:00", "24:00")],
        1,
    );
    configure(&c, "all_days", "fixed_shift", 1, 0, 4);
    sc::generate_month(&c, 1, 2026, 12, None, false).unwrap();
    let roster = sc::load_roster(&c, 1, true).unwrap();
    let mut person_slot: HashMap<i64, HashSet<i64>> = HashMap::new();
    for r in rows(&c) {
        person_slot.entry(r.person_id).or_default().insert(r.slot_id);
    }
    for (pid, slots) in &person_slot {
        assert_eq!(slots.len(), 1, "人员{} 固定班别却出现多个时段 {:?}", pid, slots);
        let i = roster.iter().position(|p| p.id == *pid).unwrap() as i64;
        assert_eq!(*slots.iter().next().unwrap(), slot_ids[(i % 3) as usize]);
    }
    println!("  人员固定时段数: {}", person_slot.len());
}

#[test]
fn holiday_only_position_and_special_period() {
    println!("\n== 加强岗 / 特殊时段 ==");
    let c = mem();
    add_roster(&c, 12, None);
    let (_tid, slot_ids) = add_task(
        &c,
        &[("00:00", "08:00"), ("08:00", "16:00"), ("16:00", "24:00")],
        1,
    );
    // 加强岗：仅节假日
    c.execute(
        "INSERT INTO positions(slot_id,name,perm_id,perm_ids,only_days) VALUES(?1,'加强岗',NULL,'[]','holiday')",
        params![slot_ids[0]],
    )
    .unwrap();
    let boost_id = c.last_insert_rowid();
    // 特殊时段：2026-12-05/06 周末改为全年无休
    // 加强岗需要“节假日也排班”的任务
    configure(&c, "all_days", "none", 1, 2, 4);
    calendar::seed_bundled(&c).unwrap();
    sc::generate_month(&c, 1, 2026, 10, None, false).unwrap();
    let boost_days: Vec<String> = rows(&c)
        .into_iter()
        .filter(|r| r.position_id == boost_id)
        .map(|r| r.date)
        .collect();
    assert!(!boost_days.is_empty(), "节假日应有加强岗");
    assert!(boost_days.iter().all(|d| d.starts_with("2026-10-")));
    assert!(boost_days.iter().any(|d| d == "2026-10-01"), "国庆应有加强岗");
    assert!(!boost_days.iter().any(|d| d == "2026-10-08"), "普通日不应有加强岗");

    // 特殊时段：把任务改回“仅工作日”，但 12-05/06 周末强制排班
    configure(&c, "workdays", "none", 1, 2, 4);
    c.execute(
        "INSERT INTO staffing_periods(task_id,start_date,end_date,staffing_mode,note) VALUES(1,'2026-12-05','2026-12-06','all_days','旺季')",
        [],
    )
    .unwrap();
    sc::generate_month(&c, 1, 2026, 12, None, false).unwrap();
    let dec: Vec<String> = rows(&c).into_iter().map(|r| r.date).collect();
    for d in ["2026-12-05", "2026-12-06"] {
        assert!(dec.iter().any(|x| x == d), "特殊时段 {} 应排班", d);
    }
    println!("  加强岗 {} 天；特殊时段已覆盖", boost_days.len());
}

#[test]
fn insufficient_people_reports_warnings_without_duplicates() {
    println!("\n== 人手不足 ==");
    let c = mem();
    workday_core::db::set_setting(&c, "multi_shift", "0").unwrap();
    add_roster(&c, 1, None);
    add_task(&c, &[("00:00", "08:00"), ("08:00", "16:00"), ("16:00", "24:00")], 1);
    configure(&c, "all_days", "none", 1, 2, 4);
    let v = gen(&c, 2026, 12);
    let warnings = v["warnings"].as_array().unwrap().len();
    assert!(warnings > 0, "人手不足应产生警告");
    let rs = rows(&c);
    // 每人每天最多 1 个班
    let mut per: HashMap<(String, i64), i64> = HashMap::new();
    for r in &rs {
        *per.entry((r.date.clone(), r.person_id)).or_insert(0) += 1;
    }
    assert!(per.values().all(|n| *n == 1), "单班模式下同一人同一天只应有 1 班");
    println!("  警告 {} 条，排班 {} 行", warnings, rs.len());
}

#[test]
fn absence_excludes_person() {
    println!("\n== 请假排除 ==");
    let c = mem();
    add_roster(&c, 6, None);
    add_task(&c, &[("00:00", "08:00"), ("08:00", "16:00"), ("16:00", "24:00")], 1);
    configure(&c, "all_days", "none", 1, 2, 4);
    for d in 1..=31 {
        c.execute(
            "INSERT INTO attendance(person_id,date,kind) VALUES(1,?1,'a')",
            params![format!("2026-12-{:02}", d)],
        )
        .unwrap();
    }
    sc::generate_month(&c, 1, 2026, 12, None, false).unwrap();
    let n = rows(&c).iter().filter(|r| r.person_id == 1).count();
    assert_eq!(n, 0, "请假人员不应被排班");
    println!("  请假人员排班行数: {}", n);
}

#[test]
fn weighted_fairness_spreads_holiday_load() {
    println!("\n== 加权公平 ==");
    let c = mem();
    workday_core::db::set_setting(&c, "weight_by_daytype", "1").unwrap();
    workday_core::db::set_setting(&c, "weekend_weight", "1.5").unwrap();
    workday_core::db::set_setting(&c, "holiday_weight", "2.0").unwrap();
    add_roster(&c, 4, None);
    add_task(&c, &[("00:00", "08:00")], 1);
    configure(&c, "all_days", "none", 1, 2, 4);
    calendar::seed_bundled(&c).unwrap();
    for m in [10u32, 11, 12] {
        sc::generate_month(&c, 1, 2026, m, None, false).unwrap();
    }
    let kinds = sc::Kinds::load(&c);
    let scores = sc::range_scores(&c, &kinds, "2026-01-01", "2026-12-31").unwrap();
    let totals: Vec<f64> = (1..=4).map(|p| sc::person_total(&scores, p)).collect();
    let max = totals.iter().cloned().fold(f64::MIN, f64::max);
    let min = totals.iter().cloned().fold(f64::MAX, f64::min);
    println!("  加权总分: {:?}  极差 {:.2}", totals, max - min);
    assert!(max - min <= 4.0, "加权负担差异过大: {:?}", totals);
}
