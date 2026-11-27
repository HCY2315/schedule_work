use crate::db::AttKind;
use chrono::{Datelike, Duration, NaiveDate};
use rusqlite::{params, Connection};
use serde_json::{json, Value};
use std::collections::{HashMap, HashSet};

#[derive(Clone, Debug)]
pub struct Person {
    pub id: i64,
    pub roster_id: i64,
    pub name: String,
    pub code: String,
    pub phone: String,
    pub category_id: Option<i64>,
    pub perm_ids: Vec<i64>,
    pub preferred_perm_id: Option<i64>,
    pub remark: String,
    pub status: String,
    pub deleted_at: Option<String>,
}

#[derive(Clone, Debug)]
pub struct Position {
    pub id: i64,
    pub slot_id: i64,
    pub name: String,
    pub perm_id: Option<i64>,
    pub perm_ids: Vec<i64>,
    pub only_days: String,
}

#[derive(Clone, Debug)]
pub struct Slot {
    pub id: i64,
    pub task_id: i64,
    pub idx: i64,
    pub start: String,
    pub end: String,
    pub positions: Vec<Position>,
}

#[derive(Clone, Debug)]
pub struct Task {
    pub id: i64,
    pub name: String,
    pub roster_id: i64,
    pub staffing_mode: String,
    pub skip_weekend: bool,
    pub skip_holiday: bool,
    pub weight_mode: String,
    pub weekend_weight: Option<f64>,
    pub holiday_weight: Option<f64>,
    pub night_weight: Option<f64>,
    pub rotation_mode: String,
    pub rotation_work: i64,
    pub rotation_rest: i64,
    pub rotation_anchor: String,
    pub rotation_groups: i64,
    pub slots: Vec<Slot>,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum RotState {
    Any,
    Rest,
    Only(i64),
}

impl Task {
    pub fn tw(&self) -> crate::calendar::TaskWeights {
        crate::calendar::TaskWeights {
            mode: self.weight_mode.clone(),
            weekend_weight: self.weekend_weight,
            holiday_weight: self.holiday_weight,
            night_weight: self.night_weight,
        }
    }
}

impl Task {
    /// 若该日按此排班表的覆盖策略应停排，返回原因。
    pub fn skip_reason(&self, cal: &crate::calendar::Resolver, date: &str) -> Option<&'static str> {
        Self::skip_reason_with(
            &self.staffing_mode,
            self.skip_weekend,
            self.skip_holiday,
            cal,
            date,
        )
    }

    /// 指定覆盖模式下的停排判断（供“特殊时段”覆盖使用）。
    pub fn skip_reason_with(
        mode: &str,
        skip_weekend: bool,
        skip_holiday: bool,
        cal: &crate::calendar::Resolver,
        date: &str,
    ) -> Option<&'static str> {
        use crate::calendar::{K_HOLIDAY, K_WEEKEND};
        let kind = cal.info(date).kind;
        match mode {
            "workdays" => {
                if kind == K_WEEKEND {
                    Some("周末")
                } else if kind == K_HOLIDAY {
                    Some("节假日")
                } else {
                    None
                }
            }
            "off_holiday" => {
                if kind == K_HOLIDAY {
                    Some("节假日")
                } else {
                    None
                }
            }
            "custom" => {
                if skip_weekend && kind == K_WEEKEND {
                    Some("周末")
                } else if skip_holiday && kind == K_HOLIDAY {
                    Some("节假日")
                } else {
                    None
                }
            }
            _ => None,
        }
    }

    /// 轮转（上 X 休 Y）：按人员序号错峰，休息日不参与自动排班。
    pub fn rotation_ok(&self, date: &str, idx: i64) -> bool {
        if self.rotation_mode != "cycle" {
            return true;
        }
        let work = self.rotation_work.clamp(1, 60);
        let rest = self.rotation_rest.clamp(0, 60);
        let cycle = (work + rest).max(1);
        let anchor = NaiveDate::parse_from_str(self.rotation_anchor.trim(), "%Y-%m-%d")
            .unwrap_or_else(|_| NaiveDate::from_ymd_opt(2026, 1, 1).unwrap());
        let d = match NaiveDate::parse_from_str(date, "%Y-%m-%d") {
            Ok(x) => x,
            Err(_) => return true,
        };
        let phase = ((d - anchor).num_days() + idx).rem_euclid(cycle);
        phase < work
    }

    fn anchor_date(&self) -> NaiveDate {
        NaiveDate::parse_from_str(self.rotation_anchor.trim(), "%Y-%m-%d")
            .unwrap_or_else(|_| NaiveDate::from_ymd_opt(2026, 1, 1).unwrap())
    }

    /// 轮转状态：休息 / 任意班次 / 只能上某个班次（固定班别、班次轮换）。
    pub fn rotation_state(&self, date: &str, idx: i64, slot_ids: &[i64]) -> RotState {
        self.rotation_state_with_len(date, idx, i64::MAX / 2, slot_ids)
    }

    /// 带名单人数的轮转状态：班次轮换/固定班别会按“组内第几人”指定到具体人员，
    /// 保证同一人在一个班次块内连续上班（四班三运转）。
    pub fn rotation_state_with_len(
        &self,
        date: &str,
        idx: i64,
        roster_len: i64,
        slot_ids: &[i64],
    ) -> RotState {
        let n = slot_ids.len() as i64;
        if n == 0 {
            return RotState::Any;
        }
        let d = match NaiveDate::parse_from_str(date, "%Y-%m-%d") {
            Ok(x) => x,
            Err(_) => return RotState::Any,
        };
        let group_size = |group: i64, g: i64| -> i64 {
            if roster_len <= group {
                return 1;
            }
            ((roster_len - 1 - group).max(0) / g) + 1
        };
        let days = (d - self.anchor_date()).num_days();
        match self.rotation_mode.as_str() {
            "fixed_shift" => {
                let g = n.max(1);
                let group = idx.rem_euclid(g);
                let ordinal = idx.div_euclid(g);
                let gs = group_size(group, g).max(1);
                if ordinal.rem_euclid(gs) == days.rem_euclid(gs) {
                    RotState::Only(slot_ids[group as usize])
                } else {
                    RotState::Rest
                }
            }
            "shift_cycle" => {
                let x = self.rotation_work.clamp(1, 30);
                let y = self.rotation_rest.clamp(0, 30);
                let g = self.rotation_groups.clamp(1, 20);
                let cycle = x * n + y;
                let offset = (cycle / g).max(1);
                let group = idx.rem_euclid(g);
                let phase = (days + group * offset).rem_euclid(cycle);
                if phase >= x * n {
                    RotState::Rest
                } else {
                    let slot = slot_ids[((phase / x).rem_euclid(n)) as usize];
                    // 同一班次块内指定同一个人，避免被“不连续同班次”打散
                    let block = (days + group * offset).div_euclid(x);
                    let gs = group_size(group, g).max(1);
                    if idx.div_euclid(g).rem_euclid(gs) == block.rem_euclid(gs) {
                        RotState::Only(slot)
                    } else {
                        RotState::Rest
                    }
                }
            }
            "cycle" => {
                if self.rotation_ok(date, idx) {
                    RotState::Any
                } else {
                    RotState::Rest
                }
            }
            _ => RotState::Any,
        }
    }
}

pub fn loads_ids(raw: &str) -> Vec<i64> {
    serde_json::from_str::<Vec<i64>>(raw).unwrap_or_default()
}

pub fn dumps_ids(ids: &[i64]) -> String {
    serde_json::to_string(ids).unwrap_or_else(|_| "[]".into())
}

#[derive(Clone)]
pub struct Kinds(Vec<AttKind>);

impl Kinds {
    pub fn load(conn: &Connection) -> Self {
        Kinds(crate::db::att_kinds(conn).unwrap_or_default())
    }
    pub fn norm<'a>(&'a self, kind: Option<&'a str>) -> &'a str {
        match kind {
            Some(k) if self.0.iter().any(|x| x.kind == k) => k,
            _ => "normal",
        }
    }
    pub fn weight(&self, kind: Option<&str>) -> f64 {
        let n = self.norm(kind);
        self.0.iter().find(|x| x.kind == n).map(|x| x.weight).unwrap_or(0.0)
    }
    pub fn label(&self, kind: Option<&str>) -> String {
        let n = self.norm(kind);
        self.0
            .iter()
            .find(|x| x.kind == n)
            .map(|x| x.label.clone())
            .unwrap_or_else(|| n.to_string())
    }
    pub fn absent(&self, kind: Option<&str>) -> bool {
        let n = self.norm(kind);
        self.0.iter().find(|x| x.kind == n).map(|x| x.unavailable).unwrap_or(false)
    }
    pub fn iter(&self) -> impl Iterator<Item = &AttKind> {
        self.0.iter()
    }
}

pub fn tomin(hhmm: &str) -> i64 {
    let t = hhmm.trim();
    if t == "24:00" {
        return 24 * 60;
    }
    let mut it = t.split(':');
    let h = it.next().and_then(|x| x.trim().parse::<i64>().ok()).unwrap_or(0);
    let m = it.next().and_then(|x| x.trim().parse::<i64>().ok()).unwrap_or(0);
    h * 60 + m
}

pub fn slot_range(s: &Slot) -> (i64, i64) {
    let a = tomin(&s.start);
    let mut b = tomin(&s.end);
    if b <= a {
        b = a + 1;
    }
    (a, b)
}

pub fn overlaps(r1: (&str, &str), r2: (&str, &str)) -> bool {
    let (a1, mut b1) = (tomin(r1.0), tomin(r1.1));
    let (a2, mut b2) = (tomin(r2.0), tomin(r2.1));
    if b1 <= a1 {
        b1 = a1 + 1;
    }
    if b2 <= a2 {
        b2 = a2 + 1;
    }
    a1 < b2 && a2 < b1
}

#[derive(Clone, Debug)]
pub struct Interval {
    pub start: String,
    pub end: String,
    pub task_id: i64,
    pub position_id: i64,
}

pub fn busy_intervals(
    conn: &Connection,
    person_id: i64,
    date: &str,
    exclude: Option<(i64, i64)>,
) -> rusqlite::Result<Vec<Interval>> {
    let mut st = conn.prepare(
        "SELECT s.start, s.\"end\", sc.task_id, sc.position_id FROM schedules sc \
         JOIN slots s ON s.id = sc.slot_id WHERE sc.person_id=?1 AND sc.date=?2",
    )?;
    let rows = st.query_map(params![person_id, date], |r| {
        Ok(Interval {
            start: r.get(0)?,
            end: r.get(1)?,
            task_id: r.get(2)?,
            position_id: r.get(3)?,
        })
    })?;
    let mut out = Vec::new();
    for r in rows {
        let iv = r?;
        if let Some((t, p)) = exclude {
            if iv.task_id == t && iv.position_id == p {
                continue;
            }
        }
        out.push(iv);
    }
    Ok(out)
}

pub type DayBusy = HashMap<i64, Vec<Interval>>;

pub fn load_day_busy(conn: &Connection, date: &str) -> rusqlite::Result<DayBusy> {
    let mut st = conn.prepare(
        "SELECT sc.person_id, sc.task_id, sc.position_id, s.start, s.\"end\" \
         FROM schedules sc JOIN slots s ON s.id = sc.slot_id WHERE sc.date=?1 ORDER BY sc.id",
    )?;
    let rows = st.query_map(params![date], |r| {
        Ok((
            r.get::<_, i64>(0)?,
            Interval {
                start: r.get(3)?,
                end: r.get(4)?,
                task_id: r.get(1)?,
                position_id: r.get(2)?,
            },
        ))
    })?;
    let mut out: DayBusy = HashMap::new();
    for r in rows {
        let (pid, iv) = r?;
        out.entry(pid).or_default().push(iv);
    }
    Ok(out)
}

pub fn has_conflict(
    intervals: &[Interval],
    start: &str,
    end: &str,
    exclude: Option<(i64, i64)>,
    multi: bool,
) -> bool {
    for b in intervals {
        if let Some((t, p)) = exclude {
            if b.task_id == t && b.position_id == p {
                continue;
            }
        }
        if !multi {
            return true;
        }
        if overlaps((start, end), (&b.start, &b.end)) {
            return true;
        }
    }
    false
}

pub fn attendance_kind(
    conn: &Connection,
    person_id: i64,
    date: &str,
) -> rusqlite::Result<Option<String>> {
    let mut st = conn.prepare("SELECT kind FROM attendance WHERE person_id=?1 AND date=?2")?;
    let mut rows = st.query(params![person_id, date])?;
    Ok(match rows.next()? {
        Some(r) => Some(r.get::<_, String>(0)?),
        None => None,
    })
}

pub type ScoreMap = HashMap<i64, (HashMap<String, i64>, f64)>;

pub fn range_scores(
    conn: &Connection,
    kinds: &Kinds,
    start: &str,
    end: &str,
) -> rusqlite::Result<ScoreMap> {
    let mut att: HashMap<(i64, String), String> = HashMap::new();
    {
        let mut st = conn
            .prepare("SELECT person_id, date, kind FROM attendance WHERE date>=?1 AND date<=?2")?;
        let rows = st.query_map(params![start, end], |r| {
            Ok(((r.get::<_, i64>(0)?, r.get::<_, String>(1)?), r.get::<_, String>(2)?))
        })?;
        for r in rows {
            let (k, v) = r?;
            att.insert(k, v);
        }
    }
    let cal = crate::calendar::Resolver::load(conn, Some(start), Some(end));
    let tws = crate::calendar::load_task_weights(conn);
    let mut out: ScoreMap = HashMap::new();
    let mut st = conn.prepare(
        "SELECT sc.person_id, sc.date, sc.task_id, s.start, s.\"end\" \
         FROM schedules sc JOIN slots s ON s.id=sc.slot_id \
         WHERE sc.date>=?1 AND sc.date<=?2 ORDER BY sc.date",
    )?;
    let rows = st.query_map(params![start, end], |r| {
        Ok((
            r.get::<_, i64>(0)?,
            r.get::<_, String>(1)?,
            r.get::<_, i64>(2)?,
            r.get::<_, String>(3)?,
            r.get::<_, String>(4)?,
        ))
    })?;
    for r in rows {
        let (pid, date, tid, st_, en) = r?;
        let raw = att.get(&(pid, date.clone())).map(|s| s.as_str());
        let k = kinds.norm(raw).to_string();
        let mult = cal.multiplier(tws.get(&tid), &date, &st_, &en);
        let entry = out.entry(pid).or_insert_with(|| {
            (
                kinds.iter().map(|x| (x.kind.clone(), 0i64)).collect::<HashMap<_, _>>(),
                0.0,
            )
        });
        *entry.0.entry(k.clone()).or_insert(0) += 1;
        entry.1 += kinds.weight(Some(&k)) * mult;
    }
    Ok(out)
}

pub fn months_back(date_str: &str, months: i64) -> String {
    let d = match NaiveDate::parse_from_str(date_str, "%Y-%m-%d") {
        Ok(d) => d,
        Err(_) => return date_str.to_string(),
    };
    let mut y = d.year() as i64;
    let mut m = d.month() as i64 - months;
    while m <= 0 {
        m += 12;
        y -= 1;
    }
    let mk = |day: u32| NaiveDate::from_ymd_opt(y as i32, m as u32, day);
    mk(d.day())
        .or_else(|| mk(28))
        .map(|x| x.format("%Y-%m-%d").to_string())
        .unwrap_or_else(|| date_str.to_string())
}

pub fn cover_scores(
    conn: &Connection,
    kinds: &Kinds,
    date: &str,
) -> rusqlite::Result<(ScoreMap, i64)> {
    let months = crate::db::cover_window_months(conn);
    if months > 0 {
        return Ok((
            range_scores(conn, kinds, &months_back(date, months), date)?,
            months,
        ));
    }
    let y = crate::clock::now().year();
    Ok((
        range_scores(conn, kinds, &format!("{:04}-01-01", y), &format!("{:04}-12-31", y))?,
        0,
    ))
}

pub fn person_total(scores: &ScoreMap, pid: i64) -> f64 {
    scores.get(&pid).map(|x| x.1).unwrap_or(0.0)
}

pub fn perm_ok(person: &Person, position: &Position) -> bool {
    let need: Vec<i64> = if !position.perm_ids.is_empty() {
        position.perm_ids.clone()
    } else {
        position.perm_id.into_iter().collect()
    };
    if need.is_empty() {
        return true;
    }
    let have: HashSet<i64> = person.perm_ids.iter().copied().collect();
    need.iter().all(|x| have.contains(x))
}

pub fn yesterday_slots(
    conn: &Connection,
    task_id: i64,
    date: &str,
) -> rusqlite::Result<HashMap<i64, i64>> {
    let yd = match NaiveDate::parse_from_str(date, "%Y-%m-%d") {
        Ok(d) => (d - Duration::days(1)).format("%Y-%m-%d").to_string(),
        Err(_) => return Ok(HashMap::new()),
    };
    let mut st =
        conn.prepare("SELECT person_id, slot_id FROM schedules WHERE task_id=?1 AND date=?2")?;
    let rows = st.query_map(params![task_id, yd], |r| {
        Ok((r.get::<_, i64>(0)?, r.get::<_, i64>(1)?))
    })?;
    let mut out = HashMap::new();
    for r in rows {
        let (p, s) = r?;
        out.insert(p, s);
    }
    Ok(out)
}

pub fn load_person(conn: &Connection, pid: i64) -> rusqlite::Result<Option<Person>> {
    let mut st = conn.prepare(
        "SELECT id, roster_id, name, code, phone, category_id, perm_ids, preferred_perm_id, \
         remark, status, deleted_at FROM persons WHERE id=?1",
    )?;
    let mut rows = st.query(params![pid])?;
    Ok(match rows.next()? {
        Some(r) => Some(row_to_person(r)?),
        None => None,
    })
}

fn row_to_person(r: &rusqlite::Row) -> rusqlite::Result<Person> {
    Ok(Person {
        id: r.get(0)?,
        roster_id: r.get(1)?,
        name: r.get(2)?,
        code: r.get::<_, Option<String>>(3)?.unwrap_or_default(),
        phone: r.get::<_, Option<String>>(4)?.unwrap_or_default(),
        category_id: r.get(5)?,
        perm_ids: loads_ids(&r.get::<_, Option<String>>(6)?.unwrap_or_default()),
        preferred_perm_id: r.get(7)?,
        remark: r.get::<_, Option<String>>(8)?.unwrap_or_default(),
        status: r.get::<_, Option<String>>(9)?.unwrap_or_else(|| "active".into()),
        deleted_at: r.get(10)?,
    })
}

pub fn load_roster(
    conn: &Connection,
    roster_id: i64,
    only_active: bool,
) -> rusqlite::Result<Vec<Person>> {
    let sql = if only_active {
        "SELECT id, roster_id, name, code, phone, category_id, perm_ids, preferred_perm_id, \
         remark, status, deleted_at FROM persons WHERE roster_id=?1 AND status='active' ORDER BY id"
    } else {
        "SELECT id, roster_id, name, code, phone, category_id, perm_ids, preferred_perm_id, \
         remark, status, deleted_at FROM persons WHERE roster_id=?1 ORDER BY id"
    };
    let mut st = conn.prepare(sql)?;
    let rows = st.query_map(params![roster_id], |r| row_to_person(r))?;
    let mut out = Vec::new();
    for r in rows {
        out.push(r?);
    }
    Ok(out)
}

pub fn load_task(conn: &Connection, task_id: i64) -> rusqlite::Result<Option<Task>> {
    let mut st = conn.prepare(
        "SELECT id, name, roster_id, COALESCE(staffing_mode,'all_days'), \
         COALESCE(skip_weekend,0), COALESCE(skip_holiday,0), \
         COALESCE(weight_mode,'inherit'), weekend_weight, holiday_weight, night_weight, \
         COALESCE(rotation_mode,'none'), COALESCE(rotation_work,1), COALESCE(rotation_rest,2), \
         COALESCE(rotation_anchor,''), COALESCE(rotation_groups,4) \
         FROM tasks WHERE id=?1",
    )?;
    let mut rows = st.query(params![task_id])?;
    let (id, name, roster_id, staffing_mode, skip_weekend, skip_holiday, weight_mode, ww, hw, nw, rm, rw, rr, ra, rg) =
        match rows.next()? {
            Some(r) => (
                r.get::<_, i64>(0)?,
                r.get::<_, String>(1)?,
                r.get::<_, i64>(2)?,
                r.get::<_, String>(3)?,
                r.get::<_, i64>(4)? != 0,
                r.get::<_, i64>(5)? != 0,
                r.get::<_, String>(6)?,
                r.get::<_, Option<f64>>(7)?,
                r.get::<_, Option<f64>>(8)?,
                r.get::<_, Option<f64>>(9)?,
                r.get::<_, String>(10)?,
                r.get::<_, i64>(11)?,
                r.get::<_, i64>(12)?,
                r.get::<_, String>(13)?,
                r.get::<_, i64>(14)?,
            ),
            None => return Ok(None),
        };
    drop(rows);
    let mut slots: Vec<Slot> = Vec::new();
    {
        let mut st = conn
            .prepare("SELECT id, task_id, idx, start, \"end\" FROM slots WHERE task_id=?1")?;
        let rows = st.query_map(params![task_id], |r| {
            Ok(Slot {
                id: r.get(0)?,
                task_id: r.get(1)?,
                idx: r.get(2)?,
                start: r.get(3)?,
                end: r.get(4)?,
                positions: Vec::new(),
            })
        })?;
        for r in rows {
            slots.push(r?);
        }
    }
    for s in slots.iter_mut() {
        let mut st = conn.prepare(
            "SELECT id, slot_id, name, perm_id, perm_ids, COALESCE(only_days,'') FROM positions WHERE slot_id=?1 ORDER BY id",
        )?;
        let rows = st.query_map(params![s.id], |r| {
            Ok(Position {
                id: r.get(0)?,
                slot_id: r.get(1)?,
                name: r.get(2)?,
                perm_id: r.get(3)?,
                perm_ids: loads_ids(&r.get::<_, Option<String>>(4)?.unwrap_or_default()),
                only_days: r.get(5)?,
            })
        })?;
        for r in rows {
            s.positions.push(r?);
        }
    }
    slots.sort_by_key(|s| tomin(&s.start));
    Ok(Some(Task {
        id,
        name,
        roster_id,
        staffing_mode,
        skip_weekend,
        skip_holiday,
        weight_mode,
        weekend_weight: ww,
        holiday_weight: hw,
        night_weight: nw,
        rotation_mode: rm,
        rotation_work: rw,
        rotation_rest: rr,
        rotation_anchor: ra,
        rotation_groups: rg,
        slots,
    }))
}

#[derive(Clone, Copy, Debug, Default)]
pub struct Limits {
    pub min_rest_min: i64,
    pub max_consec: i64,
    pub max_month_shifts: i64,
    pub max_month_hours: i64,
}

impl Limits {
    pub fn load(conn: &Connection) -> Self {
        let n = |k: &str| {
            crate::db::get_setting_uncached(conn, k)
                .trim()
                .parse::<i64>()
                .unwrap_or(0)
        };
        Self {
            min_rest_min: n("min_rest_hours").clamp(0, 24) * 60,
            max_consec: n("max_consecutive_days").clamp(0, 60),
            max_month_shifts: n("max_month_shifts").clamp(0, 1000),
            max_month_hours: n("max_month_hours").clamp(0, 1000),
        }
    }
    pub fn any(&self) -> bool {
        self.min_rest_min > 0
            || self.max_consec > 0
            || self.max_month_shifts > 0
            || self.max_month_hours > 0
    }
}

pub fn slot_minutes(start: &str, end: &str) -> i64 {
    let a = tomin(start);
    let mut b = tomin(end);
    if b <= a {
        b = a + 1;
    }
    b - a
}

fn parse_day(date: &str) -> Option<NaiveDate> {
    NaiveDate::parse_from_str(date, "%Y-%m-%d").ok()
}

fn abs_min(d: NaiveDate, hhmm: &str) -> i64 {
    d.num_days_from_ce() as i64 * 1440 + tomin(hhmm)
}

#[derive(Default)]
pub struct DayLimits {
    pub consecutive: HashMap<i64, i64>,
    pub month_count: HashMap<i64, i64>,
    pub month_minutes: HashMap<i64, i64>,
    pub intervals: HashMap<i64, Vec<(i64, i64)>>,
}

pub fn load_day_limits(
    conn: &Connection,
    roster: &[Person],
    date: &str,
    limits: &Limits,
) -> DayLimits {
    let mut out = DayLimits::default();
    if !limits.any() {
        return out;
    }
    let d = match parse_day(date) {
        Some(x) => x,
        None => return out,
    };
    let ids: HashSet<i64> = roster.iter().map(|p| p.id).collect();
    let month_start = d.with_day(1).unwrap();
    let month_end = if d.month() == 12 {
        NaiveDate::from_ymd_opt(d.year() + 1, 1, 1).unwrap()
    } else {
        NaiveDate::from_ymd_opt(d.year(), d.month() + 1, 1).unwrap()
    };
    // 本月累计
    if let Ok(mut st) = conn.prepare(
        "SELECT sc.person_id, s.start, s.\"end\" FROM schedules sc JOIN slots s ON s.id=sc.slot_id \
         WHERE sc.date>=?1 AND sc.date<?2",
    ) {
        if let Ok(rows) = st.query_map(
            params![month_start.format("%Y-%m-%d").to_string(), month_end.format("%Y-%m-%d").to_string()],
            |r| Ok((r.get::<_, i64>(0)?, r.get::<_, String>(1)?, r.get::<_, String>(2)?)),
        ) {
            for (pid, st_, en) in rows.flatten() {
                if ids.contains(&pid) {
                    *out.month_count.entry(pid).or_insert(0) += 1;
                    *out.month_minutes.entry(pid).or_insert(0) += slot_minutes(&st_, &en);
                }
            }
        }
    }
    // 连续上班天数
    if limits.max_consec > 0 {
        let lookback = limits.max_consec + 2;
        let start = d - Duration::days(lookback);
        let mut days: HashMap<i64, HashSet<String>> = HashMap::new();
        if let Ok(mut st) = conn.prepare(
            "SELECT DISTINCT person_id, date FROM schedules WHERE date>=?1 AND date<?2",
        ) {
            if let Ok(rows) = st.query_map(
                params![start.format("%Y-%m-%d").to_string(), date],
                |r| Ok((r.get::<_, i64>(0)?, r.get::<_, String>(1)?)),
            ) {
                for (pid, dt) in rows.flatten() {
                    if ids.contains(&pid) {
                        days.entry(pid).or_default().insert(dt);
                    }
                }
            }
        }
        for pid in ids.iter() {
            let set = match days.get(pid) {
                Some(x) => x,
                None => continue,
            };
            let mut count = 0;
            let mut cur = d - Duration::days(1);
            while set.contains(&cur.format("%Y-%m-%d").to_string()) {
                count += 1;
                cur -= Duration::days(1);
            }
            out.consecutive.insert(*pid, count);
        }
    }
    // 休息间隔（前后各一天）
    if limits.min_rest_min > 0 {
        let s0 = d - Duration::days(1);
        let s1 = d + Duration::days(1);
        if let Ok(mut st) = conn.prepare(
            "SELECT sc.person_id, sc.date, s.start, s.\"end\" FROM schedules sc \
             JOIN slots s ON s.id=sc.slot_id WHERE sc.date>=?1 AND sc.date<=?2",
        ) {
            if let Ok(rows) = st.query_map(
                params![s0.format("%Y-%m-%d").to_string(), s1.format("%Y-%m-%d").to_string()],
                |r| {
                    Ok((
                        r.get::<_, i64>(0)?,
                        r.get::<_, String>(1)?,
                        r.get::<_, String>(2)?,
                        r.get::<_, String>(3)?,
                    ))
                },
            ) {
                for (pid, dt, st_, en) in rows.flatten() {
                    if !ids.contains(&pid) {
                        continue;
                    }
                    if let Some(dd) = parse_day(&dt) {
                        out.intervals
                            .entry(pid)
                            .or_default()
                            .push((abs_min(dd, &st_), abs_min(dd, &en)));
                    }
                }
            }
        }
    }
    out
}

pub fn rest_ok(intervals: &[(i64, i64)], start: i64, end: i64, min_rest: i64) -> bool {
    for (a, b) in intervals {
        if *b <= start {
            if start - *b < min_rest {
                return false;
            }
        } else if *a >= end && *a - end < min_rest {
            return false;
        }
    }
    true
}

fn consecutive_before(conn: &Connection, pid: i64, d: NaiveDate, max: i64) -> i64 {
    let mut count = 0;
    let mut cur = d - Duration::days(1);
    let limit = max + 1;
    for _ in 0..limit {
        let ds = cur.format("%Y-%m-%d").to_string();
        let n: i64 = conn
            .query_row(
                "SELECT COUNT(*) FROM schedules WHERE person_id=?1 AND date=?2",
                params![pid, ds],
                |r| r.get(0),
            )
            .unwrap_or(0);
        if n == 0 {
            break;
        }
        count += 1;
        cur -= Duration::days(1);
    }
    count
}

fn month_load(conn: &Connection, pid: i64, d: NaiveDate) -> (i64, i64) {
    let start = d.with_day(1).unwrap();
    let end = if d.month() == 12 {
        NaiveDate::from_ymd_opt(d.year() + 1, 1, 1).unwrap()
    } else {
        NaiveDate::from_ymd_opt(d.year(), d.month() + 1, 1).unwrap()
    };
    let mut count = 0;
    let mut minutes = 0;
    if let Ok(mut st) = conn.prepare(
        "SELECT s.start, s.\"end\" FROM schedules sc JOIN slots s ON s.id=sc.slot_id \
         WHERE sc.person_id=?1 AND sc.date>=?2 AND sc.date<?3",
    ) {
        if let Ok(rows) = st.query_map(
            params![pid, start.format("%Y-%m-%d").to_string(), end.format("%Y-%m-%d").to_string()],
            |r| Ok((r.get::<_, String>(0)?, r.get::<_, String>(1)?)),
        ) {
            for (st_, en) in rows.flatten() {
                count += 1;
                minutes += slot_minutes(&st_, &en);
            }
        }
    }
    (count, minutes)
}

fn person_intervals(
    conn: &Connection,
    pid: i64,
    d: NaiveDate,
    exclude: Option<(i64, i64)>,
) -> Vec<(i64, i64)> {
    let s0 = d - Duration::days(1);
    let s1 = d + Duration::days(1);
    let mut out = Vec::new();
    if let Ok(mut st) = conn.prepare(
        "SELECT sc.task_id, sc.position_id, sc.date, s.start, s.\"end\" FROM schedules sc \
         JOIN slots s ON s.id=sc.slot_id WHERE sc.person_id=?1 AND sc.date>=?2 AND sc.date<=?3",
    ) {
        if let Ok(rows) = st.query_map(
            params![pid, s0.format("%Y-%m-%d").to_string(), s1.format("%Y-%m-%d").to_string()],
            |r| {
                Ok((
                    r.get::<_, i64>(0)?,
                    r.get::<_, i64>(1)?,
                    r.get::<_, String>(2)?,
                    r.get::<_, String>(3)?,
                    r.get::<_, String>(4)?,
                ))
            },
        ) {
            for (tid, pos, dt, st_, en) in rows.flatten() {
                if let Some((et, ep)) = exclude {
                    if tid == et && pos == ep {
                        continue;
                    }
                }
                if let Some(dd) = parse_day(&dt) {
                    out.push((abs_min(dd, &st_), abs_min(dd, &en)));
                }
            }
        }
    }
    out
}

/// 手工指派/顶班前的约束校验。
pub fn validate_limits(
    conn: &Connection,
    pid: i64,
    date: &str,
    start: &str,
    end: &str,
    limits: &Limits,
    exclude: Option<(i64, i64)>,
) -> Result<(), String> {
    if !limits.any() {
        return Ok(());
    }
    let d = parse_day(date).ok_or_else(|| "日期非法".to_string())?;
    if limits.max_consec > 0 {
        let c = consecutive_before(conn, pid, d, limits.max_consec);
        if c >= limits.max_consec {
            return Err(format!(
                "该人员已连续上班 {} 天（上限 {} 天）",
                c, limits.max_consec
            ));
        }
    }
    if limits.max_month_shifts > 0 || limits.max_month_hours > 0 {
        let (cnt, mins) = month_load(conn, pid, d);
        if limits.max_month_shifts > 0 && cnt >= limits.max_month_shifts {
            return Err(format!(
                "该人员本月班次已达上限（{} 班）",
                limits.max_month_shifts
            ));
        }
        let add = slot_minutes(start, end);
        if limits.max_month_hours > 0 && mins + add > limits.max_month_hours * 60 {
            return Err(format!(
                "该人员本月工时将超过上限（{} 小时）",
                limits.max_month_hours
            ));
        }
    }
    if limits.min_rest_min > 0 {
        let ivs = person_intervals(conn, pid, d, exclude);
        let s = abs_min(d, start);
        let e = abs_min(d, end);
        if !rest_ok(&ivs, s, e, limits.min_rest_min) {
            return Err(format!(
                "该人员休息时间不足（两次班次之间至少 {} 小时）",
                limits.min_rest_min / 60
            ));
        }
    }
    Ok(())
}

pub fn insert_schedule(
    conn: &Connection,
    task_id: i64,
    date: &str,
    slot_id: i64,
    position_id: i64,
    person_id: i64,
    cover_of: Option<i64>,
) -> rusqlite::Result<()> {
    conn.execute(
        "INSERT INTO schedules(task_id, date, slot_id, position_id, person_id, cover_of) \
         VALUES(?1,?2,?3,?4,?5,?6)",
        params![task_id, date, slot_id, position_id, person_id, cover_of],
    )?;
    Ok(())
}

fn insert_schedule_ignore(
    conn: &Connection,
    task_id: i64,
    date: &str,
    slot_id: i64,
    position_id: i64,
    person_id: i64,
) {
    let _ = conn.execute(
        "INSERT INTO schedules(task_id, date, slot_id, position_id, person_id, cover_of) \
         VALUES(?1,?2,?3,?4,?5,NULL)",
        params![task_id, date, slot_id, position_id, person_id],
    );
}

pub fn generate_month(
    conn: &Connection,
    task_id: i64,
    year: i32,
    month: u32,
    start_date: Option<&str>,
    dry_run: bool,
) -> Result<Value, String> {
    let kinds = Kinds::load(conn);
    let task = load_task(conn, task_id)
        .map_err(|e| e.to_string())?
        .ok_or_else(|| "任务不存在".to_string())?;
    if task.slots.is_empty() {
        return Err("任务尚未配置班次时段".into());
    }
    let roster = load_roster(conn, task.roster_id, true).map_err(|e| e.to_string())?;
    if roster.is_empty() {
        return Err("任务所选名单为空，请先录入人员".into());
    }

    let start = NaiveDate::from_ymd_opt(year, month, 1).ok_or_else(|| "非法月份".to_string())?;
    let end = if month == 12 {
        NaiveDate::from_ymd_opt(year + 1, 1, 1)
    } else {
        NaiveDate::from_ymd_opt(year, month + 1, 1)
    }
    .ok_or_else(|| "非法月份".to_string())?;

    let mut keep_from = start;
    let mut incremental = false;
    if let Some(sd) = start_date.filter(|s| !s.is_empty()) {
        let from = NaiveDate::parse_from_str(sd, "%Y-%m-%d")
            .map_err(|_| "start_date 格式应为 YYYY-MM-DD".to_string())?;
        if !(from >= start && from < end) {
            return Err("start_date 必须在该月内".into());
        }
        keep_from = from;
        incremental = keep_from > start;
    }

    let mut dates: Vec<String> = Vec::new();
    let mut cur = keep_from;
    while cur < end {
        dates.push(cur.format("%Y-%m-%d").to_string());
        cur += Duration::days(1);
    }

    // 按此排班表的覆盖策略挑出要停排的日期（周末/节假日）
    let cal = crate::calendar::Resolver::load(
        conn,
        dates.first().map(|s| s.as_str()),
        dates.last().map(|s| s.as_str()),
    );
    let periods = crate::calendar::period_modes(
        conn,
        task.id,
        dates.first().map(|s| s.as_str()).unwrap_or(""),
        dates.last().map(|s| s.as_str()).unwrap_or(""),
    );
    let roster_index: HashMap<i64, i64> = roster
        .iter()
        .enumerate()
        .map(|(i, p)| (p.id, i as i64))
        .collect();
    let mut gen_dates: Vec<String> = Vec::new();
    let mut skipped: Vec<Value> = Vec::new();
    for d in &dates {
        let mode = periods
            .get(d)
            .cloned()
            .unwrap_or_else(|| task.staffing_mode.clone());
        match Task::skip_reason_with(&mode, task.skip_weekend, task.skip_holiday, &cal, d) {
            Some(reason) => skipped.push(json!({ "date": d, "reason": reason })),
            None => gen_dates.push(d.clone()),
        }
    }
    let kept_days = if incremental {
        (keep_from - start).num_days()
    } else {
        0
    };
    if dry_run {
        return Ok(json!({
            "days": gen_dates.len(),
            "calendar_days": dates.len(),
            "skipped": skipped,
            "skipped_count": skipped.len(),
            "incremental": incremental,
            "kept_days": kept_days,
            "warnings": [],
            "dry_run": true,
        }));
    }

    conn.execute(
        "DELETE FROM schedules WHERE task_id=?1 AND date>=?2 AND date<?3",
        params![task_id, dates[0], end.format("%Y-%m-%d").to_string()],
    )
    .map_err(|e| e.to_string())?;

    let slot_ids: Vec<i64> = task.slots.iter().map(|s| s.id).collect();
    let mut gen_count: HashMap<i64, i64> = HashMap::new();
    let mut slot_count: HashMap<(i64, i64), i64> = HashMap::new();
    {
        let mut st = conn
            .prepare("SELECT person_id, slot_id FROM schedules WHERE task_id=?1 AND date>=?2 AND date<?3")
            .map_err(|e| e.to_string())?;
        let rows = st
            .query_map(
                params![
                    task_id,
                    start.format("%Y-%m-%d").to_string(),
                    keep_from.format("%Y-%m-%d").to_string()
                ],
                |r| Ok((r.get::<_, i64>(0)?, r.get::<_, i64>(1)?)),
            )
            .map_err(|e| e.to_string())?;
        for r in rows {
            let (p, s) = r.map_err(|e| e.to_string())?;
            *gen_count.entry(p).or_insert(0) += 1;
            *slot_count.entry((p, s)).or_insert(0) += 1;
        }
    }

    let limits = Limits::load(conn);
    let mut warnings: Vec<String> = Vec::new();
    for date in &gen_dates {
        let mode = periods
            .get(date)
            .cloned()
            .unwrap_or_else(|| task.staffing_mode.clone());
        let mut w = generate_day(
            conn,
            &kinds,
            &task,
            &roster,
            date,
            &slot_ids,
            &mut gen_count,
            &mut slot_count,
            &mode,
            &roster_index,
            &limits,
        )?;
        warnings.append(&mut w);
    }
    warnings.truncate(50);
    Ok(json!({
        "days": gen_dates.len(),
        "calendar_days": dates.len(),
        "skipped": skipped,
        "skipped_count": skipped.len(),
        "warnings": warnings,
        "incremental": incremental,
        "kept_days": kept_days,
    }))
}

fn generate_day(
    conn: &Connection,
    kinds: &Kinds,
    task: &Task,
    roster: &[Person],
    date: &str,
    slot_ids: &[i64],
    gen_count: &mut HashMap<i64, i64>,
    slot_count: &mut HashMap<(i64, i64), i64>,
    mode: &str,
    roster_index: &HashMap<i64, i64>,
    limits: &Limits,
) -> Result<Vec<String>, String> {
    let mut warnings = Vec::new();
    let slot_by_id: HashMap<i64, &Slot> = task.slots.iter().map(|s| (s.id, s)).collect();
    let yslots = yesterday_slots(conn, task.id, date).map_err(|e| e.to_string())?;
    let year = crate::clock::now().year();
    let mut scores = range_scores(
        conn,
        kinds,
        &format!("{:04}-01-01", year),
        &format!("{:04}-12-31", year),
    )
    .map_err(|e| e.to_string())?;
    let cal = crate::calendar::Resolver::load(conn, Some(date), Some(date));
    let mut dl = load_day_limits(conn, roster, date, limits);
    let multi = crate::db::multi_shift_enabled(conn);
    let avoid_repeat = crate::db::avoid_repeat_slot_enabled(conn)
        && !matches!(task.rotation_mode.as_str(), "shift_cycle" | "fixed_shift");
    let mut day_busy = load_day_busy(conn, date).map_err(|e| e.to_string())?;

    let slot_ids_ordered: Vec<i64> = task.slots.iter().map(|s| s.id).collect();
    let mut allowed: HashMap<i64, Option<i64>> = HashMap::new();
    let mut available: Vec<&Person> = Vec::new();
    let mut resting = 0i64;
    for p in roster {
        let idx = *roster_index.get(&p.id).unwrap_or(&0);
        match task.rotation_state_with_len(date, idx, roster.len() as i64, &slot_ids_ordered) {
            RotState::Rest => {
                resting += 1;
                continue;
            }
            RotState::Only(sid) => {
                allowed.insert(p.id, Some(sid));
            }
            RotState::Any => {
                allowed.insert(p.id, None);
            }
        }
        let k = attendance_kind(conn, p.id, date).map_err(|e| e.to_string())?;
        if !kinds.absent(k.as_deref()) {
            available.push(p);
        }
    }
    if resting > 0 && available.is_empty() {
        warnings.push(format!("{} 按轮转规则全部休息，无人可排", date));
    }
    let _ = mode;
    let mut assigned: HashSet<i64> = HashSet::new();

    let day_idx = NaiveDate::parse_from_str(date, "%Y-%m-%d")
        .map(|d| d.num_days_from_ce() as i64)
        .unwrap_or(0);
    let ns = slot_ids.len().max(1) as i64;
    let mut slot_prio: HashMap<i64, i64> = HashMap::new();
    for (i, sid) in slot_ids.iter().enumerate() {
        slot_prio.insert(*sid, (i as i64 - day_idx).rem_euclid(ns));
    }

    struct Job {
        n: i64,
        prio: i64,
        sid: i64,
        pos: Position,
    }
    let mut jobs: Vec<Job> = Vec::new();
    for sid in slot_ids {
        let sl = match slot_by_id.get(sid) {
            Some(s) => *s,
            None => continue,
        };
        for pos in &sl.positions {
            let matches_day = match pos.only_days.as_str() {
                "holiday" => cal.info(date).kind == crate::calendar::K_HOLIDAY,
                "weekend" => cal.info(date).kind == crate::calendar::K_WEEKEND,
                _ => true,
            };
            if !matches_day {
                continue;
            }
            let n = available.iter().filter(|p| perm_ok(p, pos)).count() as i64;
            jobs.push(Job {
                n,
                prio: *slot_prio.get(sid).unwrap_or(&0),
                sid: *sid,
                pos: pos.clone(),
            });
        }
    }
    jobs.sort_by(|a, b| (a.n, a.prio, a.sid).cmp(&(b.n, b.prio, b.sid)));

    for job in &jobs {
        let sid = job.sid;
        let pos = &job.pos;
        let slot = match slot_by_id.get(&sid) {
            Some(s) => *s,
            None => continue,
        };
        let mut cands: Vec<(&Person, (i64, i64, i64, i64, i64))> = Vec::new();
        for p in &available {
            if !perm_ok(p, pos) {
                continue;
            }
            if let Some(Some(only)) = allowed.get(&p.id) {
                if *only != sid {
                    continue;
                }
            }
            if assigned.contains(&p.id) || (avoid_repeat && yslots.get(&p.id) == Some(&sid)) {
                continue;
            }
            if limits.max_consec > 0
                && *dl.consecutive.get(&p.id).unwrap_or(&0) >= limits.max_consec
            {
                continue;
            }
            if limits.max_month_shifts > 0
                && *dl.month_count.get(&p.id).unwrap_or(&0) >= limits.max_month_shifts
            {
                continue;
            }
            let mins = slot_minutes(&slot.start, &slot.end);
            if limits.max_month_hours > 0
                && dl.month_minutes.get(&p.id).copied().unwrap_or(0) + mins
                    > limits.max_month_hours * 60
            {
                continue;
            }
            if limits.min_rest_min > 0 {
                if let Some(d) = parse_day(date) {
                    let ivs = dl.intervals.get(&p.id).map(|v| v.as_slice()).unwrap_or(&[]);
                    if !rest_ok(
                        ivs,
                        abs_min(d, &slot.start),
                        abs_min(d, &slot.end),
                        limits.min_rest_min,
                    ) {
                        continue;
                    }
                }
            }
            let ok = if multi {
                !has_conflict(
                    day_busy.get(&p.id).map(|v| v.as_slice()).unwrap_or(&[]),
                    &slot.start,
                    &slot.end,
                    Some((task.id, pos.id)),
                    true,
                )
            } else {
                !day_busy.contains_key(&p.id)
            };
            if !ok {
                continue;
            }
            let match_pref = if p.preferred_perm_id.is_some() && p.preferred_perm_id == pos.perm_id {
                0
            } else {
                1
            };
            // 首要按“加权负担”均衡（节假日/夜班系数越高，越少重复排到同一人）
            let key = (
                (person_total(&scores, p.id) * 100.0).round() as i64,
                *gen_count.get(&p.id).unwrap_or(&0),
                *slot_count.get(&(p.id, sid)).unwrap_or(&0),
                match_pref,
                p.id,
            );
            cands.push((p, key));
        }
        cands.sort_by(|a, b| a.1.cmp(&b.1));
        let pick = match cands.first() {
            Some((p, _)) => *p,
            None => {
                warnings.push(format!(
                    "{} {}-{} 岗位「{}」无人可排",
                    date, slot.start, slot.end, pos.name
                ));
                continue;
            }
        };
        assigned.insert(pick.id);
        *dl.month_count.entry(pick.id).or_insert(0) += 1;
        *dl.month_minutes.entry(pick.id).or_insert(0) += slot_minutes(&slot.start, &slot.end);
        if let Some(d) = parse_day(date) {
            dl.intervals
                .entry(pick.id)
                .or_default()
                .push((abs_min(d, &slot.start), abs_min(d, &slot.end)));
        }
        *gen_count.entry(pick.id).or_insert(0) += 1;
        *slot_count.entry((pick.id, sid)).or_insert(0) += 1;
        {
            let ak = attendance_kind(conn, pick.id, date).ok().flatten();
            let aw = kinds.weight(ak.as_deref());
            let mult = cal.multiplier(Some(&task.tw()), date, &slot.start, &slot.end);
            let e = scores.entry(pick.id).or_insert_with(|| {
                (
                    kinds.iter().map(|x| (x.kind.clone(), 0i64)).collect(),
                    0.0,
                )
            });
            *e.0.entry(kinds.norm(ak.as_deref()).to_string()).or_insert(0) += 1;
            e.1 += aw * mult;
        }
        insert_schedule_ignore(conn, task.id, date, sid, pos.id, pick.id);
        day_busy.entry(pick.id).or_default().push(Interval {
            start: slot.start.clone(),
            end: slot.end.clone(),
            task_id: task.id,
            position_id: pos.id,
        });
    }
    Ok(warnings)
}

pub fn suggest_covers(
    conn: &Connection,
    task_id: i64,
    date: &str,
    position_id: i64,
    limit: Option<usize>,
) -> Result<Vec<Value>, String> {
    let kinds = Kinds::load(conn);
    let pos = {
        let mut st = conn
            .prepare("SELECT id, slot_id, name, perm_id, perm_ids, COALESCE(only_days,'') FROM positions WHERE id=?1")
            .map_err(|e| e.to_string())?;
        let mut rows = st.query(params![position_id]).map_err(|e| e.to_string())?;
        match rows.next().map_err(|e| e.to_string())? {
            Some(r) => Position {
                id: r.get(0).map_err(|e| e.to_string())?,
                slot_id: r.get(1).map_err(|e| e.to_string())?,
                name: r.get(2).map_err(|e| e.to_string())?,
                perm_id: r.get(3).map_err(|e| e.to_string())?,
                perm_ids: loads_ids(
                    &r.get::<_, Option<String>>(4)
                        .map_err(|e| e.to_string())?
                        .unwrap_or_default(),
                ),
                only_days: r.get(5).map_err(|e| e.to_string())?,
            },
            None => return Ok(Vec::new()),
        }
    };
    let slot = {
        let mut st = conn
            .prepare("SELECT id, task_id, idx, start, \"end\" FROM slots WHERE id=?1")
            .map_err(|e| e.to_string())?;
        let mut rows = st.query(params![pos.slot_id]).map_err(|e| e.to_string())?;
        match rows.next().map_err(|e| e.to_string())? {
            Some(r) => Slot {
                id: r.get(0).map_err(|e| e.to_string())?,
                task_id: r.get(1).map_err(|e| e.to_string())?,
                idx: r.get(2).map_err(|e| e.to_string())?,
                start: r.get(3).map_err(|e| e.to_string())?,
                end: r.get(4).map_err(|e| e.to_string())?,
                positions: Vec::new(),
            },
            None => return Ok(Vec::new()),
        }
    };
    if slot.task_id != task_id {
        return Ok(Vec::new());
    }
    let roster_id: i64 = conn
        .query_row("SELECT roster_id FROM tasks WHERE id=?1", params![task_id], |r| r.get(0))
        .map_err(|e| e.to_string())?;
    let roster = load_roster(conn, roster_id, true).map_err(|e| e.to_string())?;
    let yslots = yesterday_slots(conn, task_id, date).map_err(|e| e.to_string())?;
    let (scores, score_months) = cover_scores(conn, &kinds, date).map_err(|e| e.to_string())?;
    let allow_multi = crate::db::multi_shift_enabled(conn) || crate::db::cover_multi_shift_enabled(conn);
    let day_busy = load_day_busy(conn, date).map_err(|e| e.to_string())?;
    let base_pid: Option<i64> = conn
        .query_row(
            "SELECT person_id FROM schedules WHERE task_id=?1 AND date=?2 AND position_id=?3 \
             AND cover_of IS NULL",
            params![task_id, date, position_id],
            |r| r.get(0),
        )
        .ok();
    let avoid_repeat = crate::db::avoid_repeat_slot_enabled(conn);

    let mut out: Vec<Value> = Vec::new();
    for p in &roster {
        if Some(p.id) == base_pid {
            continue;
        }
        let k = attendance_kind(conn, p.id, date).map_err(|e| e.to_string())?;
        if kinds.absent(k.as_deref()) {
            continue;
        }
        if !perm_ok(p, &pos) {
            continue;
        }
        let busy = has_conflict(
            day_busy.get(&p.id).map(|v| v.as_slice()).unwrap_or(&[]),
            &slot.start,
            &slot.end,
            None,
            allow_multi,
        );
        let risky = avoid_repeat && yslots.get(&p.id) == Some(&slot.id);
        out.push(json!({
            "person_id": p.id,
            "name": p.name,
            "code": p.code,
            "total": person_total(&scores, p.id),
            "score_months": score_months,
            "busy": busy,
            "risky": risky,
            "eligible": !busy && !risky,
            "suggested": false,
        }));
    }

    let free: Vec<usize> = out
        .iter()
        .enumerate()
        .filter(|(_, v)| v["eligible"].as_bool().unwrap_or(false))
        .map(|(i, _)| i)
        .collect();
    if let Some(&bi) = free.iter().min_by(|&&a, &&b| {
        let ta = out[a]["total"].as_f64().unwrap_or(0.0);
        let tb = out[b]["total"].as_f64().unwrap_or(0.0);
        ta.partial_cmp(&tb)
            .unwrap_or(std::cmp::Ordering::Equal)
            .then(out[a]["person_id"].as_i64().cmp(&out[b]["person_id"].as_i64()))
    }) {
        out[bi]["suggested"] = json!(true);
    }

    out.sort_by(|a, b| {
        let ka = (
            !a["suggested"].as_bool().unwrap_or(false),
            !a["eligible"].as_bool().unwrap_or(false),
        );
        let kb = (
            !b["suggested"].as_bool().unwrap_or(false),
            !b["eligible"].as_bool().unwrap_or(false),
        );
        ka.cmp(&kb)
            .then(
                a["total"]
                    .as_f64()
                    .unwrap_or(0.0)
                    .partial_cmp(&b["total"].as_f64().unwrap_or(0.0))
                    .unwrap_or(std::cmp::Ordering::Equal),
            )
            .then(a["person_id"].as_i64().cmp(&b["person_id"].as_i64()))
    });
    if let Some(n) = limit {
        out.truncate(n);
    }
    Ok(out)
}

pub fn apply_cover(
    conn: &Connection,
    task_id: i64,
    date: &str,
    position_id: i64,
    person_id: i64,
) -> Result<(), String> {
    let (base_pid, slot_id) = {
        let mut st = conn
            .prepare(
                "SELECT person_id, slot_id FROM schedules WHERE task_id=?1 AND date=?2 \
                 AND position_id=?3 AND cover_of IS NULL",
            )
            .map_err(|e| e.to_string())?;
        let mut rows = st
            .query(params![task_id, date, position_id])
            .map_err(|e| e.to_string())?;
        match rows.next().map_err(|e| e.to_string())? {
            Some(r) => (
                r.get::<_, i64>(0).map_err(|e| e.to_string())?,
                r.get::<_, i64>(1).map_err(|e| e.to_string())?,
            ),
            None => return Err("该岗位当天没有需要顶替的排班".into()),
        }
    };
    if person_id == base_pid {
        return Err("不能安排本人顶自己的班".into());
    }
    let kinds = Kinds::load(conn);
    let k = attendance_kind(conn, person_id, date).map_err(|e| e.to_string())?;
    if kinds.absent(k.as_deref()) {
        return Err("该人员当天已登记不在岗".into());
    }
    {
        let (st_, en) = conn
            .query_row("SELECT start, \"end\" FROM slots WHERE id=?1", params![slot_id], |r| {
                Ok((r.get::<_, String>(0)?, r.get::<_, String>(1)?))
            })
            .map_err(|e| e.to_string())?;
        let limits = Limits::load(conn);
        validate_limits(conn, person_id, date, &st_, &en, &limits, None)?;
    }
    {
        let mut st = conn
            .prepare(
                "SELECT person_id FROM schedules WHERE task_id=?1 AND date=?2 AND position_id=?3 \
                 AND cover_of=?4 ORDER BY id",
            )
            .map_err(|e| e.to_string())?;
        let rows = st
            .query_map(params![task_id, date, position_id, base_pid], |r| r.get::<_, i64>(0))
            .map_err(|e| e.to_string())?;
        let mut covers: Vec<i64> = Vec::new();
        for r in rows {
            covers.push(r.map_err(|e| e.to_string())?);
        }
        if let Some(latest) = covers.last() {
            let lk = attendance_kind(conn, *latest, date).map_err(|e| e.to_string())?;
            if !kinds.absent(lk.as_deref()) {
                return Err("该岗位已有顶班人员".into());
            }
            if person_id == *latest {
                return Err("该人员已是当前顶班人".into());
            }
        }
    }
    let p = load_person(conn, person_id)
        .map_err(|e| e.to_string())?
        .ok_or_else(|| "人员不存在".to_string())?;
    if p.status == "disabled" {
        return Err("该人员已停用，请先恢复后再排班".into());
    }
    let pos = {
        let mut st = conn
            .prepare("SELECT id, slot_id, name, perm_id, perm_ids, COALESCE(only_days,'') FROM positions WHERE id=?1")
            .map_err(|e| e.to_string())?;
        let mut rows = st.query(params![position_id]).map_err(|e| e.to_string())?;
        match rows.next().map_err(|e| e.to_string())? {
            Some(r) => Position {
                id: r.get(0).map_err(|e| e.to_string())?,
                slot_id: r.get(1).map_err(|e| e.to_string())?,
                name: r.get(2).map_err(|e| e.to_string())?,
                perm_id: r.get(3).map_err(|e| e.to_string())?,
                perm_ids: loads_ids(
                    &r.get::<_, Option<String>>(4)
                        .map_err(|e| e.to_string())?
                        .unwrap_or_default(),
                ),
                only_days: r.get(5).map_err(|e| e.to_string())?,
            },
            None => return Err("岗位不存在".into()),
        }
    };
    if !perm_ok(&p, &pos) {
        return Err("该人员没有此岗位所需权限".into());
    }
    let (s_start, s_end) = {
        let mut st = conn
            .prepare("SELECT start, \"end\" FROM slots WHERE id=?1")
            .map_err(|e| e.to_string())?;
        st.query_row(params![slot_id], |r| Ok((r.get::<_, String>(0)?, r.get::<_, String>(1)?)))
            .map_err(|e| e.to_string())?
    };
    let multi = crate::db::multi_shift_enabled(conn);
    let cover_multi = crate::db::cover_multi_shift_enabled(conn);
    for b in busy_intervals(conn, person_id, date, None).map_err(|e| e.to_string())? {
        let same_task = b.task_id == task_id;
        if same_task && !cover_multi {
            continue;
        }
        if !same_task && !(multi || cover_multi) {
            return Err("该人员当天已在其他任务排班".into());
        }
        if overlaps((&s_start, &s_end), (&b.start, &b.end)) {
            return Err("该人员此时段已有排班".into());
        }
    }
    if !cover_multi {
        conn.execute(
            "DELETE FROM schedules WHERE person_id=?1 AND date=?2 AND task_id=?3",
            params![person_id, date, task_id],
        )
        .map_err(|e| e.to_string())?;
    }
    insert_schedule(conn, task_id, date, slot_id, position_id, person_id, Some(base_pid))
        .map_err(|e| e.to_string())?;
    Ok(())
}

pub fn remove_cover(
    conn: &Connection,
    task_id: i64,
    date: &str,
    position_id: i64,
) -> rusqlite::Result<usize> {
    conn.execute(
        "DELETE FROM schedules WHERE task_id=?1 AND date=?2 AND position_id=?3 \
         AND cover_of IS NOT NULL",
        params![task_id, date, position_id],
    )
}

pub fn repair_orphan_covers(conn: &Connection) -> rusqlite::Result<(i64, i64)> {
    let mut removed = 0i64;
    let mut promoted = 0i64;
    let rows: Vec<(i64, i64, String, i64, i64, i64)> = {
        let mut st = conn.prepare(
            "SELECT id, task_id, date, position_id, person_id, cover_of FROM schedules \
             WHERE cover_of IS NOT NULL",
        )?;
        let it = st.query_map([], |r| {
            Ok((
                r.get(0)?,
                r.get(1)?,
                r.get(2)?,
                r.get(3)?,
                r.get(4)?,
                r.get(5)?,
            ))
        })?;
        let mut v = Vec::new();
        for x in it {
            v.push(x?);
        }
        v
    };
    for (id, task_id, date, position_id, _person_id, cover_of) in rows {
        let base: i64 = conn.query_row(
            "SELECT COUNT(*) FROM schedules WHERE task_id=?1 AND date=?2 AND position_id=?3 \
             AND person_id=?4 AND cover_of IS NULL",
            params![task_id, date, position_id, cover_of],
            |r| r.get(0),
        )?;
        if base > 0 {
            continue;
        }
        let other: i64 = conn.query_row(
            "SELECT COUNT(*) FROM schedules WHERE task_id=?1 AND date=?2 AND position_id=?3 \
             AND cover_of IS NULL",
            params![task_id, date, position_id],
            |r| r.get(0),
        )?;
        if other > 0 {
            conn.execute("DELETE FROM schedules WHERE id=?1", params![id])?;
            removed += 1;
        } else {
            conn.execute("UPDATE schedules SET cover_of=NULL WHERE id=?1", params![id])?;
            promoted += 1;
        }
    }
    Ok((removed, promoted))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn db() -> Connection {
        let c = Connection::open_in_memory().unwrap();
        crate::db::init_conn(&c).unwrap();
        crate::db::invalidate_kinds();
        c
    }

    /// 建 1 名单 / n 人 / 1 任务 / 1 时段 / 1 岗位（无权限要求）
    fn setup(c: &Connection, persons: &[&str]) -> i64 {
        c.execute("INSERT INTO rosters(id,name) VALUES(1,'R')", []).unwrap();
        for (i, n) in persons.iter().enumerate() {
            c.execute(
                "INSERT INTO persons(id,roster_id,name,code,perm_ids,status) VALUES(?1,1,?2,?3,'[]','active')",
                params![i as i64 + 1, n, format!("C{:03}", i + 1)],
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
            "INSERT INTO positions(id,slot_id,name,perm_id,perm_ids) VALUES(1,1,'值班长',NULL,'[]')",
            [],
        )
        .unwrap();
        1
    }

    #[test]
    fn time_parsing_and_ranges() {
        assert_eq!(tomin("00:00"), 0);
        assert_eq!(tomin("08:30"), 510);
        assert_eq!(tomin("24:00"), 1440);
        let s = Slot { id: 1, task_id: 1, idx: 0, start: "22:00".into(), end: "24:00".into(), positions: vec![] };
        assert_eq!(slot_range(&s), (1320, 1440));
    }

    #[test]
    fn overlap_semantics() {
        assert!(overlaps(("08:00", "16:00"), ("12:00", "14:00")));
        assert!(overlaps(("12:00", "14:00"), ("08:00", "16:00")));
        assert!(!overlaps(("08:00", "16:00"), ("16:00", "24:00"))); // 相邻不算重叠
        assert!(!overlaps(("00:00", "08:00"), ("08:00", "16:00")));
        assert!(!overlaps(("22:00", "24:00"), ("00:00", "06:00")));
    }

    #[test]
    fn ids_roundtrip() {
        assert_eq!(loads_ids("[]"), Vec::<i64>::new());
        assert_eq!(loads_ids("[1,2,3]"), vec![1, 2, 3]);
        assert_eq!(dumps_ids(&[4, 5]), "[4,5]");
        assert_eq!(loads_ids(&dumps_ids(&[7, 8, 9])), vec![7, 8, 9]);
        assert_eq!(loads_ids("坏数据"), Vec::<i64>::new());
    }

    #[test]
    fn months_back_edges() {
        assert_eq!(months_back("2026-01-15", 1), "2025-12-15");
        assert_eq!(months_back("2026-03-31", 1), "2026-02-28"); // 无 31 号退到 28
        assert_eq!(months_back("2026-05-10", 0), "2026-05-10");
        assert_eq!(months_back("不是日期", 3), "不是日期");
    }

    #[test]
    fn kinds_weights_and_absent() {
        let c = db();
        let k = Kinds::load(&c);
        assert_eq!(k.norm(Some("normal")), "normal");
        assert_eq!(k.norm(Some("不存在")), "normal");
        assert_eq!(k.norm(None), "normal");
        assert_eq!(k.weight(Some("normal")), 1.0);
        assert!((k.weight(Some("a")) - 0.8).abs() < 1e-9);
        assert!((k.weight(Some("b")) - 0.5).abs() < 1e-9);
        assert_eq!(k.weight(Some("absent")), 0.0);
        assert!(!k.absent(Some("normal")));
        assert!(k.absent(Some("a")));
        assert_eq!(k.label(Some("b")), "病假");
    }

    #[test]
    fn person_total_sums_scores() {
        let mut m: ScoreMap = HashMap::new();
        m.insert(1, (HashMap::new(), 2.5));
        assert!((person_total(&m, 1) - 2.5).abs() < 1e-9);
        assert_eq!(person_total(&m, 99), 0.0);
    }

    #[test]
    fn perm_ok_requires_all() {
        let p = Person {
            id: 1, roster_id: 1, name: "A".into(), code: "".into(), phone: "".into(),
            category_id: None, perm_ids: vec![1, 2], preferred_perm_id: None,
            remark: "".into(), status: "active".into(), deleted_at: None,
        };
        let no_need = Position { id: 1, slot_id: 1, name: "x".into(), perm_id: None, perm_ids: vec![], only_days: String::new() };
        assert!(perm_ok(&p, &no_need));
        let need_both = Position { id: 2, slot_id: 1, name: "x".into(), perm_id: None, perm_ids: vec![1, 2], only_days: String::new() };
        assert!(perm_ok(&p, &need_both));
        let need_three = Position { id: 3, slot_id: 1, name: "x".into(), perm_id: None, perm_ids: vec![1, 2, 3], only_days: String::new() };
        assert!(!perm_ok(&p, &need_three));
        let legacy = Position { id: 4, slot_id: 1, name: "x".into(), perm_id: Some(2), perm_ids: vec![], only_days: String::new() };
        assert!(perm_ok(&p, &legacy));
    }

    #[test]
    fn generate_month_fills_every_day() {
        let c = db();
        let tid = setup(&c, &["张三", "李四"]);
        let v = generate_month(&c, tid, 2026, 1, None, false).unwrap();
        assert!(v.is_object());
        let n: i64 = c
            .query_row("SELECT COUNT(*) FROM schedules WHERE task_id=1", [], |r| r.get(0))
            .unwrap();
        assert_eq!(n, 31, "一月应排满 31 天");
        let distinct: i64 = c
            .query_row("SELECT COUNT(DISTINCT person_id) FROM schedules", [], |r| r.get(0))
            .unwrap();
        assert_eq!(distinct, 2, "两个人应都被用到");
        // 每天恰好一条
        let bad: i64 = c
            .query_row(
                "SELECT COUNT(*) FROM (SELECT date, COUNT(*) n FROM schedules GROUP BY date HAVING n<>1)",
                [], |r| r.get(0),
            )
            .unwrap();
        assert_eq!(bad, 0);
    }

    #[test]
    fn generate_month_incremental_keeps_earlier_days() {
        let c = db();
        let tid = setup(&c, &["张三", "李四"]);
        generate_month(&c, tid, 2026, 1, None, false).unwrap();
        let first: i64 = c
            .query_row(
                "SELECT person_id FROM schedules WHERE date='2026-01-01'",
                [], |r| r.get(0),
            )
            .unwrap();
        generate_month(&c, tid, 2026, 1, Some("2026-01-15"), false).unwrap();
        let after: i64 = c
            .query_row(
                "SELECT person_id FROM schedules WHERE date='2026-01-01'",
                [], |r| r.get(0),
            )
            .unwrap();
        assert_eq!(first, after, "增量排班不应动 start_date 之前的班");
        let n: i64 = c
            .query_row("SELECT COUNT(*) FROM schedules", [], |r| r.get(0))
            .unwrap();
        assert_eq!(n, 31);
    }

    #[test]
    fn generate_month_rejects_empty_roster() {
        let c = db();
        let tid = setup(&c, &[]);
        let e = generate_month(&c, tid, 2026, 1, None, false).unwrap_err();
        assert!(e.contains("名单为空"), "{}", e);
    }

    #[test]
    fn apply_and_remove_cover() {
        let c = db();
        let tid = setup(&c, &["张三", "李四"]);
        generate_month(&c, tid, 2026, 1, None, false).unwrap();
        let date = "2026-01-10";
        let base: i64 = c
            .query_row(
                "SELECT person_id FROM schedules WHERE date=?1 AND cover_of IS NULL",
                params![date], |r| r.get(0),
            )
            .unwrap();
        let other = if base == 1 { 2 } else { 1 };

        // 本人顶自己 -> 报错
        assert!(apply_cover(&c, tid, date, 1, base).unwrap_err().contains("本人"));

        // 正常顶班
        apply_cover(&c, tid, date, 1, other).unwrap();
        let n: i64 = c
            .query_row(
                "SELECT COUNT(*) FROM schedules WHERE date=?1 AND person_id=?2 AND cover_of=?3",
                params![date, other, base], |r| r.get(0),
            )
            .unwrap();
        assert_eq!(n, 1);

        // 不在岗的人不能顶班
        c.execute(
            "INSERT INTO attendance(person_id,date,kind) VALUES(?1,?2,'a')",
            params![base, date],
        )
        .unwrap();
        let e = apply_cover(&c, tid, date, 1, base).unwrap_err();
        assert!(e.contains("不在岗") || e.contains("本人"), "{}", e);

        // 撤销顶班
        remove_cover(&c, tid, date, 1).unwrap();
        let n: i64 = c
            .query_row("SELECT COUNT(*) FROM schedules WHERE cover_of IS NOT NULL", [], |r| r.get(0))
            .unwrap();
        assert_eq!(n, 0);
    }

    #[test]
    fn daily_busy_and_conflict() {
        let c = db();
        let tid = setup(&c, &["张三", "李四"]);
        generate_month(&c, tid, 2026, 1, None, false).unwrap();
        let busy = load_day_busy(&c, "2026-01-10").unwrap();
        assert!(!busy.is_empty(), "当天应有人处于忙碌");
        let (pid, ivs) = busy.iter().next().unwrap();
        assert!(!ivs.is_empty());
        // 同一人同时段 -> 冲突（单班模式）
        let b = &ivs[0];
        assert!(has_conflict(ivs, &b.start, &b.end, None, false));
        // 排除自己那条 -> 不算冲突
        assert!(!has_conflict(ivs, &b.start, &b.end, Some((b.task_id, b.position_id)), false));
        // 时段之间有间隔的人也应有记录
        assert!(busy.contains_key(pid));
    }

    fn set_staffing(c: &Connection, mode: &str, sw: bool, sh: bool) {
        c.execute(
            "UPDATE tasks SET staffing_mode=?1, skip_weekend=?2, skip_holiday=?3 WHERE id=1",
            params![mode, sw as i64, sh as i64],
        )
        .unwrap();
    }

    #[test]
    fn workdays_mode_skips_weekends() {
        let c = db();
        let tid = setup(&c, &["张三", "李四"]);
        set_staffing(&c, "workdays", false, false);
        let v = generate_month(&c, tid, 2027, 1, None, false).unwrap();
        assert_eq!(v["days"], 21, "2027-01 工作日 21 天");
        assert_eq!(v["skipped_count"], 10, "周末 10 天");
        let n: i64 = c.query_row("SELECT COUNT(*) FROM schedules", [], |r| r.get(0)).unwrap();
        assert_eq!(n, 21);
        // 周六无排班（2027-01-02 是周六）
        let w: i64 = c
            .query_row("SELECT COUNT(*) FROM schedules WHERE date='2027-01-02'", [], |r| r.get(0))
            .unwrap();
        assert_eq!(w, 0);
    }

    #[test]
    fn off_holiday_mode_skips_holidays_only() {
        let c = db();
        let tid = setup(&c, &["张三", "李四"]);
        crate::calendar::seed_bundled(&c).unwrap();
        set_staffing(&c, "off_holiday", false, false);
        let v = generate_month(&c, tid, 2026, 10, None, false).unwrap();
        // 2026-10 国庆 7 天停排（周末照排）
        assert!(v["skipped_count"].as_i64().unwrap() >= 7);
        let n: i64 = c.query_row("SELECT COUNT(*) FROM schedules WHERE date LIKE '2026-10-0%' AND date IN ('2026-10-01','2026-10-02','2026-10-03')", [], |r| r.get(0)).unwrap();
        assert_eq!(n, 0);
    }

    #[test]
    fn dry_run_does_not_write() {
        let c = db();
        let tid = setup(&c, &["张三", "李四"]);
        set_staffing(&c, "workdays", false, false);
        let v = generate_month(&c, tid, 2027, 1, None, true).unwrap();
        assert_eq!(v["dry_run"], true);
        assert_eq!(v["days"], 21);
        let n: i64 = c.query_row("SELECT COUNT(*) FROM schedules", [], |r| r.get(0)).unwrap();
        assert_eq!(n, 0, "预览不应写库");
    }

    #[test]
    fn custom_mode_respects_flags() {
        let c = db();
        let tid = setup(&c, &["张三"]);
        set_staffing(&c, "custom", true, false);
        let v = generate_month(&c, tid, 2027, 1, None, false).unwrap();
        assert_eq!(v["days"], 21, "只跳过周末");
        set_staffing(&c, "custom", false, true);
        crate::calendar::seed_bundled(&c).unwrap();
        let v = generate_month(&c, tid, 2026, 10, None, true).unwrap();
        assert!(v["skipped_count"].as_i64().unwrap() >= 7, "跳过国庆");
    }

    #[test]
    fn rotation_cycle_staggers_people() {
        let c = db();
        let tid = setup(&c, &["甲", "乙", "丙"]);
        c.execute(
            "UPDATE tasks SET rotation_mode='cycle', rotation_work=1, rotation_rest=2, rotation_anchor='2026-01-01' WHERE id=1",
            [],
        )
        .unwrap();
        let t = load_task(&c, tid).unwrap().unwrap();
        // 第 0 人：上1休2，1/1 上班、1/2 1/3 休、1/4 上班
        assert!(t.rotation_ok("2026-01-01", 0));
        assert!(!t.rotation_ok("2026-01-02", 0));
        assert!(!t.rotation_ok("2026-01-03", 0));
        assert!(t.rotation_ok("2026-01-04", 0));
        // 第 1 人错峰：1/1 休、1/3 上班
        assert!(!t.rotation_ok("2026-01-01", 1));
        assert!(t.rotation_ok("2026-01-03", 1));
    }

    #[test]
    fn periods_override_staffing() {
        let c = db();
        let tid = setup(&c, &["甲", "乙"]);
        set_staffing(&c, "workdays", false, false);
        // 2027-01-02/03 是周末，用特殊时段改为全年无休
        c.execute(
            "INSERT INTO staffing_periods(task_id,start_date,end_date,staffing_mode,note) VALUES(1,'2027-01-02','2027-01-03','all_days','旺季')",
            [],
        )
        .unwrap();
        let v = generate_month(&c, tid, 2027, 1, None, false).unwrap();
        // 周末 10 天 - 2 天 = 8 天停排
        assert_eq!(v["skipped_count"], 8, "{}", v);
        let n: i64 = c
            .query_row("SELECT COUNT(*) FROM schedules WHERE date IN ('2027-01-02','2027-01-03')", [], |r| r.get(0))
            .unwrap();
        assert!(n > 0, "特殊时段内应正常排班");
    }

    #[test]
    fn only_days_position_staffed_on_holidays() {
        let c = db();
        let tid = setup(&c, &["甲", "乙"]);
        c.execute(
            "INSERT INTO positions(id,slot_id,name,perm_id,perm_ids,only_days) VALUES(2,1,'加强岗',NULL,'[]','holiday')",
            [],
        )
        .unwrap();
        crate::calendar::seed_bundled(&c).unwrap();
        generate_month(&c, tid, 2026, 10, None, false).unwrap();
        let hol: i64 = c
            .query_row("SELECT COUNT(*) FROM schedules WHERE position_id=2 AND date='2026-10-01'", [], |r| r.get(0))
            .unwrap();
        let nor: i64 = c
            .query_row("SELECT COUNT(*) FROM schedules WHERE position_id=2 AND date='2026-10-08'", [], |r| r.get(0))
            .unwrap();
        assert_eq!(hol, 1, "节假日应安排加强岗");
        assert_eq!(nor, 0, "普通日不排加强岗");
    }

    fn setup_three_slots(c: &Connection) -> i64 {
        let tid = setup(c, &["甲", "乙", "丙", "丁"]);
        for (idx, (st, en)) in [("08:00", "16:00"), ("16:00", "24:00")].iter().enumerate() {
            c.execute(
                "INSERT INTO slots(task_id,idx,start,\"end\") VALUES(1,?1,?2,?3)",
                params![(idx + 1) as i64, st, en],
            )
            .unwrap();
            let sid = c.last_insert_rowid();
            c.execute(
                "INSERT INTO positions(slot_id,name,perm_id,perm_ids,only_days) VALUES(?1,'岗',NULL,'[]','')",
                params![sid],
            )
            .unwrap();
        }
        tid
    }

    #[test]
    fn shift_cycle_covers_three_shifts_each_day() {
        let c = db();
        let tid = setup_three_slots(&c);
        c.execute(
            "UPDATE tasks SET rotation_mode='shift_cycle', rotation_work=2, rotation_rest=2, rotation_groups=4, rotation_anchor='2026-01-01' WHERE id=1",
            [],
        )
        .unwrap();
        let t = load_task(&c, tid).unwrap().unwrap();
        let ids: Vec<i64> = t.slots.iter().map(|s| s.id).collect();
        assert_eq!(ids.len(), 3);
        for day in 0..8 {
            let date = format!("2026-01-{:02}", day + 1);
            let mut only = Vec::new();
            let mut rest = 0;
            for g in 0..4 {
                match t.rotation_state_with_len(&date, g, 4, &ids) {
                    RotState::Only(sid) => only.push(sid),
                    RotState::Rest => rest += 1,
                    RotState::Any => panic!("班次轮换不应出现任意班次"),
                }
            }
            assert_eq!(rest, 1, "{} 应恰好 1 组休息", date);
            only.sort();
            let mut want = ids.clone();
            want.sort();
            assert_eq!(only, want, "{} 三个班次应各有一组", date);
        }
    }

    #[test]
    fn fixed_shift_keeps_group_on_same_slot() {
        let c = db();
        let tid = setup_three_slots(&c);
        c.execute(
            "UPDATE tasks SET rotation_mode='fixed_shift' WHERE id=1",
            [],
        )
        .unwrap();
        let t = load_task(&c, tid).unwrap().unwrap();
        let ids: Vec<i64> = t.slots.iter().map(|s| s.id).collect();
        for g in 0..4 {
            let a = t.rotation_state_with_len("2026-03-01", g, 4, &ids);
            let b = t.rotation_state_with_len("2026-03-20", g, 4, &ids);
            if let RotState::Only(sid) = a {
                assert_eq!(Some(sid), Some(ids[(g % 3) as usize]), "固定班别时段应固定");
            }
            if let RotState::Only(sid) = b {
                assert_eq!(Some(sid), Some(ids[(g % 3) as usize]));
            }
        }
    }

    #[test]
    fn boost_positions_created_and_staffed_on_holidays() {
        let c = db();
        let tid = setup(&c, &["甲", "乙"]);
        crate::calendar::seed_bundled(&c).unwrap();
        let r = crate::handlers::add_boost_positions(
            &c,
            tid,
            &json!({"scope": "holiday", "count": 1}),
        );
        assert!(r.is_ok());
        let n: i64 = c
            .query_row("SELECT COUNT(*) FROM positions WHERE only_days='holiday'", [], |r| r.get(0))
            .unwrap();
        assert_eq!(n, 1);
        // 重复添加应跳过
        let _ = crate::handlers::add_boost_positions(&c, tid, &json!({"scope": "holiday"}));
        let n2: i64 = c
            .query_row("SELECT COUNT(*) FROM positions WHERE only_days='holiday'", [], |r| r.get(0))
            .unwrap();
        assert_eq!(n2, 1, "重复添加不应产生重复岗位");
        generate_month(&c, tid, 2026, 10, None, false).unwrap();
        let boost_id: i64 = c
            .query_row("SELECT id FROM positions WHERE only_days='holiday'", [], |r| r.get(0))
            .unwrap();
        let hol: i64 = c
            .query_row("SELECT COUNT(*) FROM schedules WHERE position_id=?1 AND date='2026-10-01'", params![boost_id], |r| r.get(0))
            .unwrap();
        let nor: i64 = c
            .query_row("SELECT COUNT(*) FROM schedules WHERE position_id=?1 AND date='2026-10-08'", params![boost_id], |r| r.get(0))
            .unwrap();
        assert_eq!(hol, 1);
        assert_eq!(nor, 0);
    }

    #[test]
    fn repair_orphan_covers_demotes_or_deletes() {
        let c = db();
        setup(&c, &["张三"]);
        // 造一条悬空顶班：cover_of=999 不存在
        c.execute(
            "INSERT INTO schedules(task_id,date,slot_id,position_id,person_id,cover_of) VALUES(1,'2026-02-01',1,1,1,999)",
            [],
        )
        .unwrap();
        let (deleted, promoted) = repair_orphan_covers(&c).unwrap();
        assert_eq!(deleted + promoted, 1);
        let n: i64 = c
            .query_row("SELECT COUNT(*) FROM schedules", [], |r| r.get(0))
            .unwrap();
        assert!(n <= 1);
    }
}
