//! 月度报表（xlsx）：排班明细 / 统计 / 考勤。

use rusqlite::{params, Connection};
use rust_xlsxwriter::{Format, Workbook};
use std::collections::HashMap;

use crate::calendar;
use crate::scheduler as sc;

fn xl(e: impl std::fmt::Display) -> String {
    format!("生成月报失败: {e}")
}

fn month_range(year: i32, month: u32) -> (String, String) {
    let last = if month == 12 {
        31
    } else {
        chrono::NaiveDate::from_ymd_opt(year, month + 1, 1)
            .map(|d| (d - chrono::Duration::days(1)).day())
            .unwrap_or(31)
    };
    (
        format!("{:04}-{:02}-01", year, month),
        format!("{:04}-{:02}-{:02}", year, month, last),
    )
}

use chrono::Datelike;

pub fn monthly_xlsx(conn: &Connection, year: i32, month: u32) -> Result<Vec<u8>, String> {
    if !(1..=12).contains(&month) {
        return Err("月份应为 1~12".to_string());
    }
    let (y0, y1) = month_range(year, month);
    let kinds = sc::Kinds::load(conn);
    let cal = calendar::Resolver::load(conn, Some(&y0), Some(&y1));
    let tws = calendar::load_task_weights(conn);
    let wd = ["一", "二", "三", "四", "五", "六", "日"];

    let mut wb = Workbook::new();
    let head = Format::new().set_bold();

    // 1) 排班明细
    let ws = wb.add_worksheet();
    ws.set_name("排班明细").map_err(xl)?;
    for (c, t) in ["日期", "星期", "任务", "时段", "岗位", "姓名", "工号", "类型", "被顶人"]
        .iter()
        .enumerate()
    {
        ws.write_string_with_format(0, c as u16, *t, &head).map_err(xl)?;
    }
    let mut row = 1u32;
    {
        let mut st = conn
            .prepare(
                "SELECT sc.date, t.name, s.start, s.\"end\", po.name, p.name, COALESCE(p.code,''), \
                 sc.cover_of, COALESCE(pc.name,'') \
                 FROM schedules sc JOIN tasks t ON t.id=sc.task_id JOIN slots s ON s.id=sc.slot_id \
                 JOIN positions po ON po.id=sc.position_id JOIN persons p ON p.id=sc.person_id \
                 LEFT JOIN persons pc ON pc.id=sc.cover_of \
                 WHERE sc.date>=?1 AND sc.date<=?2 ORDER BY sc.date, t.id, s.start, po.id, sc.id",
            )
            .map_err(|e| e.to_string())?;
        let it = st
            .query_map(params![y0, y1], |r| {
                Ok((
                    r.get::<_, String>(0)?,
                    r.get::<_, String>(1)?,
                    r.get::<_, String>(2)?,
                    r.get::<_, String>(3)?,
                    r.get::<_, String>(4)?,
                    r.get::<_, String>(5)?,
                    r.get::<_, String>(6)?,
                    r.get::<_, Option<i64>>(7)?,
                    r.get::<_, String>(8)?,
                ))
            })
            .map_err(|e| e.to_string())?;
        for x in it {
            let (date, task, start, end, pos, name, code, cover, base) =
                x.map_err(|e| e.to_string())?;
            let w = chrono::NaiveDate::parse_from_str(&date, "%Y-%m-%d")
                .map(|d| wd[d.weekday().num_days_from_monday() as usize])
                .unwrap_or("");
            ws.write_string(row, 0, &date).map_err(xl)?;
            ws.write_string(row, 1, format!("周{}", w)).map_err(xl)?;
            ws.write_string(row, 2, &task).map_err(xl)?;
            ws.write_string(row, 3, format!("{}-{}", start, end)).map_err(xl)?;
            ws.write_string(row, 4, &pos).map_err(xl)?;
            ws.write_string(row, 5, &name).map_err(xl)?;
            ws.write_string(row, 6, &code).map_err(xl)?;
            ws.write_string(row, 7, if cover.is_some() { "顶班" } else { "正常" }).map_err(xl)?;
            ws.write_string(row, 8, &base).map_err(xl)?;
            row += 1;
        }
    }
    for (c, w) in [12.0, 6.0, 20.0, 14.0, 14.0, 10.0, 10.0, 8.0, 10.0].iter().enumerate() {
        ws.set_column_width(c as u16, *w).map_err(xl)?;
    }

    // 2) 统计
    #[derive(Default, Clone)]
    struct Agg {
        counts: HashMap<String, i64>,
        total: f64,
        wd: i64,
        we: i64,
        hol: i64,
    }
    let att: HashMap<(i64, String), String> = {
        let mut st = conn
            .prepare("SELECT person_id, date, kind FROM attendance WHERE date>=?1 AND date<=?2")
            .map_err(|e| e.to_string())?;
        let it = st
            .query_map(params![y0, y1], |r| {
                Ok(((r.get::<_, i64>(0)?, r.get::<_, String>(1)?), r.get::<_, String>(2)?))
            })
            .map_err(|e| e.to_string())?;
        it.flatten().collect()
    };
    let mut agg: HashMap<(i64, i64), Agg> = HashMap::new();
    let mut names: HashMap<(i64, i64), (String, String, String, String)> = HashMap::new();
    {
        let mut st = conn
            .prepare(
                "SELECT sc.task_id, t.name, sc.person_id, p.name, COALESCE(p.code,''), sc.date, \
                 s.start, s.\"end\" FROM schedules sc JOIN tasks t ON t.id=sc.task_id \
                 JOIN persons p ON p.id=sc.person_id JOIN slots s ON s.id=sc.slot_id \
                 WHERE sc.date>=?1 AND sc.date<=?2",
            )
            .map_err(|e| e.to_string())?;
        let it = st
            .query_map(params![y0, y1], |r| {
                Ok((
                    r.get::<_, i64>(0)?,
                    r.get::<_, String>(1)?,
                    r.get::<_, i64>(2)?,
                    r.get::<_, String>(3)?,
                    r.get::<_, String>(4)?,
                    r.get::<_, String>(5)?,
                    r.get::<_, String>(6)?,
                    r.get::<_, String>(7)?,
                ))
            })
            .map_err(|e| e.to_string())?;
        for x in it {
            let (tid, tname, pid, pname, code, date, start, end) = x.map_err(|e| e.to_string())?;
            let k = kinds
                .norm(att.get(&(pid, date.clone())).map(|s| s.as_str()))
                .to_string();
            let mult = cal.multiplier(tws.get(&tid), &date, &start, &end);
            let e = agg.entry((tid, pid)).or_insert_with(|| Agg {
                counts: kinds.iter().map(|x| (x.kind.clone(), 0i64)).collect(),
                total: 0.0,
                wd: 0,
                we: 0,
                hol: 0,
            });
            *e.counts.entry(k.clone()).or_insert(0) += 1;
            e.total += kinds.weight(Some(&k)) * mult;
            match cal.group(&date) {
                "weekend" => e.we += 1,
                "holiday" => e.hol += 1,
                _ => e.wd += 1,
            }
            names
                .entry((tid, pid))
                .or_insert((tname, pname, code, String::new()));
        }
    }
    let ws = wb.add_worksheet();
    ws.set_name("统计").map_err(xl)?;
    let mut headers: Vec<String> = vec!["排班表".into(), "姓名".into(), "工号".into()];
    headers.extend(kinds.iter().map(|k| k.label.clone()));
    headers.push("工作日".into());
    headers.push("周末".into());
    headers.push("节假日".into());
    headers.push("总班次".into());
    headers.push("总分数".into());
    for (c, t) in headers.iter().enumerate() {
        ws.write_string_with_format(0, c as u16, t, &head).map_err(xl)?;
    }
    let mut keys: Vec<(i64, i64)> = agg.keys().copied().collect();
    keys.sort();
    let mut row = 1u32;
    for key in keys {
        let a = agg.get(&key).cloned().unwrap_or_default();
        let (tname, pname, code, _) = names.get(&key).cloned().unwrap_or_default();
        ws.write_string(row, 0, &tname).map_err(xl)?;
        ws.write_string(row, 1, &pname).map_err(xl)?;
        ws.write_string(row, 2, &code).map_err(xl)?;
        let mut c = 3u16;
        for k in kinds.iter() {
            ws.write_number(row, c, *a.counts.get(&k.kind).unwrap_or(&0) as f64)
                .map_err(xl)?;
            c += 1;
        }
        ws.write_number(row, c, a.wd as f64).map_err(xl)?;
        ws.write_number(row, c + 1, a.we as f64).map_err(xl)?;
        ws.write_number(row, c + 2, a.hol as f64).map_err(xl)?;
        ws.write_number(row, c + 3, a.counts.values().sum::<i64>() as f64).map_err(xl)?;
        ws.write_number(row, c + 4, (a.total * 100.0).round() / 100.0).map_err(xl)?;
        row += 1;
    }
    ws.set_column_width(0, 22.0).map_err(xl)?;
    ws.set_column_width(1, 12.0).map_err(xl)?;
    ws.set_column_width(2, 12.0).map_err(xl)?;

    // 3) 考勤
    let ws = wb.add_worksheet();
    ws.set_name("考勤").map_err(xl)?;
    for (c, t) in ["日期", "姓名", "工号", "类型", "原因"]
        .iter()
        .enumerate()
    {
        ws.write_string_with_format(0, c as u16, *t, &head).map_err(xl)?;
    }
    let mut row = 1u32;
    {
        let mut st = conn
            .prepare(
                "SELECT a.date, p.name, COALESCE(p.code,''), a.kind, COALESCE(a.reason,'') \
                 FROM attendance a JOIN persons p ON p.id=a.person_id \
                 WHERE a.date>=?1 AND a.date<=?2 ORDER BY a.date, p.id",
            )
            .map_err(|e| e.to_string())?;
        let it = st
            .query_map(params![y0, y1], |r| {
                Ok((
                    r.get::<_, String>(0)?,
                    r.get::<_, String>(1)?,
                    r.get::<_, String>(2)?,
                    r.get::<_, String>(3)?,
                    r.get::<_, String>(4)?,
                ))
            })
            .map_err(|e| e.to_string())?;
        for x in it {
            let (date, name, code, kind, reason) = x.map_err(|e| e.to_string())?;
            ws.write_string(row, 0, &date).map_err(xl)?;
            ws.write_string(row, 1, &name).map_err(xl)?;
            ws.write_string(row, 2, &code).map_err(xl)?;
            ws.write_string(row, 3, kinds.label(Some(&kind))).map_err(xl)?;
            ws.write_string(row, 4, &reason).map_err(xl)?;
            row += 1;
        }
    }
    ws.set_column_width(0, 12.0).map_err(xl)?;
    ws.set_column_width(1, 10.0).map_err(xl)?;
    ws.set_column_width(2, 10.0).map_err(xl)?;
    ws.set_column_width(4, 30.0).map_err(xl)?;

    wb.save_to_buffer().map_err(xl)
}
