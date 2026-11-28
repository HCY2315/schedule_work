use rusqlite::{Connection, Result as SqlResult};
use std::collections::HashMap;
use std::path::PathBuf;
use std::sync::{Mutex, OnceLock};
use std::time::{Duration, Instant};

pub const DEFAULT_SETTINGS: &[(&str, &str)] = &[
    ("multi_shift", "1"),
    ("show_disabled", "0"),
    ("cover_multi_shift", "0"),
    ("avoid_repeat_slot", "1"),
    ("lock_past", "1"),
    ("cover_window", "2"),
    ("admin_token", ""),
    ("webhook_url", ""),
    ("auto_backup", "1"),
    ("backup_keep", "14"),
    ("audit_keep", "5000"),
    ("weekend_mode", "sat_sun"),
    ("weekend_days", "6,7"),
    ("alt_anchor", "2026-01-05"),
    ("weight_by_daytype", "1"),
    ("weekend_weight", "1.5"),
    ("holiday_weight", "2.0"),
    ("holiday_source_url", "https://fastly.jsdelivr.net/gh/NateScarlet/holiday-cn@master/{year}.json"),
    ("night_weight", "1.0"),
    ("night_start", "22:00"),
    ("night_end", "06:00"),
    ("min_rest_hours", "0"),
    ("max_consecutive_days", "0"),
    ("max_month_shifts", "0"),
    ("max_month_hours", "0"),
    ("ics_token", ""),
    ("backup_mirror_dir", ""),
    ("roster_scope_enabled", "0"),
];

pub const DEFAULT_PERMISSIONS: &[&str] = &["消防", "电工", "急救", "驾驶", "厨师"];

pub const DEFAULT_CATEGORIES: &[(&str, &[usize], usize)] = &[
    ("管理岗", &[0, 1, 2, 3, 4], 0),
    ("技术岗", &[1, 2, 3, 4], 1),
    ("操作岗", &[2, 3, 4], 2),
    ("辅助岗", &[3, 4], 3),
    ("见习岗", &[4], 4),
    ("外包岗", &[4], 4),
];

pub const DEFAULT_ATT_KINDS: &[(&str, &str, f64, bool)] = &[
    ("normal", "正常", 1.0, false),
    ("a", "事假", 0.8, true),
    ("b", "病假", 0.5, true),
    ("absent", "缺勤", 0.0, true),
];

const SCHEMA: &str = "
CREATE TABLE IF NOT EXISTS permissions(
    id INTEGER PRIMARY KEY AUTOINCREMENT,
    name TEXT NOT NULL,
    sort INTEGER NOT NULL DEFAULT 0
);
CREATE TABLE IF NOT EXISTS categories(
    id INTEGER PRIMARY KEY AUTOINCREMENT,
    name TEXT NOT NULL,
    perm_ids TEXT NOT NULL DEFAULT '[]',
    preferred_perm_id INTEGER
);
CREATE TABLE IF NOT EXISTS rosters(
    id INTEGER PRIMARY KEY AUTOINCREMENT,
    name TEXT NOT NULL
);
CREATE TABLE IF NOT EXISTS persons(
    id INTEGER PRIMARY KEY AUTOINCREMENT,
    roster_id INTEGER NOT NULL,
    name TEXT NOT NULL,
    code TEXT DEFAULT '',
    phone TEXT DEFAULT '',
    category_id INTEGER,
    perm_ids TEXT NOT NULL DEFAULT '[]',
    preferred_perm_id INTEGER,
    remark TEXT DEFAULT '',
    status TEXT NOT NULL DEFAULT 'active',
    deleted_at TEXT
);
CREATE TABLE IF NOT EXISTS tasks(
    id INTEGER PRIMARY KEY AUTOINCREMENT,
    name TEXT NOT NULL,
    roster_id INTEGER NOT NULL,
    staffing_mode TEXT NOT NULL DEFAULT 'all_days',
    skip_weekend INTEGER NOT NULL DEFAULT 0,
    skip_holiday INTEGER NOT NULL DEFAULT 0,
    weight_mode TEXT NOT NULL DEFAULT 'inherit',
    weekend_weight REAL,
    holiday_weight REAL,
    night_weight REAL,
    rotation_mode TEXT NOT NULL DEFAULT 'none',
    rotation_work INTEGER NOT NULL DEFAULT 1,
    rotation_rest INTEGER NOT NULL DEFAULT 2,
    rotation_anchor TEXT NOT NULL DEFAULT '',
    rotation_groups INTEGER NOT NULL DEFAULT 4
);
CREATE TABLE IF NOT EXISTS slots(
    id INTEGER PRIMARY KEY AUTOINCREMENT,
    task_id INTEGER NOT NULL,
    idx INTEGER NOT NULL,
    start TEXT NOT NULL,
    \"end\" TEXT NOT NULL
);
CREATE TABLE IF NOT EXISTS positions(
    id INTEGER PRIMARY KEY AUTOINCREMENT,
    slot_id INTEGER NOT NULL,
    name TEXT NOT NULL,
    perm_id INTEGER,
    perm_ids TEXT NOT NULL DEFAULT '[]',
    only_days TEXT NOT NULL DEFAULT ''
);
CREATE TABLE IF NOT EXISTS schedules(
    id INTEGER PRIMARY KEY AUTOINCREMENT,
    task_id INTEGER NOT NULL,
    date TEXT NOT NULL,
    slot_id INTEGER NOT NULL,
    position_id INTEGER NOT NULL,
    person_id INTEGER NOT NULL,
    cover_of INTEGER,
    UNIQUE(task_id, date, position_id, person_id)
);
CREATE TABLE IF NOT EXISTS attendance(
    id INTEGER PRIMARY KEY AUTOINCREMENT,
    person_id INTEGER NOT NULL,
    date TEXT NOT NULL,
    kind TEXT NOT NULL DEFAULT 'absent',
    reason TEXT DEFAULT '',
    UNIQUE(person_id, date)
);
CREATE TABLE IF NOT EXISTS att_kinds(
    kind TEXT PRIMARY KEY,
    label TEXT NOT NULL,
    weight REAL NOT NULL DEFAULT 0,
    unavailable INTEGER NOT NULL DEFAULT 0,
    sort INTEGER NOT NULL DEFAULT 0
);
CREATE TABLE IF NOT EXISTS settings(
    key TEXT PRIMARY KEY,
    value TEXT NOT NULL
);
CREATE TABLE IF NOT EXISTS staffing_periods(
    id INTEGER PRIMARY KEY AUTOINCREMENT,
    task_id INTEGER NOT NULL,
    start_date TEXT NOT NULL,
    end_date TEXT NOT NULL,
    staffing_mode TEXT NOT NULL,
    note TEXT NOT NULL DEFAULT ''
);
CREATE TABLE IF NOT EXISTS scenarios(
    id INTEGER PRIMARY KEY AUTOINCREMENT,
    name TEXT NOT NULL UNIQUE,
    config TEXT NOT NULL,
    created_at TEXT NOT NULL
);
CREATE TABLE IF NOT EXISTS users(
    id INTEGER PRIMARY KEY AUTOINCREMENT,
    username TEXT NOT NULL UNIQUE,
    password_hash TEXT NOT NULL,
    role TEXT NOT NULL DEFAULT 'viewer',
    active INTEGER NOT NULL DEFAULT 1,
    created_at TEXT NOT NULL,
    last_login TEXT
);
CREATE TABLE IF NOT EXISTS user_rosters(
    user_id INTEGER NOT NULL,
    roster_id INTEGER NOT NULL,
    PRIMARY KEY(user_id, roster_id)
);
CREATE TABLE IF NOT EXISTS sessions(
    token TEXT PRIMARY KEY,
    user_id INTEGER NOT NULL,
    role TEXT NOT NULL,
    created_at TEXT NOT NULL,
    expires_at TEXT NOT NULL
);
CREATE TABLE IF NOT EXISTS requests(
    id INTEGER PRIMARY KEY AUTOINCREMENT,
    kind TEXT NOT NULL,
    person_id INTEGER NOT NULL,
    target_person_id INTEGER,
    date TEXT NOT NULL,
    att_kind TEXT NOT NULL DEFAULT '',
    reason TEXT NOT NULL DEFAULT '',
    status TEXT NOT NULL DEFAULT 'pending',
    created_by TEXT NOT NULL DEFAULT '',
    created_at TEXT NOT NULL,
    reviewed_by TEXT NOT NULL DEFAULT '',
    reviewed_at TEXT NOT NULL DEFAULT '',
    review_note TEXT NOT NULL DEFAULT ''
);
CREATE TABLE IF NOT EXISTS webhook_log(
    id INTEGER PRIMARY KEY AUTOINCREMENT,
    ts TEXT NOT NULL,
    ok INTEGER NOT NULL,
    status INTEGER NOT NULL,
    platform TEXT NOT NULL DEFAULT '',
    content TEXT NOT NULL DEFAULT '',
    error TEXT NOT NULL DEFAULT ''
);
CREATE TABLE IF NOT EXISTS scenario_history(
    id INTEGER PRIMARY KEY AUTOINCREMENT,
    ts TEXT NOT NULL,
    label TEXT NOT NULL,
    before_json TEXT NOT NULL,
    after_json TEXT NOT NULL
);
CREATE TABLE IF NOT EXISTS calendar_days(
    date TEXT PRIMARY KEY,
    kind TEXT NOT NULL,
    name TEXT NOT NULL DEFAULT '',
    source TEXT NOT NULL DEFAULT 'custom',
    note TEXT NOT NULL DEFAULT ''
);
CREATE TABLE IF NOT EXISTS audit(
    id INTEGER PRIMARY KEY AUTOINCREMENT,
    ts TEXT NOT NULL,
    action TEXT NOT NULL,
    label TEXT NOT NULL,
    changes TEXT NOT NULL,
    undone INTEGER NOT NULL DEFAULT 0
);
";

const INDEXES: &str = "
CREATE INDEX IF NOT EXISTS idx_sched_date      ON schedules(date);
CREATE INDEX IF NOT EXISTS idx_sched_person_dt ON schedules(person_id, date);
CREATE INDEX IF NOT EXISTS idx_sched_task_dt   ON schedules(task_id, date);
CREATE INDEX IF NOT EXISTS idx_sched_slot      ON schedules(slot_id);
CREATE INDEX IF NOT EXISTS idx_sched_position  ON schedules(position_id);
CREATE INDEX IF NOT EXISTS idx_sched_date_pos  ON schedules(date, position_id);
CREATE INDEX IF NOT EXISTS idx_att_date        ON attendance(date);
CREATE INDEX IF NOT EXISTS idx_att_person_dt   ON attendance(person_id, date);
CREATE INDEX IF NOT EXISTS idx_persons_roster  ON persons(roster_id);
CREATE INDEX IF NOT EXISTS idx_slots_task      ON slots(task_id);
CREATE INDEX IF NOT EXISTS idx_positions_slot  ON positions(slot_id);
CREATE INDEX IF NOT EXISTS idx_persons_status  ON persons(status);
CREATE INDEX IF NOT EXISTS idx_audit_ts       ON audit(id);
CREATE INDEX IF NOT EXISTS idx_periods_task   ON staffing_periods(task_id, start_date);
CREATE INDEX IF NOT EXISTS idx_hooklog_id     ON webhook_log(id);
CREATE INDEX IF NOT EXISTS idx_sessions_user  ON sessions(user_id);
CREATE INDEX IF NOT EXISTS idx_requests_status ON requests(status, id);
CREATE INDEX IF NOT EXISTS idx_sessions_exp   ON sessions(expires_at);
";

pub const CACHE_TTL: Duration = Duration::from_secs(2);

#[derive(Clone, Debug, serde::Serialize)]
pub struct AttKind {
    pub kind: String,
    pub label: String,
    pub weight: f64,
    pub unavailable: bool,
}

#[derive(Default)]
struct Cache {
    settings: Option<(Instant, HashMap<String, String>)>,
    kinds: Option<(Instant, Vec<AttKind>)>,
}

fn cache() -> &'static Mutex<Cache> {
    static CACHE: OnceLock<Mutex<Cache>> = OnceLock::new();
    CACHE.get_or_init(|| Mutex::new(Cache::default()))
}

pub fn db_path() -> PathBuf {
    if let Ok(p) = std::env::var("WORKDAY_DB") {
        if !p.is_empty() {
            return PathBuf::from(p);
        }
    }
    let dir = std::env::current_exe()
        .ok()
        .and_then(|p| p.parent().map(PathBuf::from))
        .unwrap_or_else(|| PathBuf::from("."));
    dir.join("data.db")
}

pub fn connect() -> SqlResult<Connection> {
    let conn = Connection::open(db_path())?;
    conn.execute_batch(
        "PRAGMA busy_timeout=5000; PRAGMA synchronous=NORMAL; PRAGMA temp_store=MEMORY;",
    )?;
    Ok(conn)
}

pub fn init_db() -> SqlResult<()> {
    let conn = connect()?;
    conn.execute_batch("PRAGMA journal_mode=WAL;")?;
    init_conn(&conn)
}

/// 在任意连接上建表 + 播种（内存库测试复用）。
fn ensure_column(conn: &Connection, table: &str, col: &str, decl: &str) -> SqlResult<()> {
    let mut st = conn.prepare(&format!("PRAGMA table_info({table})"))?;
    let mut has = false;
    let rows = st.query_map([], |r| r.get::<_, String>(1))?;
    for x in rows {
        if x? == col {
            has = true;
            break;
        }
    }
    if !has {
        conn.execute_batch(&format!("ALTER TABLE {table} ADD COLUMN {col} {decl}"))?;
    }
    Ok(())
}

pub fn init_conn(conn: &Connection) -> SqlResult<()> {
    conn.execute_batch(SCHEMA)?;
    conn.execute_batch(INDEXES)?;
    // 老库补列（幂等）
    ensure_column(conn, "tasks", "staffing_mode", "TEXT NOT NULL DEFAULT 'all_days'")?;
    ensure_column(conn, "tasks", "skip_weekend", "INTEGER NOT NULL DEFAULT 0")?;
    ensure_column(conn, "tasks", "skip_holiday", "INTEGER NOT NULL DEFAULT 0")?;
    ensure_column(conn, "tasks", "weight_mode", "TEXT NOT NULL DEFAULT 'inherit'")?;
    ensure_column(conn, "tasks", "weekend_weight", "REAL")?;
    ensure_column(conn, "tasks", "holiday_weight", "REAL")?;
    ensure_column(conn, "tasks", "night_weight", "REAL")?;
    ensure_column(conn, "tasks", "rotation_mode", "TEXT NOT NULL DEFAULT 'none'")?;
    ensure_column(conn, "tasks", "rotation_work", "INTEGER NOT NULL DEFAULT 1")?;
    ensure_column(conn, "tasks", "rotation_rest", "INTEGER NOT NULL DEFAULT 2")?;
    ensure_column(conn, "tasks", "rotation_anchor", "TEXT NOT NULL DEFAULT ''")?;
    ensure_column(conn, "tasks", "rotation_groups", "INTEGER NOT NULL DEFAULT 4")?;
    ensure_column(conn, "positions", "only_days", "TEXT NOT NULL DEFAULT ''")?;
    ensure_column(conn, "audit", "actor", "TEXT NOT NULL DEFAULT ''")?;
    ensure_column(conn, "audit", "ip", "TEXT NOT NULL DEFAULT ''")?;
    seed(conn)?;
    seed_settings(conn)?;
    let _ = crate::calendar::seed_bundled(conn);
    let _ = crate::auth::seed_from_legacy_token(conn);
    Ok(())
}

fn count(conn: &Connection, table: &str) -> SqlResult<i64> {
    conn.query_row(&format!("SELECT COUNT(*) FROM {}", table), [], |r| r.get(0))
}

fn seed(conn: &Connection) -> SqlResult<()> {
    if count(conn, "permissions")? == 0 {
        for (i, name) in DEFAULT_PERMISSIONS.iter().enumerate() {
            conn.execute(
                "INSERT INTO permissions(name, sort) VALUES(?1, ?2)",
                (name, i as i64),
            )?;
        }
    }
    if count(conn, "categories")? == 0 {
        let mut ids: Vec<i64> = Vec::new();
        {
            let mut st = conn.prepare("SELECT id FROM permissions ORDER BY sort, id")?;
            let rows = st.query_map([], |r| r.get::<_, i64>(0))?;
            for r in rows {
                ids.push(r?);
            }
        }
        for (name, idxs, pref) in DEFAULT_CATEGORIES {
            let picked: Vec<i64> = idxs.iter().filter(|i| **i < ids.len()).map(|i| ids[*i]).collect();
            let preferred = if *pref < ids.len() { Some(ids[*pref]) } else { None };
            conn.execute(
                "INSERT INTO categories(name, perm_ids, preferred_perm_id) VALUES(?1, ?2, ?3)",
                (name, serde_json::to_string(&picked).unwrap_or_else(|_| "[]".into()), preferred),
            )?;
        }
    }
    if count(conn, "att_kinds")? == 0 {
        for (i, (kind, label, weight, unavailable)) in DEFAULT_ATT_KINDS.iter().enumerate() {
            conn.execute(
                "INSERT INTO att_kinds(kind, label, weight, unavailable, sort) VALUES(?1,?2,?3,?4,?5)",
                (kind, label, weight, if *unavailable { 1 } else { 0 }, i as i64),
            )?;
        }
    }
    Ok(())
}

fn seed_settings(conn: &Connection) -> SqlResult<()> {
    for (k, v) in DEFAULT_SETTINGS {
        conn.execute(
            "INSERT OR IGNORE INTO settings(key, value) VALUES(?1, ?2)",
            (k, v),
        )?;
    }
    Ok(())
}

fn read_settings(conn: &Connection) -> SqlResult<HashMap<String, String>> {
    let mut map: HashMap<String, String> = DEFAULT_SETTINGS
        .iter()
        .map(|(k, v)| (k.to_string(), v.to_string()))
        .collect();
    let mut st = conn.prepare("SELECT key, value FROM settings")?;
    let rows = st.query_map([], |r| Ok((r.get::<_, String>(0)?, r.get::<_, String>(1)?)))?;
    for r in rows {
        let (k, v) = r?;
        map.insert(k, v);
    }
    Ok(map)
}

pub fn settings_map(conn: &Connection) -> SqlResult<HashMap<String, String>> {
    let mut c = cache().lock().unwrap();
    if let Some((at, map)) = &c.settings {
        if at.elapsed() < CACHE_TTL {
            return Ok(map.clone());
        }
    }
    let map = read_settings(conn)?;
    c.settings = Some((Instant::now(), map.clone()));
    Ok(map)
}

/// 对外可见的设置：隐去管理员口令，改为 `admin_token_set` 标记。
pub fn public_settings_map(conn: &Connection) -> SqlResult<HashMap<String, String>> {
    let mut m = settings_map(conn)?;
    let set = m
        .get("admin_token")
        .map(|s| !s.trim().is_empty())
        .unwrap_or(false);
    m.remove("admin_token");
    m.insert(
        "admin_token_set".to_string(),
        if set { "1" } else { "0" }.to_string(),
    );
    Ok(m)
}

pub fn get_setting(conn: &Connection, key: &str) -> String {
    settings_map(conn)
        .ok()
        .and_then(|m| m.get(key).cloned())
        .or_else(|| {
            DEFAULT_SETTINGS
                .iter()
                .find(|(k, _)| *k == key)
                .map(|(_, v)| v.to_string())
        })
        .unwrap_or_default()
}

/// 直接读库（绕过缓存），用于必须立即生效的少数场景。
pub fn get_setting_uncached(conn: &Connection, key: &str) -> String {
    conn.query_row(
        "SELECT value FROM settings WHERE key=?1",
        (key,),
        |r| r.get::<_, String>(0),
    )
    .unwrap_or_else(|_| {
        DEFAULT_SETTINGS
            .iter()
            .find(|(k, _)| *k == key)
            .map(|(_, v)| v.to_string())
            .unwrap_or_default()
    })
}

pub fn set_setting(conn: &Connection, key: &str, value: &str) -> SqlResult<()> {
    conn.execute(
        "INSERT INTO settings(key, value) VALUES(?1, ?2) \
         ON CONFLICT(key) DO UPDATE SET value=excluded.value",
        (key, value),
    )?;
    cache().lock().unwrap().settings = None;
    Ok(())
}

fn read_kinds(conn: &Connection) -> SqlResult<Vec<AttKind>> {
    let mut st = conn.prepare(
        "SELECT kind, label, weight, unavailable FROM att_kinds ORDER BY sort, kind",
    )?;
    let rows = st.query_map([], |r| {
        Ok(AttKind {
            kind: r.get(0)?,
            label: r.get(1)?,
            weight: r.get(2)?,
            unavailable: r.get::<_, i64>(3)? != 0,
        })
    })?;
    let mut out = Vec::new();
    for r in rows {
        out.push(r?);
    }
    Ok(out)
}

pub fn att_kinds(conn: &Connection) -> SqlResult<Vec<AttKind>> {
    let mut c = cache().lock().unwrap();
    if let Some((at, list)) = &c.kinds {
        if at.elapsed() < CACHE_TTL && !list.is_empty() {
            return Ok(list.clone());
        }
    }
    let list = read_kinds(conn)?;
    let list = if list.is_empty() {
        DEFAULT_ATT_KINDS
            .iter()
            .map(|(kind, label, weight, un)| AttKind {
                kind: kind.to_string(),
                label: label.to_string(),
                weight: *weight,
                unavailable: *un,
            })
            .collect()
    } else {
        list
    };
    c.kinds = Some((Instant::now(), list.clone()));
    Ok(list)
}

pub fn invalidate_kinds() {
    cache().lock().unwrap().kinds = None;
}

/// 恢复数据后清空所有缓存（设置 + 考勤类型）。
pub fn invalidate_all() {
    let mut c = cache().lock().unwrap();
    c.kinds = None;
    c.settings = None;
}

/// 连接池（仅服务端进程内使用，内存数据库/测试不走这里）。
pub struct ConnPool {
    idle: std::sync::Mutex<Vec<Connection>>,
    max: usize,
}

impl ConnPool {
    pub fn new(max: usize) -> Self {
        Self { idle: std::sync::Mutex::new(Vec::new()), max }
    }
    pub fn acquire(&self) -> SqlResult<Connection> {
        if let Some(c) = self.idle.lock().unwrap().pop() {
            return Ok(c);
        }
        connect()
    }
    pub fn release(&self, conn: Connection) {
        let mut v = self.idle.lock().unwrap();
        if v.len() < self.max {
            v.push(conn);
        }
    }
}

pub fn kinds_map(conn: &Connection) -> SqlResult<HashMap<String, AttKind>> {
    Ok(att_kinds(conn)?
        .into_iter()
        .map(|k| (k.kind.clone(), k))
        .collect())
}

fn truthy(v: &str) -> bool {
    matches!(
        v.trim().to_ascii_lowercase().as_str(),
        "1" | "true" | "yes" | "on"
    )
}

pub fn multi_shift_enabled(conn: &Connection) -> bool {
    truthy(&get_setting_uncached(conn, "multi_shift"))
}
pub fn cover_multi_shift_enabled(conn: &Connection) -> bool {
    truthy(&get_setting_uncached(conn, "cover_multi_shift"))
}
pub fn avoid_repeat_slot_enabled(conn: &Connection) -> bool {
    truthy(&get_setting_uncached(conn, "avoid_repeat_slot"))
}
pub fn lock_past_enabled(conn: &Connection) -> bool {
    truthy(&get_setting_uncached(conn, "lock_past"))
}
pub fn show_disabled_enabled(conn: &Connection) -> bool {
    truthy(&get_setting_uncached(conn, "show_disabled"))
}
pub fn cover_window_months(conn: &Connection) -> i64 {
    let n: i64 = get_setting_uncached(conn, "cover_window").parse().unwrap_or(2);
    if (0..=24).contains(&n) {
        n
    } else {
        2
    }
}
pub fn today_iso() -> String {
    crate::clock::now().format("%Y-%m-%d").to_string()
}
pub fn now_year() -> i32 {
    chrono::Datelike::year(&crate::clock::now())
}
