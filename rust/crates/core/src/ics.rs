//! iCalendar（ICS）订阅：任务排班 / 个人排班。

use chrono::{Datelike, NaiveDate};
use rusqlite::{params, Connection};
use std::collections::HashMap;

fn parse(d: &str) -> Option<NaiveDate> {
    NaiveDate::parse_from_str(d, "%Y-%m-%d").ok()
}

fn ics_dt(date: &str, hhmm: &str) -> String {
    let d = match parse(date) {
        Some(x) => x,
        None => return String::new(),
    };
    if hhmm.trim() == "24:00" {
        let n = d + chrono::Duration::days(1);
        return format!("{}T000000", n.format("%Y%m%d"));
    }
    let t = crate::scheduler::tomin(hhmm);
    format!(
        "{}T{:02}{:02}00",
        d.format("%Y%m%d"),
        (t / 60).rem_euclid(24),
        t % 60
    )
}

fn esc(s: &str) -> String {
    s.replace('\\', "\\\\")
        .replace(';', "\\;")
        .replace(',', "\\,")
        .replace('\n', "\\n")
}

struct Ev {
    date: String,
    start: String,
    end: String,
    slot_id: i64,
    position_id: i64,
    person_id: i64,
    person: String,
    task_id: i64,
    task: String,
    position: String,
    covered: bool,
    base_name: String,
}

fn load_events(
    conn: &Connection,
    from: &str,
    to: &str,
    task_id: Option<i64>,
) -> Result<Vec<Ev>, String> {
    let mut sql = String::from(
        "SELECT sc.date, s.start, s.\"end\", sc.slot_id, sc.position_id, sc.person_id, pe.name, \
         sc.task_id, t.name, po.name, sc.cover_of, COALESCE(pc.name,'') \
         FROM schedules sc JOIN tasks t ON t.id=sc.task_id JOIN slots s ON s.id=sc.slot_id \
         JOIN positions po ON po.id=sc.position_id JOIN persons pe ON pe.id=sc.person_id \
         LEFT JOIN persons pc ON pc.id=sc.cover_of \
         WHERE sc.date>=?1 AND sc.date<=?2",
    );
    if task_id.is_some() {
        sql.push_str(" AND sc.task_id=?3");
    }
    sql.push_str(" ORDER BY sc.date, s.start, po.id, sc.id");
    let mut st = conn.prepare(&sql).map_err(|e| e.to_string())?;
    let rows: Vec<(String, String, String, i64, i64, i64, String, i64, String, String, Option<i64>, String)> =
        if let Some(t) = task_id {
            st.query_map(params![from, to, t], map_row)
                .map_err(|e| e.to_string())?
                .flatten()
                .collect()
        } else {
            st.query_map(params![from, to], map_row)
                .map_err(|e| e.to_string())?
                .flatten()
                .collect()
        };
    // 每个（日期,岗位）取底班 + 最后一个顶班
    let mut cells: HashMap<(String, i64), (Option<usize>, Vec<usize>)> = HashMap::new();
    let mut out: Vec<Ev> = Vec::new();
    for (date, start, end, sid, pos, pid, pname, tid, tname, posname, cover, covname) in rows {
        let idx = out.len();
        out.push(Ev {
            date: date.clone(),
            start,
            end,
            slot_id: sid,
            position_id: pos,
            person_id: pid,
            person: pname,
            task_id: tid,
            task: tname,
            position: posname,
            covered: cover.is_some(),
            base_name: covname,
        });
        let e = cells.entry((date, pos)).or_insert((None, Vec::new()));
        if cover.is_none() {
            e.0 = Some(idx);
        } else {
            e.1.push(idx);
        }
    }
    let mut effective = Vec::new();
    for (_, (base, covers)) in cells {
        if let Some(b) = base {
            let pick = covers.last().copied().unwrap_or(b);
            let mut ev = out[pick].clone_shallow();
            ev.covered = !covers.is_empty();
            ev.base_name = out[b].person.clone();
            effective.push(ev);
        }
    }
    effective.sort_by(|a, b| (&a.date, &a.start, a.position_id).cmp(&(&b.date, &b.start, a.position_id)));
    Ok(effective)
}

impl Ev {
    fn clone_shallow(&self) -> Ev {
        Ev {
            date: self.date.clone(),
            start: self.start.clone(),
            end: self.end.clone(),
            slot_id: self.slot_id,
            position_id: self.position_id,
            person_id: self.person_id,
            person: self.person.clone(),
            task_id: self.task_id,
            task: self.task.clone(),
            position: self.position.clone(),
            covered: self.covered,
            base_name: self.base_name.clone(),
        }
    }
}

fn map_row(
    r: &rusqlite::Row,
) -> rusqlite::Result<(String, String, String, i64, i64, i64, String, i64, String, String, Option<i64>, String)> {
    Ok((
        r.get(0)?,
        r.get(1)?,
        r.get(2)?,
        r.get(3)?,
        r.get(4)?,
        r.get(5)?,
        r.get(6)?,
        r.get(7)?,
        r.get(8)?,
        r.get(9)?,
        r.get(10)?,
        r.get(11)?,
    ))
}

fn build(cal_name: &str, mut events: Vec<Ev>, person: Option<i64>) -> String {
    if let Some(pid) = person {
        events.retain(|e| e.person_id == pid);
    }
    let stamp = chrono::Utc::now().format("%Y%m%dT%H%M%SZ").to_string();
    let mut s = String::new();
    s.push_str("BEGIN:VCALENDAR\r\nVERSION:2.0\r\nPRODID:-//Workday//Schedule//CN\r\nCALSCALE:GREGORIAN\r\n");
    s.push_str(&format!("X-WR-CALNAME:{}\r\n", esc(cal_name)));
    for e in events {
        let mut summary = format!("值班：{} {}", e.position, e.person);
        if e.covered {
            summary = format!("值班（代{}）：{} {}", e.base_name, e.position, e.person);
        }
        let desc = format!("{} {}-{}", e.task, e.start, e.end);
        s.push_str("BEGIN:VEVENT\r\n");
        s.push_str(&format!(
            "UID:task-{}-{}-{}-{}@workday\r\n",
            e.task_id, e.date, e.position_id, e.slot_id
        ));
        s.push_str(&format!("DTSTAMP:{}\r\n", stamp));
        s.push_str(&format!("DTSTART:{}\r\n", ics_dt(&e.date, &e.start)));
        s.push_str(&format!("DTEND:{}\r\n", ics_dt(&e.date, &e.end)));
        s.push_str(&format!("SUMMARY:{}\r\n", esc(&summary)));
        s.push_str(&format!("DESCRIPTION:{}\r\n", esc(&desc)));
        s.push_str("END:VEVENT\r\n");
    }
    s.push_str("END:VCALENDAR\r\n");
    s
}

pub fn task_ics(conn: &Connection, task_id: i64, from: &str, to: &str) -> Result<String, String> {
    let name: String = conn
        .query_row("SELECT name FROM tasks WHERE id=?1", params![task_id], |r| r.get(0))
        .map_err(|_| "任务不存在".to_string())?;
    let events = load_events(conn, from, to, Some(task_id))?;
    Ok(build(&name, events, None))
}

pub fn person_ics(conn: &Connection, person_id: i64, from: &str, to: &str) -> Result<String, String> {
    let name: String = conn
        .query_row("SELECT name FROM persons WHERE id=?1", params![person_id], |r| r.get(0))
        .map_err(|_| "人员不存在".to_string())?;
    let events = load_events(conn, from, to, None)?;
    Ok(build(&format!("{} 的排班", name), events, Some(person_id)))
}

pub fn default_range() -> (String, String) {
    let d = crate::clock::now().date_naive();
    let from = d.with_day(1).unwrap();
    let to = from + chrono::Duration::days(120);
    (
        from.format("%Y-%m-%d").to_string(),
        to.format("%Y-%m-%d").to_string(),
    )
}
