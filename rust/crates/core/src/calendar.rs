//! 日历：工作日 / 周末 / 法定节假日 / 调休上班。
//!
//! 只把“例外”存进 `calendar_days`；其余按周末规则实时推算。
//! 支持三种周末模式：`sat_sun`（固定周六日）、`alt`（大小周）、`none`（无周末）。

use chrono::{Datelike, Duration, NaiveDate};
use rusqlite::{params, Connection};
use serde_json::{json, Value};
use std::collections::{HashMap, HashSet};

pub const K_WORKDAY: &str = "workday";
pub const K_WEEKEND: &str = "weekend";
pub const K_HOLIDAY: &str = "holiday";
pub const K_MAKEUP: &str = "makeup";

pub fn valid_kind(k: &str) -> bool {
    matches!(k, K_WORKDAY | K_WEEKEND | K_HOLIDAY | K_MAKEUP)
}

pub fn kind_label(k: &str) -> &'static str {
    match k {
        K_WEEKEND => "周末",
        K_HOLIDAY => "节假日",
        K_MAKEUP => "调休上班",
        _ => "工作日",
    }
}

#[derive(Clone, Debug)]
pub struct DayInfo {
    pub date: String,
    pub kind: String,
    pub name: String,
    pub source: String,
}

impl DayInfo {
    pub fn to_json(&self) -> Value {
        json!({
            "date": self.date,
            "kind": self.kind,
            "kind_label": kind_label(&self.kind),
            "name": self.name,
            "source": self.source,
            "is_workday": self.kind == K_WORKDAY || self.kind == K_MAKEUP,
        })
    }
}

#[derive(Clone, Copy, PartialEq)]
pub enum Mode {
    SatSun,
    Alt,
    None,
}

pub struct Resolver {
    mode: Mode,
    weekend_days: HashSet<u32>,
    alt_anchor: NaiveDate,
    overrides: HashMap<String, (String, String, String)>,
    pub weight_by_daytype: bool,
    pub weekend_weight: f64,
    pub holiday_weight: f64,
    pub night_weight: f64,
    night_start: i64,
    night_end: i64,
}

fn fmt(d: NaiveDate) -> String {
    d.format("%Y-%m-%d").to_string()
}

impl Resolver {
    pub fn load(conn: &Connection, start: Option<&str>, end: Option<&str>) -> Self {
        let mode = match crate::db::get_setting_uncached(conn, "weekend_mode").trim() {
            "alt" => Mode::Alt,
            "none" => Mode::None,
            _ => Mode::SatSun,
        };
        let weekend_days = crate::db::get_setting_uncached(conn, "weekend_days")
            .split(',')
            .filter_map(|x| x.trim().parse::<u32>().ok())
            .filter(|x| (1..=7).contains(x))
            .collect();
        let alt_anchor = NaiveDate::parse_from_str(
            crate::db::get_setting_uncached(conn, "alt_anchor").trim(),
            "%Y-%m-%d",
        )
        .unwrap_or_else(|_| NaiveDate::from_ymd_opt(2026, 1, 5).unwrap());
        let t = crate::db::get_setting_uncached(conn, "weight_by_daytype");
        let weight_by_daytype = matches!(
            t.trim().to_ascii_lowercase().as_str(),
            "1" | "true" | "yes" | "on"
        );
        let weekend_weight = crate::db::get_setting_uncached(conn, "weekend_weight")
            .trim()
            .parse::<f64>()
            .unwrap_or(1.5);
        let holiday_weight = crate::db::get_setting_uncached(conn, "holiday_weight")
            .trim()
            .parse::<f64>()
            .unwrap_or(2.0);
        let night_weight = crate::db::get_setting_uncached(conn, "night_weight")
            .trim()
            .parse::<f64>()
            .unwrap_or(1.0);
        let night_start = hhmm_to_min(&crate::db::get_setting_uncached(conn, "night_start")).unwrap_or(22 * 60);
        let night_end = hhmm_to_min(&crate::db::get_setting_uncached(conn, "night_end")).unwrap_or(6 * 60);

        let mut overrides = HashMap::new();
        let sql = if start.is_some() && end.is_some() {
            "SELECT date, kind, name, source FROM calendar_days WHERE date>=?1 AND date<=?2"
                .to_string()
        } else {
            "SELECT date, kind, name, source FROM calendar_days".to_string()
        };
        let mut st = match conn.prepare(&sql) {
            Ok(x) => x,
            Err(_) => {
                return Self {
                    mode,
                    weekend_days,
                    alt_anchor,
                    overrides,
                    weight_by_daytype,
                    weekend_weight,
                    holiday_weight,
                    night_weight,
                    night_start,
                    night_end,
                }
            }
        };
        let rows = match (start, end) {
            (Some(s), Some(e)) => st.query_map(params![s, e], row_tuple),
            _ => st.query_map([], row_tuple),
        };
        if let Ok(it) = rows {
            for x in it.flatten() {
                let (d, k, n, src): (String, String, String, String) = x;
                overrides.insert(d, (k, n, src));
            }
        }
        Self {
            mode,
            weekend_days,
            alt_anchor,
            overrides,
            weight_by_daytype,
            weekend_weight,
            holiday_weight,
            night_weight,
            night_start,
            night_end,
        }
    }

    fn small_week(&self, d: NaiveDate) -> bool {
        let monday = d - Duration::days(d.weekday().num_days_from_monday() as i64);
        let days = (monday - self.alt_anchor).num_days();
        // 以锚点所在周为“小周”，之后每两周交替
        (days.div_euclid(7)).rem_euclid(2) == 0
    }

    fn default_kind(&self, d: NaiveDate) -> &'static str {
        let iso = d.weekday().number_from_monday(); // 1=Mon .. 7=Sun
        match self.mode {
            Mode::None => K_WORKDAY,
            Mode::SatSun => {
                if self.weekend_days.contains(&iso) {
                    K_WEEKEND
                } else {
                    K_WORKDAY
                }
            }
            Mode::Alt => {
                if iso == 6 {
                    if self.small_week(d) {
                        K_WORKDAY
                    } else {
                        K_WEEKEND
                    }
                } else if iso == 7 {
                    K_WEEKEND
                } else {
                    K_WORKDAY
                }
            }
        }
    }

    pub fn info(&self, date: &str) -> DayInfo {
        if let Some((k, n, src)) = self.overrides.get(date) {
            return DayInfo {
                date: date.to_string(),
                kind: k.clone(),
                name: n.clone(),
                source: src.clone(),
            };
        }
        let kind = NaiveDate::parse_from_str(date, "%Y-%m-%d")
            .map(|d| self.default_kind(d))
            .unwrap_or(K_WORKDAY);
        DayInfo {
            date: date.to_string(),
            kind: kind.to_string(),
            name: String::new(),
            source: "rule".to_string(),
        }
    }

    /// 统计分组：工作日（含调休上班）/ 周末 / 节假日
    pub fn group(&self, date: &str) -> &'static str {
        match self.info(date).kind.as_str() {
            K_WEEKEND => "weekend",
            K_HOLIDAY => "holiday",
            _ => "workday",
        }
    }

    pub fn day_weight(&self, date: &str) -> f64 {
        if !self.weight_by_daytype {
            return 1.0;
        }
        match self.info(date).kind.as_str() {
            K_WEEKEND => self.weekend_weight,
            K_HOLIDAY => self.holiday_weight,
            _ => 1.0,
        }
    }

    /// 是否与夜班时段（默认 22:00–06:00）有重叠。
    pub fn is_night(&self, start: &str, end: &str) -> bool {
        let a = match hhmm_to_min(start) {
            Some(v) => v,
            None => return false,
        };
        let mut b = match hhmm_to_min(end) {
            Some(v) => v,
            None => return false,
        };
        if b <= a {
            b = a + 1;
        }
        let segs: Vec<(i64, i64)> = if self.night_start == self.night_end {
            vec![]
        } else if self.night_start < self.night_end {
            vec![(self.night_start, self.night_end)]
        } else {
            vec![(self.night_start, 1440), (0, self.night_end)]
        };
        segs.iter().any(|(x, y)| a < *y && *x < b)
    }

    /// 综合系数 = 日期系数 × 夜班系数（按任务覆盖优先）。
    pub fn multiplier(
        &self,
        tw: Option<&TaskWeights>,
        date: &str,
        start: &str,
        end: &str,
    ) -> f64 {
        let day = match tw {
            Some(w) if w.mode == "custom" => match self.info(date).kind.as_str() {
                K_WEEKEND => w.weekend_weight.unwrap_or(self.weekend_weight),
                K_HOLIDAY => w.holiday_weight.unwrap_or(self.holiday_weight),
                _ => 1.0,
            },
            _ => self.day_weight(date),
        };
        let nw = tw
            .and_then(|w| w.night_weight)
            .unwrap_or(self.night_weight)
            .max(0.0);
        let night = if (nw - 1.0).abs() > 1e-9 && self.is_night(start, end) {
            nw
        } else {
            1.0
        };
        day * night
    }
}

pub fn hhmm_to_min(t: &str) -> Option<i64> {
    let t = t.trim();
    if t == "24:00" {
        return Some(1440);
    }
    let mut it = t.split(':');
    let h: i64 = it.next()?.trim().parse().ok()?;
    let m: i64 = it.next().unwrap_or("0").trim().parse().ok()?;
    if !(0..=24).contains(&h) || !(0..=59).contains(&m) {
        return None;
    }
    Some(h * 60 + m)
}

/// 排班表的计分覆盖。
#[derive(Clone, Debug)]
pub struct TaskWeights {
    pub mode: String,
    pub weekend_weight: Option<f64>,
    pub holiday_weight: Option<f64>,
    pub night_weight: Option<f64>,
}

pub fn load_task_weights(conn: &Connection) -> HashMap<i64, TaskWeights> {
    let mut out = HashMap::new();
    let mut st = match conn.prepare(
        "SELECT id, COALESCE(weight_mode,'inherit'), weekend_weight, holiday_weight, night_weight FROM tasks",
    ) {
        Ok(x) => x,
        Err(_) => return out,
    };
    let it = st.query_map([], |r| {
        Ok((
            r.get::<_, i64>(0)?,
            TaskWeights {
                mode: r.get::<_, String>(1)?,
                weekend_weight: r.get::<_, Option<f64>>(2)?,
                holiday_weight: r.get::<_, Option<f64>>(3)?,
                night_weight: r.get::<_, Option<f64>>(4)?,
            },
        ))
    });
    if let Ok(it) = it {
        for x in it.flatten() {
            out.insert(x.0, x.1);
        }
    }
    out
}

fn row_tuple(r: &rusqlite::Row) -> rusqlite::Result<(String, String, String, String)> {
    Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?))
}

/// 某年的所有日期（用于日历页）
pub fn year_dates(year: i32) -> Vec<String> {
    let mut out = Vec::new();
    let mut d = match NaiveDate::from_ymd_opt(year, 1, 1) {
        Some(x) => x,
        None => return out,
    };
    while d.year() == year {
        out.push(fmt(d));
        d += Duration::days(1);
    }
    out
}

pub fn month_dates(year: i32, month: u32) -> Vec<String> {
    let mut out = Vec::new();
    let mut d = match NaiveDate::from_ymd_opt(year, month, 1) {
        Some(x) => x,
        None => return out,
    };
    while d.month() == month && d.year() == year {
        out.push(fmt(d));
        d += Duration::days(1);
    }
    out
}

/// 某排班表在指定日期段内的“特殊时段”覆盖（staffing_mode）。后设置的时段覆盖前面的。
pub fn period_modes(
    conn: &Connection,
    task_id: i64,
    start: &str,
    end: &str,
) -> HashMap<String, String> {
    let mut out = HashMap::new();
    let mut st = match conn.prepare(
        "SELECT start_date, end_date, staffing_mode FROM staffing_periods \
         WHERE task_id=?1 AND end_date>=?2 AND start_date<=?3 ORDER BY start_date, id",
    ) {
        Ok(x) => x,
        Err(_) => return out,
    };
    let it = st.query_map(params![task_id, start, end], |r| {
        Ok((
            r.get::<_, String>(0)?,
            r.get::<_, String>(1)?,
            r.get::<_, String>(2)?,
        ))
    });
    let rows: Vec<(String, String, String)> = match it {
        Ok(it) => it.flatten().collect(),
        Err(_) => return out,
    };
    for (a, b, mode) in rows {
        let start_d = match parse_date(&a) {
            Some(x) => x,
            None => continue,
        };
        let end_d = match parse_date(&b) {
            Some(x) => x,
            None => continue,
        };
        let lo = start_d.max(parse_date(start).unwrap_or(start_d));
        let hi = end_d.min(parse_date(end).unwrap_or(end_d));
        let mut d = lo;
        while d <= hi {
            out.insert(fmt(d), mode.clone());
            d += Duration::days(1);
        }
    }
    out
}

pub fn period_mode(conn: &Connection, task_id: i64, date: &str) -> Option<String> {
    period_modes(conn, task_id, date, date).get(date).cloned()
}

pub fn list(conn: &Connection, year: i32, month: Option<u32>) -> Result<Vec<DayInfo>, String> {
    let dates: Vec<String> = match month {
        Some(m) => month_dates(year, m),
        None => year_dates(year),
    };
    let r = Resolver::load(
        conn,
        dates.first().map(|s| s.as_str()),
        dates.last().map(|s| s.as_str()),
    );
    Ok(dates.iter().map(|d| r.info(d)).collect())
}

pub struct PresetDay {
    pub date: String,
    pub name: String,
    pub is_off: bool,
}

fn parse_date(s: &str) -> Option<NaiveDate> {
    NaiveDate::parse_from_str(s.trim(), "%Y-%m-%d").ok()
}

/// 解析 holiday-cn 格式：`{"year":...,"days":[{"name","date","isOffDay"}]}`
pub fn parse_preset(text: &str) -> Result<Vec<PresetDay>, String> {
    let v: Value = serde_json::from_str(text).map_err(|e| format!("JSON 解析失败: {e}"))?;
    let days = v
        .get("days")
        .and_then(|x| x.as_array())
        .ok_or_else(|| "缺少 days 数组".to_string())?;
    let mut out = Vec::new();
    for d in days {
        let date = d
            .get("date")
            .and_then(|x| x.as_str())
            .filter(|s| parse_date(s).is_some())
            .ok_or_else(|| "存在非法日期".to_string())?;
        out.push(PresetDay {
            date: date.to_string(),
            name: d
                .get("name")
                .and_then(|x| x.as_str())
                .unwrap_or("")
                .to_string(),
            is_off: d.get("isOffDay").and_then(|x| x.as_bool()).unwrap_or(true),
        });
    }
    Ok(out)
}

/// 内置数据（离线回退/初始化）。
pub fn bundled_preset(year: i32) -> Option<Vec<PresetDay>> {
    bundled(year).and_then(|t| parse_preset(t).ok())
}

fn bundled(year: i32) -> Option<&'static str> {
    match year {
        2025 => Some(include_str!("../assets/holidays-2025.json")),
        2026 => Some(include_str!("../assets/holidays-2026.json")),
        _ => None,
    }
}

/// 应用节假日数据。`month` 为空表示整年。自定义(source=custom)永远不被覆盖。
pub fn apply_preset(
    conn: &Connection,
    days: &[PresetDay],
    year: i32,
    month: Option<u32>,
) -> Result<(i64, i64, i64), String> {
    let mut applied = 0i64;
    let mut cleared = 0i64;
    let mut skipped = 0i64;
    for d in days {
        let nd = match parse_date(&d.date) {
            Some(x) => x,
            None => continue,
        };
        if nd.year() != year {
            continue;
        }
        if let Some(m) = month {
            if nd.month() != m {
                continue;
            }
        }
        let src: Option<String> = conn
            .query_row(
                "SELECT source FROM calendar_days WHERE date=?1",
                params![d.date],
                |r| r.get(0),
            )
            .ok();
        if src.as_deref() == Some("custom") {
            skipped += 1;
            continue;
        }
        let kind = if d.is_off { K_HOLIDAY } else { K_MAKEUP };
        conn.execute(
            "INSERT INTO calendar_days(date,kind,name,source,note) VALUES(?1,?2,?3,'preset','') \
             ON CONFLICT(date) DO UPDATE SET kind=excluded.kind, name=excluded.name, source='preset' \
             WHERE calendar_days.source<>'custom'",
            params![d.date, kind, d.name],
        )
        .map_err(|e| e.to_string())?;
        applied += 1;
        cleared += 0;
    }
    Ok((applied, cleared, skipped))
}

/// 启动时若某年没有任何 preset 数据，则用内置文件初始化。
pub fn seed_bundled(conn: &Connection) -> rusqlite::Result<()> {
    for year in [2025, 2026] {
        let n: i64 = conn
            .query_row(
                "SELECT COUNT(*) FROM calendar_days WHERE source='preset' AND substr(date,1,4)=?1",
                params![format!("{:04}", year)],
                |r| r.get(0),
            )
            .unwrap_or(0);
        if n > 0 {
            continue;
        }
        if let Some(text) = bundled(year) {
            if let Ok(days) = parse_preset(text) {
                let _ = apply_preset(conn, &days, year, None);
            }
        }
    }
    Ok(())
}

/// 从网络拉取某年数据。
pub fn fetch_preset(conn: &Connection, year: i32) -> Result<Vec<PresetDay>, String> {
    let tpl = crate::db::get_setting(conn, "holiday_source_url");
    let tpl = tpl.trim();
    if tpl.is_empty() {
        return Err("未配置节假日数据源 URL".to_string());
    }
    let build = |t: &str| -> String {
        if t.contains("{year}") {
            t.replace("{year}", &year.to_string())
        } else {
            t.to_string()
        }
    };
    let mut urls: Vec<String> = Vec::new();
    if !tpl.is_empty() {
        urls.push(build(tpl));
    }
    // 多个镜像自动回退（部分网络对特定 CDN 会重置连接）
    for extra in [
        "https://fastly.jsdelivr.net/gh/NateScarlet/holiday-cn@master/{year}.json",
        "https://gcore.jsdelivr.net/gh/NateScarlet/holiday-cn@master/{year}.json",
        "https://cdn.jsdelivr.net/gh/NateScarlet/holiday-cn@master/{year}.json",
    ] {
        let u = build(extra);
        if !urls.contains(&u) {
            urls.push(u);
        }
    }
    if urls.is_empty() {
        return Err("未配置节假日数据源 URL".to_string());
    }
    // 部分内网环境 IPv6 不通：优先 IPv4
    let agent: ureq::Agent = ureq::Agent::config_builder()
        .timeout_global(Some(std::time::Duration::from_secs(10)))
        .ip_family(ureq::config::IpFamily::Ipv4Only)
        .build()
        .into();
    let mut last_err = String::new();
    for url in urls {
        match agent
            .get(&url)
            .header("User-Agent", "workday-calendar/1.0")
            .call()
        {
            Ok(mut r) => match r.body_mut().read_to_string() {
                Ok(body) => match parse_preset(&body) {
                    Ok(d) if !d.is_empty() => return Ok(d),
                    Ok(_) => last_err = format!("{} 返回空数据", url),
                    Err(e) => last_err = format!("{}: {}", url, e),
                },
                Err(e) => last_err = format!("{}: 读取响应失败: {}", url, e),
            },
            Err(e) => last_err = format!("{}: {}", url, e),
        }
    }
    Err(format!("所有数据源均失败（最后一个：{}）", last_err))
}

/// 删除某年（或某月）的 preset 数据，恢复为规则推算。
pub fn reset_preset(conn: &Connection, year: i32, month: Option<u32>) -> Result<i64, String> {
    let n = match month {
        Some(m) => conn.execute(
            "DELETE FROM calendar_days WHERE source<>'custom' AND substr(date,1,7)=?1",
            params![format!("{:04}-{:02}", year, m)],
        ),
        None => conn.execute(
            "DELETE FROM calendar_days WHERE source<>'custom' AND substr(date,1,4)=?1",
            params![format!("{:04}", year)],
        ),
    }
    .map_err(|e| e.to_string())?;
    Ok(n as i64)
}

pub fn upsert(
    conn: &Connection,
    date: &str,
    kind: &str,
    name: &str,
    note: &str,
) -> Result<(), String> {
    if parse_date(date).is_none() {
        return Err("日期格式应为 YYYY-MM-DD".to_string());
    }
    if !valid_kind(kind) {
        return Err("日期类型只能是 workday/weekend/holiday/makeup".to_string());
    }
    conn.execute(
        "INSERT INTO calendar_days(date,kind,name,source,note) VALUES(?1,?2,?3,'custom',?4) \
         ON CONFLICT(date) DO UPDATE SET kind=excluded.kind, name=excluded.name, \
         source='custom', note=excluded.note",
        params![date, kind, name, note],
    )
    .map_err(|e| e.to_string())?;
    Ok(())
}

pub fn remove(conn: &Connection, date: &str) -> Result<i64, String> {
    let n = conn
        .execute("DELETE FROM calendar_days WHERE date=?1", params![date])
        .map_err(|e| e.to_string())?;
    Ok(n as i64)
}

pub fn batch(
    conn: &Connection,
    start: &str,
    end: &str,
    kind: &str,
    name: &str,
) -> Result<i64, String> {
    let a = parse_date(start).ok_or_else(|| "开始日期非法".to_string())?;
    let b = parse_date(end).ok_or_else(|| "结束日期非法".to_string())?;
    if b < a {
        return Err("结束日期早于开始日期".to_string());
    }
    if !valid_kind(kind) {
        return Err("日期类型不合法".to_string());
    }
    if (b - a).num_days() > 366 {
        return Err("单次最多设置 366 天".to_string());
    }
    let mut n = 0;
    let mut d = a;
    while d <= b {
        upsert(conn, &fmt(d), kind, name, "")?;
        n += 1;
        d += Duration::days(1);
    }
    Ok(n)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn db() -> Connection {
        let c = Connection::open_in_memory().unwrap();
        crate::db::init_conn(&c).unwrap();
        c
    }

    #[test]
    fn defaults_are_weekends() {
        let c = db();
        let r = Resolver::load(&c, None, None);
        assert_eq!(r.info("2026-11-07").kind, K_WEEKEND); // 周六
        assert_eq!(r.info("2026-11-08").kind, K_WEEKEND); // 周日
        assert_eq!(r.info("2026-11-09").kind, K_WORKDAY); // 周一
    }

    #[test]
    fn none_mode_all_workdays() {
        let c = db();
        crate::db::set_setting(&c, "weekend_mode", "none").unwrap();
        let r = Resolver::load(&c, None, None);
        assert_eq!(r.info("2026-11-07").kind, K_WORKDAY);
        crate::db::set_setting(&c, "weekend_mode", "sat_sun").unwrap();
    }

    #[test]
    fn alt_mode_alternates() {
        let c = db();
        crate::db::set_setting(&c, "weekend_mode", "alt").unwrap();
        crate::db::set_setting(&c, "alt_anchor", "2026-01-05").unwrap();
        let r = Resolver::load(&c, None, None);
        // 2026-01-10 是锚点周的周六（小周上班）
        assert_eq!(r.info("2026-01-10").kind, K_WORKDAY);
        // 下一周 2026-01-17 周六（大周休息）
        assert_eq!(r.info("2026-01-17").kind, K_WEEKEND);
        // 周日始终休息
        assert_eq!(r.info("2026-01-11").kind, K_WEEKEND);
        crate::db::set_setting(&c, "weekend_mode", "sat_sun").unwrap();
    }

    #[test]
    fn holidays_from_bundle_and_custom_wins() {
        let c = db();
        seed_bundled(&c).unwrap();
        let r = Resolver::load(&c, Some("2026-10-01"), Some("2026-10-07"));
        assert_eq!(r.info("2026-10-01").kind, K_HOLIDAY);
        assert!(!r.info("2026-10-01").name.is_empty());
        // 自定义覆盖后 source=custom
        upsert(&c, "2026-10-01", K_WORKDAY, "公司值班", "").unwrap();
        let r = Resolver::load(&c, Some("2026-10-01"), Some("2026-10-01"));
        assert_eq!(r.info("2026-10-01").kind, K_WORKDAY);
        assert_eq!(r.info("2026-10-01").source, "custom");
    }

    #[test]
    fn preset_does_not_overwrite_custom() {
        let c = db();
        upsert(&c, "2026-10-01", K_WORKDAY, "公司自定义", "").unwrap();
        let days = vec![PresetDay {
            date: "2026-10-01".into(),
            name: "国庆节".into(),
            is_off: true,
        }];
        let (applied, _, skipped) = apply_preset(&c, &days, 2026, None).unwrap();
        assert_eq!((applied, skipped), (0, 1));
        let r = Resolver::load(&c, Some("2026-10-01"), Some("2026-10-01"));
        assert_eq!(r.info("2026-10-01").kind, K_WORKDAY);
    }

    #[test]
    fn month_filter_and_reset() {
        let c = db();
        // 用没有内置数据的年份，避免种子干扰
        let days = vec![
            PresetDay { date: "2027-10-01".into(), name: "国庆".into(), is_off: true },
            PresetDay { date: "2027-09-27".into(), name: "调休".into(), is_off: false },
        ];
        let (applied, _, _) = apply_preset(&c, &days, 2027, Some(10)).unwrap();
        assert_eq!(applied, 1, "只应用 10 月");
        let n = reset_preset(&c, 2027, Some(10)).unwrap();
        assert_eq!(n, 1);
    }

    #[test]
    fn day_weights() {
        let c = db();
        crate::db::set_setting(&c, "weight_by_daytype", "1").unwrap();
        crate::db::set_setting(&c, "weekend_weight", "1.5").unwrap();
        crate::db::set_setting(&c, "holiday_weight", "2.0").unwrap();
        seed_bundled(&c).unwrap();
        let r = Resolver::load(&c, None, None);
        assert!((r.day_weight("2026-11-09") - 1.0).abs() < 1e-9);
        assert!((r.day_weight("2026-11-07") - 1.5).abs() < 1e-9);
        assert!((r.day_weight("2026-10-01") - 2.0).abs() < 1e-9);
        crate::db::set_setting(&c, "weight_by_daytype", "0").unwrap();
        let r = Resolver::load(&c, None, None);
        assert!((r.day_weight("2026-10-01") - 1.0).abs() < 1e-9);
        crate::db::set_setting(&c, "weight_by_daytype", "1").unwrap();
    }

    #[test]
    fn group_workday_includes_makeup() {
        let c = db();
        upsert(&c, "2026-11-07", K_MAKEUP, "补班", "").unwrap();
        let r = Resolver::load(&c, Some("2026-11-07"), Some("2026-11-07"));
        assert_eq!(r.group("2026-11-07"), "workday");
    }

    #[test]
    fn parse_preset_format() {
        let text = r#"{"year":2026,"days":[{"name":"元旦","date":"2026-01-01","isOffDay":true},{"name":"调休","date":"2026-01-04","isOffDay":false}]}"#;
        let d = parse_preset(text).unwrap();
        assert_eq!(d.len(), 2);
        assert!(d[0].is_off);
        assert!(!d[1].is_off);
        assert!(parse_preset("not json").is_err());
    }
}
