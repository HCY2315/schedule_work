use axum::body::Body;
use axum::extract::{ConnectInfo, Extension, Path as AxPath, Query, State};
use axum::http::{header, Method, StatusCode};
use axum::response::Response;
use axum::routing::{get, post, put};
use axum::Router;
use chrono::Datelike;
use rusqlite::{params, Connection};
use serde_json::Value;
use std::collections::HashMap;
use std::net::SocketAddr;
use std::path::{Component, Path, PathBuf};
use std::sync::{Arc, Mutex, OnceLock};
use std::time::{Duration, Instant};
use workday_core::handlers as h;

static HOOK_TX: OnceLock<tokio::sync::mpsc::Sender<String>> = OnceLock::new();
static POOL: OnceLock<workday_core::db::ConnPool> = OnceLock::new();
static LOGIN_FAILS: OnceLock<Mutex<std::collections::HashMap<String, (u32, Instant)>>> =
    OnceLock::new();

fn pool() -> &'static workday_core::db::ConnPool {
    POOL.get_or_init(|| workday_core::db::ConnPool::new(8))
}
fn fail_map() -> &'static Mutex<std::collections::HashMap<String, (u32, Instant)>> {
    LOGIN_FAILS.get_or_init(|| Mutex::new(std::collections::HashMap::new()))
}
fn client_key(req: &axum::extract::Request) -> String {
    req.extensions()
        .get::<ConnectInfo<SocketAddr>>()
        .map(|c| c.0.ip().to_string())
        .unwrap_or_else(|| "unknown".to_string())
}
fn is_blocked(key: &str) -> bool {
    let mut m = fail_map().lock().unwrap();
    let now = Instant::now();
    m.retain(|_, (_, t)| now.duration_since(*t) < Duration::from_secs(600));
    match m.get(key) {
        Some((n, t)) => *n >= 8 && now.duration_since(*t) < Duration::from_secs(300),
        None => false,
    }
}
fn note_fail(key: &str) {
    let mut m = fail_map().lock().unwrap();
    let e = m.entry(key.to_string()).or_insert((0, Instant::now()));
    e.0 += 1;
    e.1 = Instant::now();
}
fn reset_fail(key: &str) {
    fail_map().lock().unwrap().remove(key);
}

#[derive(Clone)]
struct AppState {
    static_dir: Arc<PathBuf>,
    version: Arc<String>,
}

type Q = Query<HashMap<String, String>>;

fn mime_of(ext: &str) -> &'static str {
    match ext {
        "html" => "text/html; charset=utf-8",
        "css" => "text/css; charset=utf-8",
        "js" => "application/javascript; charset=utf-8",
        "json" => "application/json; charset=utf-8",
        "svg" => "image/svg+xml",
        "png" => "image/png",
        "ico" => "image/x-icon",
        _ => "application/octet-stream",
    }
}

fn asset_version(dir: &Path) -> String {
    let mut newest = 0u64;
    for name in ["app.js", "style.css"] {
        if let Ok(meta) = std::fs::metadata(dir.join(name)) {
            if let Ok(t) = meta.modified() {
                if let Ok(d) = t.duration_since(std::time::UNIX_EPOCH) {
                    newest = newest.max(d.as_secs());
                }
            }
        }
    }
    if newest == 0 {
        String::new()
    } else {
        newest.to_string()
    }
}

async fn access_log(req: axum::extract::Request, next: axum::middleware::Next) -> Response {
    let method = req.method().clone();
    let path = req.uri().path().to_string();
    let t0 = std::time::Instant::now();
    let res = next.run(req).await;
    let ms = t0.elapsed().as_millis();
    if !path.starts_with("/static/") {
        println!("{} {} -> {} ({}ms)", method, path, res.status().as_u16(), ms);
    }
    res
}

fn url_decode(s: &str) -> String {
    let b = s.as_bytes();
    let mut out = Vec::with_capacity(b.len());
    let mut i = 0;
    while i < b.len() {
        if b[i] == b'%' && i + 2 < b.len() {
            if let (Some(h), Some(l)) = (hexval(b[i + 1]), hexval(b[i + 2])) {
                out.push(h * 16 + l);
                i += 3;
                continue;
            }
        }
        out.push(if b[i] == b'+' { b' ' } else { b[i] });
        i += 1;
    }
    String::from_utf8_lossy(&out).to_string()
}
fn hexval(c: u8) -> Option<u8> {
    match c {
        b'0'..=b'9' => Some(c - b'0'),
        b'a'..=b'f' => Some(c - b'a' + 10),
        b'A'..=b'F' => Some(c - b'A' + 10),
        _ => None,
    }
}

#[derive(Clone, Debug)]
pub struct Identity {
    pub username: String,
    pub role: String,
    pub ip: String,
    pub user_id: Option<i64>,
    pub scoped: bool,
    pub rosters: Vec<i64>,
}

impl Identity {
    fn new(username: String, role: String, ip: String) -> Self {
        Self { username, role, ip, user_id: None, scoped: false, rosters: Vec::new() }
    }
}

fn hdr_str(h: &axum::http::HeaderMap, name: &str) -> Option<String> {
    h.get(name)
        .and_then(|v| v.to_str().ok())
        .map(|s| s.trim().to_string())
        .filter(|s| !s.is_empty())
}

fn bearer(h: &axum::http::HeaderMap) -> Option<String> {
    h.get(header::AUTHORIZATION)
        .and_then(|v| v.to_str().ok())
        .and_then(|s| s.strip_prefix("Bearer "))
        .map(|s| s.trim().to_string())
        .filter(|s| !s.is_empty())
}

fn session_from_headers(h: &axum::http::HeaderMap) -> Option<String> {
    hdr_str(h, "x-session-token").or_else(|| bearer(h))
}

fn admin_token_from(req: &axum::extract::Request) -> Option<String> {
    hdr_str(req.headers(), "x-admin-token")
        .or_else(|| bearer(req.headers()))
        .or_else(|| {
            req.uri().query().and_then(|q| {
                q.split('&')
                    .filter_map(|kv| kv.split_once('='))
                    .find(|(k, _)| *k == "token")
                    .map(|(_, v)| url_decode(v))
            })
        })
}

fn needs_identity(method: &axum::http::Method, path: &str) -> bool {
    use axum::http::Method;
    let write = matches!(
        *method,
        Method::POST | Method::PUT | Method::DELETE | Method::PATCH
    ) && path.starts_with("/api/");
    let protected = matches!(
        path,
        "/api/backup/download" | "/api/export/full" | "/api/audit" | "/api/backups"
    ) || path.starts_with("/api/backups/")
        || path.starts_with("/api/reports")
        || path == "/api/users"
        || path.starts_with("/api/users/");
    write || protected
}

fn scheduler_can_write(path: &str) -> bool {
    [
        "/api/tasks",
        "/api/schedule",
        "/api/cover",
        "/api/attendance",
        "/api/calendar",
        "/api/persons",
        "/api/rosters",
        "/api/periods",
    ]
    .iter()
    .any(|p| path.starts_with(p))
}

fn role_allows(role: &str, method: &axum::http::Method, path: &str) -> bool {
    use axum::http::Method;
    if role == "admin" {
        return true;
    }
    let write = matches!(
        *method,
        Method::POST | Method::PUT | Method::DELETE | Method::PATCH
    );
    if role == "scheduler" {
        if path.starts_with("/api/reports") {
            return true;
        }
        if *method == Method::POST && path == "/api/ics/token" {
            return true;
        }
        return write && (scheduler_can_write(path) || path.starts_with("/api/requests"));
    }
    // 只读账号可以提交申请
    *method == Method::POST && path == "/api/requests"
}

async fn auth_middleware(
    mut req: axum::extract::Request,
    next: axum::middleware::Next,
) -> Response {
    let ip = client_key(&req);
    let path = req.uri().path().to_string();
    let method = req.method().clone();
    let is_login_ep = matches!(
        path.as_str(),
        "/api/login" | "/api/setup" | "/api/me" | "/api/logout"
    );
    let needs = !is_login_ep && needs_identity(&method, &path);
    let ctx = needs || is_login_ep || path == "/api/me" || path.starts_with("/api/");
    if !ctx {
        return next.run(req).await;
    }

    let (users, legacy) = tokio::task::spawn_blocking(|| {
        match workday_core::db::connect() {
            Ok(c) => (
                workday_core::auth::count_users(&c),
                workday_core::db::get_setting(&c, "admin_token"),
            ),
            Err(_) => (0, String::new()),
        }
    })
    .await
    .unwrap_or((0, String::new()));
    let configured = users > 0 || !legacy.trim().is_empty();

    let mut ident: Option<Identity> = None;
    if let Some(tok) = session_from_headers(req.headers()) {
        let t = tok.clone();
        let u = tokio::task::spawn_blocking(move || {
            workday_core::db::connect()
                .ok()
                .and_then(|c| workday_core::auth::session_user(&c, &t))
        })
        .await
        .ok()
        .flatten();
        if let Some(u) = u {
            ident = Some(Identity {
                username: u.username,
                role: u.role,
                ip: ip.clone(),
                user_id: Some(u.id),
                scoped: false,
                rosters: Vec::new(),
            });
        }
    }
    if ident.is_none() {
        if let Some(tok) = admin_token_from(&req) {
            if !legacy.trim().is_empty() && tok == legacy.trim() {
                ident = Some(Identity::new(
                    "token".to_string(),
                    "admin".to_string(),
                    ip.clone(),
                ));
            }
        }
    }
    let mut ident = ident.unwrap_or_else(|| {
        Identity::new(
            String::new(),
            if configured { "viewer" } else { "admin" }.to_string(),
            ip.clone(),
        )
    });

    if let Some(uid) = ident.user_id {
        if ident.role != "admin" {
            let (enabled, rosters) = tokio::task::spawn_blocking(move || {
                match workday_core::db::connect() {
                    Ok(c) => {
                        let v = workday_core::db::get_setting(&c, "roster_scope_enabled");
                        let on = matches!(
                            v.trim().to_ascii_lowercase().as_str(),
                            "1" | "true" | "yes" | "on"
                        );
                        let mut ids = Vec::new();
                        if on {
                            if let Ok(mut st) = c.prepare(
                                "SELECT roster_id FROM user_rosters WHERE user_id=?1 ORDER BY roster_id",
                            ) {
                                if let Ok(it) = st.query_map(params![uid], |r| r.get::<_, i64>(0)) {
                                    ids = it.flatten().collect();
                                }
                            }
                        }
                        (on, ids)
                    }
                    Err(_) => (false, Vec::new()),
                }
            })
            .await
            .unwrap_or((false, Vec::new()));
            ident.scoped = enabled;
            ident.rosters = rosters;
        }
    }

    if ident.scoped {
        let denied = [
            "/api/stats",
            "/api/reports",
            "/api/selfcheck",
            "/api/audit",
            "/api/backup",
            "/api/export",
            "/api/scenario",
            "/api/scenarios",
            "/api/ics/token",
            "/api/calendar",
            "/api/settings",
            "/api/users",
            "/api/attendance",
            "/api/cover",
        ]
        .iter()
        .any(|pfx| path.starts_with(pfx));
        if denied {
            return json_response(
                StatusCode::FORBIDDEN,
                &serde_json::json!({
                    "error": "按名单授权模式下，该功能仅管理员可用", "code": "forbidden"
                }),
            );
        }
        let segs: Vec<&str> = path.trim_start_matches('/').split('/').collect();
        if segs.len() >= 3 {
            let kind = segs[1].to_string();
            if let Ok(id) = segs[2].parse::<i64>() {
                let rosters = ident.rosters.clone();
                let ok = tokio::task::spawn_blocking(move || {
                    let c = match workday_core::db::connect() {
                        Ok(c) => c,
                        Err(_) => return false,
                    };
                    let rid: Option<i64> = match kind.as_str() {
                        "tasks" => c
                            .query_row("SELECT roster_id FROM tasks WHERE id=?1", params![id], |r| r.get(0))
                            .ok(),
                        "rosters" => Some(id),
                        "persons" => c
                            .query_row("SELECT roster_id FROM persons WHERE id=?1", params![id], |r| r.get(0))
                            .ok(),
                        "periods" => c
                            .query_row(
                                "SELECT t.roster_id FROM staffing_periods sp JOIN tasks t ON t.id=sp.task_id WHERE sp.id=?1",
                                params![id],
                                |r| r.get(0),
                            )
                            .ok(),
                        _ => Some(id),
                    };
                    match rid {
                        Some(r) => rosters.contains(&r),
                        None => false,
                    }
                })
                .await
                .unwrap_or(false);
                if !ok {
                    return json_response(
                        StatusCode::FORBIDDEN,
                        &serde_json::json!({ "error": "无权访问该名单的数据", "code": "forbidden" }),
                    );
                }
            }
        }
    }

    if needs {
        if configured && ident.username.is_empty() {
            if is_blocked(&ip) {
                return json_response(
                    StatusCode::TOO_MANY_REQUESTS,
                    &serde_json::json!({ "error": "尝试次数过多，请 5 分钟后再试" }),
                );
            }
            note_fail(&ip);
            return json_response(
                StatusCode::UNAUTHORIZED,
                &serde_json::json!({ "error": "请先登录", "code": "need_login" }),
            );
        }
        if !role_allows(&ident.role, &method, &path) {
            return json_response(
                StatusCode::FORBIDDEN,
                &serde_json::json!({ "error": "当前账号无权执行该操作", "code": "forbidden" }),
            );
        }
        reset_fail(&ip);
    }

    req.extensions_mut().insert(ident.clone());
    let res = next.run(req).await;

    // 请求完成后补充审计操作人
    if let Some(aid) = res
        .headers()
        .get("x-audit-id")
        .and_then(|v| v.to_str().ok())
        .and_then(|s| s.parse::<i64>().ok())
    {
        let actor = ident.username.clone();
        let ip2 = ip.clone();
        let _ = tokio::task::spawn_blocking(move || {
            if let Ok(c) = workday_core::db::connect() {
                workday_core::audit::set_actor(&c, aid, &actor, &ip2);
            }
        })
        .await;
    }
    res
}

fn log_hook(ok: bool, status: u16, platform: &str, content: &str, error: &str) {
    let ts = workday_core::clock::now()
        .format("%Y-%m-%d %H:%M:%S")
        .to_string();
    let content: String = content.chars().take(1000).collect();
    let error: String = error.chars().take(500).collect();
    let platform = platform.to_string();
    if let Ok(conn) = workday_core::db::connect() {
        let _ = conn.execute(
            "INSERT INTO webhook_log(ts,ok,status,platform,content,error) VALUES(?1,?2,?3,?4,?5,?6)",
            rusqlite::params![ts, ok as i64, status as i64, platform, content, error],
        );
        let _ = conn.execute(
            "DELETE FROM webhook_log WHERE id <= (SELECT IFNULL(MAX(id),0)-200 FROM webhook_log)",
            [],
        );
    }
}

async fn hook_worker(mut rx: tokio::sync::mpsc::Receiver<String>) {
    loop {
        let first = match rx.recv().await {
            Some(x) => x,
            None => break,
        };
        let mut batch = vec![first];
        loop {
            match tokio::time::timeout(Duration::from_secs(4), rx.recv()).await {
                Ok(Some(x)) => {
                    batch.push(x);
                    if batch.len() >= 20 {
                        break;
                    }
                }
                _ => break,
            }
        }
        let url = tokio::task::spawn_blocking(|| {
            workday_core::db::connect()
                .ok()
                .map(|c| workday_core::db::get_setting(&c, "webhook_url"))
                .unwrap_or_default()
        })
        .await
        .unwrap_or_default();
        if url.trim().is_empty() {
            continue;
        }
        let content = if batch.len() == 1 {
            batch[0].clone()
        } else {
            let mut s = format!("【智能排班】合并 {} 项变更\n", batch.len());
            for (i, x) in batch.iter().take(10).enumerate() {
                s.push_str(&format!("{}. {}\n", i + 1, x.replace('\n', " ")));
            }
            s
        };
        let u2 = url.clone();
        let c2 = content.clone();
        let res = tokio::task::spawn_blocking(move || workday_core::push::send(&u2, &c2)).await;
        match res {
            Ok(Ok(o)) => log_hook(true, o.status, o.platform, &content, ""),
            Ok(Err(e)) => {
                eprintln!("[WARN] webhook 推送失败: {}", e);
                log_hook(false, 0, "", &content, &e);
            }
            Err(e) => log_hook(false, 0, "", &content, &e.to_string()),
        }
    }
}

async fn notify_change(req: axum::extract::Request, next: axum::middleware::Next) -> Response {
    use axum::http::Method;
    let method = req.method().clone();
    let path = req.uri().path().to_string();
    let query = req.uri().query().unwrap_or("").to_string();
    let is_write = matches!(
        method,
        Method::POST | Method::PUT | Method::DELETE | Method::PATCH
    ) && path.starts_with("/api/")
        && path != "/api/settings"
        && path != "/api/webhook/test";
    let res = next.run(req).await;
    if is_write && res.status().is_success() {
        let url = tokio::task::spawn_blocking(|| {
            workday_core::db::connect()
                .ok()
                .map(|c| workday_core::db::get_setting(&c, "webhook_url"))
                .unwrap_or_default()
        })
        .await
        .unwrap_or_default();
        if !url.trim().is_empty() {
            let action = if path.contains("/schedule/assign") {
                "排班调整"
            } else if path.contains("/cover") {
                "顶班变更"
            } else if path.contains("/attendance") {
                "考勤变更"
            } else if path.contains("/calendar") {
                "节假日变更"
            } else if path.contains("/tasks") {
                "排班表变更"
            } else if path.contains("/persons") || path.contains("/rosters") {
                "人员/名单变更"
            } else {
                "数据更新"
            };
            let content = format!(
                "【智能排班】{}\n时间：{}\n操作：{} {}{}",
                action,
                workday_core::clock::now().format("%Y-%m-%d %H:%M"),
                method.as_str(),
                path,
                if query.is_empty() {
                    String::new()
                } else {
                    format!("?{}", query)
                }
            );
            if let Some(tx) = HOOK_TX.get() {
                let _ = tx.try_send(content);
            } else {
                std::thread::spawn(move || {
                    if let Err(e) = workday_core::push::send(&url, &content) {
                        eprintln!("[WARN] webhook 推送失败: {}", e);
                    }
                });
            }
        }
    }
    res
}

async fn webhook_test() -> Response {
    let url = tokio::task::spawn_blocking(|| {
        workday_core::db::connect()
            .ok()
            .map(|c| workday_core::db::get_setting(&c, "webhook_url"))
            .unwrap_or_default()
    })
    .await
    .unwrap_or_default();
    if url.trim().is_empty() {
        return json_response(
            StatusCode::BAD_REQUEST,
            &serde_json::json!({ "error": "请先填写并保存 Webhook 地址" }),
        );
    }
    let content = "【智能排班】测试消息：连接正常，后续排班变更会推送到这里。".to_string();
    let c2 = content.clone();
    let r = tokio::task::spawn_blocking(move || workday_core::push::send(&url, &content)).await;
    match r {
        Ok(Ok(o)) => {
            log_hook(true, o.status, o.platform, &c2, "");
            json_response(
                StatusCode::OK,
                &serde_json::json!({
                    "ok": true, "status": o.status, "platform": o.platform, "detail": o.detail
                }),
            )
        }
        Ok(Err(e)) => {
            log_hook(false, 0, "", &c2, &e);
            json_response(
                StatusCode::BAD_GATEWAY,
                &serde_json::json!({ "error": format!("推送失败：{e}") }),
            )
        }
        Err(e) => json_response(
            StatusCode::INTERNAL_SERVER_ERROR,
            &serde_json::json!({ "error": e.to_string() }),
        ),
    }
}

fn json_response(status: StatusCode, v: &Value) -> Response {
    let body = v.to_string();
    Response::builder()
        .status(status)
        .header(header::CONTENT_TYPE, "application/json; charset=utf-8")
        .header(header::CONTENT_LENGTH, body.len().to_string())
        .header(header::CACHE_CONTROL, "no-store")
        .body(Body::from(body))
        .unwrap()
}

fn scope_filter(v: Value, ident: &Identity, key: &str) -> h::Res {
    if !ident.scoped {
        return Ok(v);
    }
    let arr = v.as_array().cloned().unwrap_or_default();
    Ok(Value::Array(
        arr.into_iter()
            .filter(|x| {
                x.get(key)
                    .and_then(|y| y.as_i64())
                    .map(|id| ident.rosters.contains(&id))
                    .unwrap_or(false)
            })
            .collect(),
    ))
}

async fn with_conn<T>(f: T) -> Response
where
    T: FnOnce(&Connection) -> h::Res + Send + 'static,
{
    let out = tokio::task::spawn_blocking(move || -> Result<Value, (u16, String)> {
        let conn = workday_core::db::connect().map_err(|e| (500, e.to_string()))?;
        conn.execute_batch("BEGIN").map_err(|e| (500, e.to_string()))?;
        let res = f(&conn);
        match res {
            Ok(v) => {
                conn.execute_batch("COMMIT").map_err(|e| (500, e.to_string()))?;
                Ok(v)
            }
            Err(e) => {
                let _ = conn.execute_batch("ROLLBACK");
                Err(e)
            }
        }
    })
    .await;
    match out {
        Ok(Ok(v)) => json_response(StatusCode::OK, &v),
        Ok(Err((code, msg))) => {
            let status = StatusCode::from_u16(code).unwrap_or(StatusCode::BAD_REQUEST);
            json_response(status, &serde_json::json!({ "error": msg }))
        }
        Err(e) => json_response(
            StatusCode::INTERNAL_SERVER_ERROR,
            &serde_json::json!({ "error": e.to_string() }),
        ),
    }
}

async fn with_conn_logged<F>(action: &'static str, label: String, f: F) -> Response
where
    F: FnOnce(&Connection) -> h::Res + Send + 'static,
{
    let out = tokio::task::spawn_blocking(move || -> Result<(Value, Option<i64>), (u16, String)> {
        let conn = pool().acquire().map_err(|e| (500u16, e.to_string()))?;
        conn.execute_batch("BEGIN").map_err(|e| (500u16, e.to_string()))?;
        let res = f(&conn);
        match res {
            Ok(v) => {
                let aid = workday_core::audit::record(
                    &conn,
                    action,
                    &label,
                    &serde_json::json!({ "tables": [] }),
                )
                .ok();
                conn.execute_batch("COMMIT").map_err(|e| (500u16, e.to_string()))?;
                pool().release(conn);
                Ok((v, aid))
            }
            Err(e) => {
                let _ = conn.execute_batch("ROLLBACK");
                pool().release(conn);
                Err(e)
            }
        }
    })
    .await;
    match out {
        Ok(Ok((v, aid))) => {
            let mut r = json_response(StatusCode::OK, &v);
            if let Some(id) = aid {
                if let Ok(hv) = axum::http::HeaderValue::from_str(&id.to_string()) {
                    r.headers_mut().insert("x-audit-id", hv);
                }
            }
            r
        }
        Ok(Err((code, msg))) => {
            let status = StatusCode::from_u16(code).unwrap_or(StatusCode::BAD_REQUEST);
            json_response(status, &serde_json::json!({ "error": msg }))
        }
        Err(e) => json_response(
            StatusCode::INTERNAL_SERVER_ERROR,
            &serde_json::json!({ "error": e.to_string() }),
        ),
    }
}

async fn with_conn_audit<F>(
    action: &'static str,
    label: String,
    tables: &'static [&'static str],
    f: F,
) -> Response
where
    F: FnOnce(&Connection) -> h::Res + Send + 'static,
{
    let out = tokio::task::spawn_blocking(move || -> Result<(Value, Option<i64>), (u16, String)> {
        let conn = pool().acquire().map_err(|e| (500u16, e.to_string()))?;
        conn.execute_batch("BEGIN").map_err(|e| (500u16, e.to_string()))?;
        let before = workday_core::audit::snap(&conn, tables).ok();
        let res = f(&conn);
        match res {
            Ok(v) => {
                let mut aid = None;
                if let Some(before) = before {
                    if let Ok(after) = workday_core::audit::snap(&conn, tables) {
                        if let Some(diff) = workday_core::audit::diff(&before, &after) {
                            match workday_core::audit::record(&conn, action, &label, &diff) {
                                Ok(id) => aid = Some(id),
                                Err(e) => eprintln!("[WARN] 审计写入失败: {}", e),
                            }
                        }
                    }
                }
                conn.execute_batch("COMMIT").map_err(|e| (500u16, e.to_string()))?;
                pool().release(conn);
                Ok((v, aid))
            }
            Err(e) => {
                let _ = conn.execute_batch("ROLLBACK");
                pool().release(conn);
                Err(e)
            }
        }
    })
    .await;
    match out {
        Ok(Ok((v, aid))) => {
            let mut r = json_response(StatusCode::OK, &v);
            if let Some(id) = aid {
                if let Ok(hv) = axum::http::HeaderValue::from_str(&id.to_string()) {
                    r.headers_mut().insert("x-audit-id", hv);
                }
            }
            r
        }
        Ok(Err((code, msg))) => {
            let status = StatusCode::from_u16(code).unwrap_or(StatusCode::BAD_REQUEST);
            json_response(status, &serde_json::json!({ "error": msg }))
        }
        Err(e) => json_response(
            StatusCode::INTERNAL_SERVER_ERROR,
            &serde_json::json!({ "error": e.to_string() }),
        ),
    }
}

async fn with_conn_audit_range<F>(
    action: &'static str,
    label: String,
    start: String,
    end: String,
    f: F,
) -> Response
where
    F: FnOnce(&Connection) -> h::Res + Send + 'static,
{
    let out = tokio::task::spawn_blocking(move || -> Result<(Value, Option<i64>), (u16, String)> {
        let conn = pool().acquire().map_err(|e| (500u16, e.to_string()))?;
        conn.execute_batch("BEGIN").map_err(|e| (500u16, e.to_string()))?;
        let snap = |c: &Connection| -> Result<std::collections::HashMap<String, Vec<Value>>, String> {
            let mut m = std::collections::HashMap::new();
            m.insert(
                "schedules".to_string(),
                workday_core::audit::snap_table_where(
                    c,
                    "schedules",
                    "date>=?1 AND date<=?2",
                    &start,
                    &end,
                )?,
            );
            m.insert(
                "attendance".to_string(),
                workday_core::audit::snap_table_where(
                    c,
                    "attendance",
                    "date>=?1 AND date<=?2",
                    &start,
                    &end,
                )?,
            );
            Ok(m)
        };
        let before = snap(&conn).ok();
        let res = f(&conn);
        match res {
            Ok(v) => {
                let mut aid = None;
                if let Some(before) = before {
                    if let Ok(after) = snap(&conn) {
                        if let Some(diff) = workday_core::audit::diff(&before, &after) {
                            match workday_core::audit::record(&conn, action, &label, &diff) {
                                Ok(id) => aid = Some(id),
                                Err(e) => eprintln!("[WARN] 审计写入失败: {}", e),
                            }
                        }
                    }
                }
                conn.execute_batch("COMMIT").map_err(|e| (500u16, e.to_string()))?;
                pool().release(conn);
                Ok((v, aid))
            }
            Err(e) => {
                let _ = conn.execute_batch("ROLLBACK");
                pool().release(conn);
                Err(e)
            }
        }
    })
    .await;
    match out {
        Ok(Ok((v, aid))) => {
            let mut r = json_response(StatusCode::OK, &v);
            if let Some(id) = aid {
                if let Ok(hv) = axum::http::HeaderValue::from_str(&id.to_string()) {
                    r.headers_mut().insert("x-audit-id", hv);
                }
            }
            r
        }
        Ok(Err((code, msg))) => {
            let status = StatusCode::from_u16(code).unwrap_or(StatusCode::BAD_REQUEST);
            json_response(status, &serde_json::json!({ "error": msg }))
        }
        Err(e) => json_response(
            StatusCode::INTERNAL_SERVER_ERROR,
            &serde_json::json!({ "error": e.to_string() }),
        ),
    }
}

fn sarg(b: &Value, k: &str) -> String {
    b.get(k).and_then(|v| v.as_str()).unwrap_or("").to_string()
}

fn arg(q: &HashMap<String, String>, k: &str) -> String {
    q.get(k).cloned().unwrap_or_default()
}
fn arg_i(q: &HashMap<String, String>, k: &str) -> Option<i64> {
    q.get(k).and_then(|v| v.trim().parse::<i64>().ok())
}

async fn auth_verify() -> Response {
    json_response(
        StatusCode::OK,
        &serde_json::json!({ "ok": true, "role": "admin" }),
    )
}

async fn login(Extension(ident): Extension<Identity>, axum::Json(b): axum::Json<Value>) -> Response {
    let username = sarg(&b, "username");
    let password = sarg(&b, "password");
    if username.trim().is_empty() || password.is_empty() {
        return json_response(
            StatusCode::BAD_REQUEST,
            &serde_json::json!({ "error": "请输入用户名和密码" }),
        );
    }
    if is_blocked(&ident.ip) {
        return json_response(
            StatusCode::TOO_MANY_REQUESTS,
            &serde_json::json!({ "error": "登录尝试过多，请 5 分钟后再试" }),
        );
    }
    let audit_user = username.trim().to_string();
    let audit_ip = ident.ip.clone();
    let out = tokio::task::spawn_blocking(move || -> Result<Value, String> {
        let c = workday_core::db::connect().map_err(|e| e.to_string())?;
        let u = workday_core::auth::verify_login(&c, username.trim(), &password)
            .ok_or_else(|| "用户名或密码不正确".to_string())?;
        let (token, expires) = workday_core::auth::create_session(&c, u.id, &u.role)?;
        Ok(serde_json::json!({
            "token": token, "username": u.username, "role": u.role, "expires_at": expires
        }))
    })
    .await;
    match out {
        Ok(Ok(v)) => {
            reset_fail(&ident.ip);
            {
                let u = audit_user.clone();
                let ip = audit_ip.clone();
                let _ = tokio::task::spawn_blocking(move || {
                    if let Ok(c) = workday_core::db::connect() {
                        let _ = workday_core::audit::record_as(
                            &c,
                            "登录",
                            &format!("用户 {} 登录", u),
                            &serde_json::json!({"tables":[]}),
                            &u,
                            &ip,
                        );
                    }
                })
                .await;
            }
            json_response(StatusCode::OK, &v)
        }
        Ok(Err(e)) => {
            note_fail(&ident.ip);
            {
                let u = audit_user.clone();
                let ip = audit_ip.clone();
                let _ = tokio::task::spawn_blocking(move || {
                    if let Ok(c) = workday_core::db::connect() {
                        let _ = workday_core::audit::record_as(
                            &c,
                            "登录失败",
                            &format!("用户 {} 登录失败", u),
                            &serde_json::json!({"tables":[]}),
                            &u,
                            &ip,
                        );
                    }
                })
                .await;
            }
            json_response(
                StatusCode::UNAUTHORIZED,
                &serde_json::json!({ "error": e, "code": "bad_credentials" }),
            )
        }
        Err(e) => json_response(
            StatusCode::INTERNAL_SERVER_ERROR,
            &serde_json::json!({ "error": e.to_string() }),
        ),
    }
}

async fn setup(Extension(ident): Extension<Identity>, axum::Json(b): axum::Json<Value>) -> Response {
    let username = sarg(&b, "username");
    let password = sarg(&b, "password");
    let (users, legacy) = tokio::task::spawn_blocking(|| {
        match workday_core::db::connect() {
            Ok(c) => (
                workday_core::auth::count_users(&c),
                workday_core::db::get_setting(&c, "admin_token"),
            ),
            Err(_) => (0, String::new()),
        }
    })
    .await
    .unwrap_or((0, String::new()));
    if users > 0 || !legacy.trim().is_empty() {
        return json_response(
            StatusCode::BAD_REQUEST,
            &serde_json::json!({ "error": "系统已完成初始化，请直接登录" }),
        );
    }
    let out = tokio::task::spawn_blocking(move || -> Result<Value, String> {
        let c = workday_core::db::connect().map_err(|e| e.to_string())?;
        let id = workday_core::auth::create_user(&c, &username, &password, "admin")?;
        let (token, expires) = workday_core::auth::create_session(&c, id, "admin")?;
        Ok(serde_json::json!({
            "token": token, "username": username.trim(), "role": "admin", "expires_at": expires
        }))
    })
    .await;
    match out {
        Ok(Ok(v)) => {
            reset_fail(&ident.ip);
            json_response(StatusCode::OK, &v)
        }
        Ok(Err(e)) => json_response(StatusCode::BAD_REQUEST, &serde_json::json!({ "error": e })),
        Err(e) => json_response(
            StatusCode::INTERNAL_SERVER_ERROR,
            &serde_json::json!({ "error": e.to_string() }),
        ),
    }
}

async fn logout(
    Extension(ident): Extension<Identity>,
    headers: axum::http::HeaderMap,
) -> Response {
    let actor = if ident.username.is_empty() {
        "anonymous".to_string()
    } else {
        ident.username.clone()
    };
    let ip = ident.ip.clone();
    let _ = tokio::task::spawn_blocking(move || {
        if let Ok(c) = workday_core::db::connect() {
            let _ = workday_core::audit::record_as(
                &c,
                "退出登录",
                &format!("用户 {} 退出", actor),
                &serde_json::json!({"tables":[]}),
                &actor,
                &ip,
            );
        }
    })
    .await;
    if let Some(tok) = session_from_headers(&headers) {
        let _ = tokio::task::spawn_blocking(move || {
            if let Ok(c) = workday_core::db::connect() {
                workday_core::auth::revoke_session(&c, &tok);
            }
        })
        .await;
    }
    json_response(StatusCode::OK, &serde_json::json!({ "ok": true }))
}

async fn me(Extension(ident): Extension<Identity>) -> Response {
    let (users, legacy) = tokio::task::spawn_blocking(|| {
        match workday_core::db::connect() {
            Ok(c) => (
                workday_core::auth::count_users(&c),
                workday_core::db::get_setting(&c, "admin_token"),
            ),
            Err(_) => (0, String::new()),
        }
    })
    .await
    .unwrap_or((0, String::new()));
    let mode = if !ident.username.is_empty() {
        "user"
    } else if ident.role == "admin" {
        "open"
    } else {
        "anonymous"
    };
    json_response(
        StatusCode::OK,
        &serde_json::json!({
            "mode": mode,
            "username": ident.username,
            "role": ident.role,
            "users": users,
            "configured": users > 0 || !legacy.trim().is_empty(),
            "admin_token_set": !legacy.trim().is_empty(),
        }),
    )
}

async fn users_list() -> Response {
    with_conn(|c| Ok(workday_core::auth::list_users(c))).await
}

async fn users_create(axum::Json(b): axum::Json<Value>) -> Response {
    let u = sarg(&b, "username");
    let p = sarg(&b, "password");
    let r = {
        let r = sarg(&b, "role");
        if r.is_empty() { "scheduler".to_string() } else { r }
    };
    let label = format!("新增用户：{}（{}）", u, r);
    with_conn_logged("新增用户", label, move |c| {
        workday_core::auth::create_user(c, &u, &p, &r)
            .map(|id| serde_json::json!({ "id": id }))
            .map_err(|e| (400u16, e))
    })
    .await
}

async fn users_update(AxPath(id): AxPath<i64>, axum::Json(b): axum::Json<Value>) -> Response {
    let role = b.get("role").and_then(|x| x.as_str()).map(|s| s.to_string());
    let active = b.get("active").and_then(|x| x.as_bool());
    let pw = b.get("password").and_then(|x| x.as_str()).map(|s| s.to_string());
    let rosters = b.get("rosters").and_then(|x| x.as_array()).map(|a| {
        a.iter().filter_map(|v| v.as_i64()).collect::<Vec<i64>>()
    });
    let label = format!(
        "修改用户 #{}（角色={:?} 启用={:?}{}{}）",
        id,
        role,
        active,
        if pw.is_some() { " 重置密码" } else { "" },
        rosters.as_ref().map(|r| format!(" 名单={:?}", r)).unwrap_or_default()
    );
    with_conn_logged("修改用户", label, move |c| {
        workday_core::auth::update_user(c, id, role.as_deref(), active, pw.as_deref())
            .map_err(|e| (400u16, e))?;
        if let Some(rs) = rosters {
            workday_core::auth::set_user_rosters(c, id, &rs).map_err(|e| (400u16, e))?;
        }
        Ok(serde_json::json!({ "ok": true }))
    })
    .await
}

async fn users_delete(AxPath(id): AxPath<i64>) -> Response {
    with_conn_logged("停用用户", format!("停用用户 #{}", id), move |c| {
        workday_core::auth::delete_user(c, id)
            .map(|_| serde_json::json!({ "ok": true }))
            .map_err(|e| (400u16, e))
    })
    .await
}

async fn ics_token_ep() -> Response {
    let out = tokio::task::spawn_blocking(|| -> Result<String, String> {
        let c = workday_core::db::connect().map_err(|e| e.to_string())?;
        let mut t = workday_core::db::get_setting(&c, "ics_token");
        if t.trim().is_empty() {
            t = workday_core::auth::random_token();
            workday_core::db::set_setting(&c, "ics_token", &t).map_err(|e| e.to_string())?;
        }
        Ok(t)
    })
    .await;
    match out {
        Ok(Ok(t)) => json_response(StatusCode::OK, &serde_json::json!({ "token": t })),
        Ok(Err(e)) => json_response(
            StatusCode::INTERNAL_SERVER_ERROR,
            &serde_json::json!({ "error": e }),
        ),
        Err(e) => json_response(
            StatusCode::INTERNAL_SERVER_ERROR,
            &serde_json::json!({ "error": e.to_string() }),
        ),
    }
}

async fn ics_allowed(token: Option<String>) -> bool {
    let (ics, admin) = tokio::task::spawn_blocking(|| {
        match workday_core::db::connect() {
            Ok(c) => (
                workday_core::db::get_setting(&c, "ics_token"),
                workday_core::db::get_setting(&c, "admin_token"),
            ),
            Err(_) => (String::new(), String::new()),
        }
    })
    .await
    .unwrap_or((String::new(), String::new()));
    if ics.trim().is_empty() && admin.trim().is_empty() {
        return true;
    }
    let t = token.unwrap_or_default();
    (!ics.trim().is_empty() && t == ics.trim()) || (!admin.trim().is_empty() && t == admin.trim())
}

fn ics_response(body: String, filename: &str) -> Response {
    Response::builder()
        .status(StatusCode::OK)
        .header(header::CONTENT_TYPE, "text/calendar; charset=utf-8")
        .header(header::CONTENT_DISPOSITION, format!("inline; filename=\"{}\"", filename))
        .header(header::CACHE_CONTROL, "no-store")
        .body(Body::from(body))
        .unwrap()
}

async fn task_ics_ep(AxPath(id): AxPath<i64>, Query(q): Q) -> Response {
    let token = q.get("token").cloned();
    if !ics_allowed(token).await {
        return Response::builder()
            .status(StatusCode::UNAUTHORIZED)
            .header(header::CONTENT_TYPE, "text/plain; charset=utf-8")
            .body(Body::from("invalid token"))
            .unwrap();
    }
    let (def_from, def_to) = workday_core::ics::default_range();
    let from = q.get("from").cloned().filter(|s| !s.is_empty()).unwrap_or(def_from);
    let to = q.get("to").cloned().filter(|s| !s.is_empty()).unwrap_or(def_to);
    let r = tokio::task::spawn_blocking(move || {
        let c = workday_core::db::connect().map_err(|e| e.to_string())?;
        workday_core::ics::task_ics(&c, id, &from, &to)
    })
    .await;
    match r {
        Ok(Ok(body)) => ics_response(body, &format!("task-{}.ics", id)),
        Ok(Err(e)) => Response::builder()
            .status(StatusCode::BAD_REQUEST)
            .header(header::CONTENT_TYPE, "text/plain; charset=utf-8")
            .body(Body::from(e))
            .unwrap(),
        Err(e) => Response::builder()
            .status(StatusCode::INTERNAL_SERVER_ERROR)
            .body(Body::from(e.to_string()))
            .unwrap(),
    }
}

async fn person_ics_ep(AxPath(id): AxPath<i64>, Query(q): Q) -> Response {
    let token = q.get("token").cloned();
    if !ics_allowed(token).await {
        return Response::builder()
            .status(StatusCode::UNAUTHORIZED)
            .header(header::CONTENT_TYPE, "text/plain; charset=utf-8")
            .body(Body::from("invalid token"))
            .unwrap();
    }
    let (def_from, def_to) = workday_core::ics::default_range();
    let from = q.get("from").cloned().filter(|s| !s.is_empty()).unwrap_or(def_from);
    let to = q.get("to").cloned().filter(|s| !s.is_empty()).unwrap_or(def_to);
    let r = tokio::task::spawn_blocking(move || {
        let c = workday_core::db::connect().map_err(|e| e.to_string())?;
        workday_core::ics::person_ics(&c, id, &from, &to)
    })
    .await;
    match r {
        Ok(Ok(body)) => ics_response(body, &format!("person-{}.ics", id)),
        Ok(Err(e)) => Response::builder()
            .status(StatusCode::BAD_REQUEST)
            .header(header::CONTENT_TYPE, "text/plain; charset=utf-8")
            .body(Body::from(e))
            .unwrap(),
        Err(e) => Response::builder()
            .status(StatusCode::INTERNAL_SERVER_ERROR)
            .body(Body::from(e.to_string()))
            .unwrap(),
    }
}

async fn monthly_report_ep(Query(q): Q) -> Response {
    let now = workday_core::clock::now();
    let year = arg_i(&q, "year").filter(|y| *y > 0).unwrap_or(now.year() as i64) as i32;
    let month = arg_i(&q, "month")
        .filter(|m| (1..=12).contains(m))
        .unwrap_or(now.month() as i64) as u32;
    let r = tokio::task::spawn_blocking(move || {
        let c = workday_core::db::connect().map_err(|e| e.to_string())?;
        workday_core::report::monthly_xlsx(&c, year, month)
    })
    .await;
    let name = format!("report-{:04}-{:02}.xlsx", year, month);
    match r {
        Ok(Ok(b)) => file_response(
            b,
            "application/vnd.openxmlformats-officedocument.spreadsheetml.sheet",
            &name,
        ),
        Ok(Err(e)) => json_response(
            StatusCode::INTERNAL_SERVER_ERROR,
            &serde_json::json!({ "error": e }),
        ),
        Err(e) => json_response(
            StatusCode::INTERNAL_SERVER_ERROR,
            &serde_json::json!({ "error": e.to_string() }),
        ),
    }
}

async fn all_persons_get(Extension(ident): Extension<Identity>) -> Response {
    with_conn(move |c| {
        let v = workday_core::handlers::all_persons(c);
        scope_filter(v, &ident, "roster_id")
    })
    .await
}

async fn requests_get(Query(q): Q) -> Response {
    let st = arg(&q, "status");
    with_conn(move |c| {
        let s = if st.is_empty() { None } else { Some(st.as_str()) };
        workday_core::requests::list(c, s)
    })
    .await
}

async fn request_create(
    Extension(ident): Extension<Identity>,
    axum::Json(b): axum::Json<Value>,
) -> Response {
    let actor = if ident.username.is_empty() {
        "anonymous".to_string()
    } else {
        ident.username.clone()
    };
    with_conn(move |c| workday_core::requests::create(c, &b, &actor)).await
}

async fn request_approve(
    AxPath(id): AxPath<i64>,
    Extension(ident): Extension<Identity>,
    axum::Json(b): axum::Json<Value>,
) -> Response {
    let note = sarg(&b, "note");
    let actor = ident.username.clone();
    with_conn_audit(
        "审批申请",
        format!("通过申请 #{}", id),
        &["schedules", "attendance"],
        move |c| workday_core::requests::review(c, id, true, &note, &actor),
    )
    .await
}

async fn request_reject(
    AxPath(id): AxPath<i64>,
    Extension(ident): Extension<Identity>,
    axum::Json(b): axum::Json<Value>,
) -> Response {
    let note = sarg(&b, "note");
    let actor = ident.username.clone();
    with_conn(move |c| workday_core::requests::review(c, id, false, &note, &actor)).await
}

async fn request_cancel(AxPath(id): AxPath<i64>, Extension(ident): Extension<Identity>) -> Response {
    let actor = ident.username.clone();
    with_conn(move |c| workday_core::requests::cancel(c, id, &actor)).await
}

async fn request_revoke(AxPath(id): AxPath<i64>, Extension(ident): Extension<Identity>) -> Response {
    let actor = ident.username.clone();
    with_conn_audit(
        "撤销审批",
        format!("撤销已通过申请 #{}", id),
        &["schedules", "attendance"],
        move |c| workday_core::requests::revoke(c, id, &actor),
    )
    .await
}

async fn healthz() -> Response {
    let ok = tokio::task::spawn_blocking(|| {
        workday_core::db::connect()
            .and_then(|c| c.query_row("SELECT 1", [], |r| r.get::<_, i64>(0)))
            .is_ok()
    })
    .await
    .unwrap_or(false);
    if ok {
        json_response(StatusCode::OK, &serde_json::json!({ "ok": true, "db": "ok" }))
    } else {
        json_response(
            StatusCode::SERVICE_UNAVAILABLE,
            &serde_json::json!({ "ok": false, "db": "error" }),
        )
    }
}

async fn version_info() -> Response {
    json_response(
        StatusCode::OK,
        &serde_json::json!({
            "name": "智能排班系统",
            "version": env!("CARGO_PKG_VERSION"),
            "tz": workday_core::clock::tz_name(),
            "now": workday_core::clock::now().to_rfc3339(),
            "db": workday_core::db::db_path().to_string_lossy(),
            "pid": std::process::id(),
        }),
    )
}

async fn api_meta() -> Response {
    with_conn(|c| workday_core::api::meta(c).map(h::ok).map_err(|e| (500, e.to_string()))?).await
}

async fn permissions_get() -> Response {
    with_conn(h::get_permissions).await
}
async fn permissions_post(axum::Json(b): axum::Json<Value>) -> Response {
    let label = format!("新增权限：{}", sarg(&b, "name"));
    with_conn_audit("新增权限", label, &["permissions"], move |c| h::post_permissions(c, &b)).await
}
async fn permissions_put(AxPath(id): AxPath<i64>, axum::Json(b): axum::Json<Value>) -> Response {
    let label = format!("修改权限 #{}：{}", id, sarg(&b, "name"));
    with_conn_audit("修改权限", label, &["permissions"], move |c| h::put_permissions(c, id, &b)).await
}
async fn permissions_del(AxPath(id): AxPath<i64>) -> Response {
    with_conn_audit("删除权限", format!("删除权限 #{}", id), &["permissions", "persons"], move |c| h::delete_permissions(c, id)).await
}

async fn categories_get() -> Response {
    with_conn(h::get_categories).await
}
async fn categories_put(AxPath(id): AxPath<i64>, axum::Json(b): axum::Json<Value>) -> Response {
    let label = format!("修改类别 #{}：{}", id, sarg(&b, "name"));
    with_conn_audit("修改类别", label, &["categories"], move |c| h::put_categories(c, id, &b)).await
}

async fn rosters_get(Extension(ident): Extension<Identity>) -> Response {
    with_conn(move |c| {
        let v = h::get_rosters(c)?;
        scope_filter(v, &ident, "id")
    })
    .await
}
async fn rosters_post(axum::Json(b): axum::Json<Value>) -> Response {
    let label = format!("新增名单：{}", sarg(&b, "name"));
    with_conn_audit("新增名单", label, &["rosters"], move |c| h::post_rosters(c, &b)).await
}
async fn rosters_put(AxPath(id): AxPath<i64>, axum::Json(b): axum::Json<Value>) -> Response {
    let label = format!("重命名名单 #{}：{}", id, sarg(&b, "name"));
    with_conn_audit("重命名名单", label, &["rosters"], move |c| h::put_rosters(c, id, &b)).await
}
async fn rosters_del(AxPath(id): AxPath<i64>) -> Response {
    with_conn_audit("删除名单", format!("删除名单 #{}", id), &["rosters", "persons"], move |c| h::delete_rosters(c, id)).await
}
async fn roster_persons(AxPath(id): AxPath<i64>) -> Response {
    with_conn(move |c| h::get_persons(c, id)).await
}

async fn persons_post(axum::Json(b): axum::Json<Value>) -> Response {
    let label = format!("新增人员：{}", sarg(&b, "name"));
    with_conn_audit("新增人员", label, &["persons"], move |c| h::post_persons(c, &b)).await
}
async fn persons_put(AxPath(id): AxPath<i64>, axum::Json(b): axum::Json<Value>) -> Response {
    let label = format!("修改人员 #{}：{}", id, sarg(&b, "name"));
    with_conn_audit("修改人员", label, &["persons"], move |c| h::put_persons(c, id, &b)).await
}
async fn persons_del(AxPath(id): AxPath<i64>) -> Response {
    with_conn_audit("停用人员", format!("停用人员 #{}", id), &["persons"], move |c| h::delete_persons(c, id)).await
}
async fn export_persons_ep(AxPath(id): AxPath<i64>) -> Response {
    let r = with_conn_bytes(move |c| h::export_persons(c, id)).await;
    bytes_or_err(r, "application/vnd.openxmlformats-officedocument.spreadsheetml.sheet", &format!("persons-{}.xlsx", id))
}

async fn export_stats_ep(Query(q): Q) -> Response {
    let year = arg_i(&q, "year").unwrap_or(0) as i32;
    let month = arg_i(&q, "month").unwrap_or(0);
    let name = if year == 0 {
        "stats-all.xlsx".to_string()
    } else if month == 0 {
        format!("stats-{}.xlsx", year)
    } else {
        format!("stats-{}-{:02}.xlsx", year, month)
    };
    let r = with_conn_bytes(move |c| h::export_stats(c, year, month)).await;
    bytes_or_err(r, "application/vnd.openxmlformats-officedocument.spreadsheetml.sheet", &name)
}

async fn export_schedule_ep(AxPath(id): AxPath<i64>, Query(q): Q) -> Response {
    let year = arg_i(&q, "year").unwrap_or(0) as i32;
    let month = arg_i(&q, "month").unwrap_or(0) as u32;
    let name = format!("schedule-{}-{:02}.xlsx", year, month);
    let r = with_conn_bytes(move |c| h::export_schedule(c, id, year, month)).await;
    bytes_or_err(r, "application/vnd.openxmlformats-officedocument.spreadsheetml.sheet", &name)
}

async fn backups_list() -> Response {
    let items = tokio::task::spawn_blocking(|| {
        let dir = workday_core::backup::backup_dir();
        let dir_s = dir.to_string_lossy().to_string();
        let list: Vec<Value> = workday_core::backup::list(&dir)
            .into_iter()
            .map(|(n, sz, t)| serde_json::json!({ "name": n, "size": sz, "mtime": t }))
            .collect();
        (dir_s, list)
    })
    .await
    .unwrap_or_else(|_| (String::new(), Vec::new()));
    json_response(
        StatusCode::OK,
        &serde_json::json!({ "dir": items.0, "items": items.1 }),
    )
}

async fn backup_file(AxPath(name): AxPath<String>) -> Response {
    if !workday_core::backup::valid_name(&name) {
        return json_response(
            StatusCode::BAD_REQUEST,
            &serde_json::json!({ "error": "非法备份文件名" }),
        );
    }
    let path = workday_core::backup::backup_dir().join(&name);
    match std::fs::read(&path) {
        Ok(b) => file_response(b, "application/octet-stream", &name),
        Err(_) => json_response(
            StatusCode::NOT_FOUND,
            &serde_json::json!({ "error": "备份文件不存在" }),
        ),
    }
}

async fn backup_restore(
    headers: axum::http::HeaderMap,
    axum::Json(b): axum::Json<Value>,
) -> Response {
    let name = sarg(&b, "name");
    let confirm = sarg(&b, "confirm_name");
    if confirm != name {
        return json_response(
            StatusCode::BAD_REQUEST,
            &serde_json::json!({ "error": "请完整输入备份文件名以确认还原" }),
        );
    }
    // 还原是高危操作：必须已设置管理员口令，并在本次请求中重新输入口令
    let token = tokio::task::spawn_blocking(|| {
        workday_core::db::connect()
            .ok()
            .map(|c| workday_core::db::get_setting(&c, "admin_token"))
            .unwrap_or_default()
    })
    .await
    .unwrap_or_default();
    if token.trim().is_empty() {
        return json_response(
            StatusCode::BAD_REQUEST,
            &serde_json::json!({ "error": "请先在「设置 → 访问口令」设置管理员口令后再使用还原" }),
        );
    }
    let reauth = headers
        .get("x-reauth-token")
        .and_then(|v| v.to_str().ok())
        .unwrap_or("")
        .trim()
        .to_string();
    if reauth != token.trim() {
        return json_response(
            StatusCode::FORBIDDEN,
            &serde_json::json!({ "error": "管理员口令不正确，无法还原" }),
        );
    }
    let r = tokio::task::spawn_blocking(move || {
        let dir = workday_core::backup::backup_dir();
        workday_core::backup::restore(&dir, &name)
    })
    .await;
    match r {
        Ok(Ok(n)) => {
            let label = n.clone();
            let aid = tokio::task::spawn_blocking(move || {
                if let Ok(conn) = workday_core::db::connect() {
                    workday_core::audit::record(
                        &conn,
                        "还原备份",
                        &label,
                        &serde_json::json!({ "tables": [] }),
                    )
                    .ok()
                } else {
                    None
                }
            })
            .await
            .ok()
            .flatten();
            let mut r = json_response(
                StatusCode::OK,
                &serde_json::json!({ "ok": true, "restored": n }),
            );
            if let Some(id) = aid {
                if let Ok(hv) = axum::http::HeaderValue::from_str(&id.to_string()) {
                    r.headers_mut().insert("x-audit-id", hv);
                }
            }
            r
        }
        Ok(Err(e)) => json_response(
            StatusCode::INTERNAL_SERVER_ERROR,
            &serde_json::json!({ "error": e }),
        ),
        Err(e) => json_response(
            StatusCode::INTERNAL_SERVER_ERROR,
            &serde_json::json!({ "error": e.to_string() }),
        ),
    }
}

async fn export_full() -> Response {
    let r = tokio::task::spawn_blocking(|| -> Result<Vec<u8>, String> {
        let conn = workday_core::db::connect().map_err(|e| e.to_string())?;
        workday_core::export::full_json(&conn)
    })
    .await;
    match r {
        Ok(Ok(b)) => file_response(
            b,
            "application/json; charset=utf-8",
            &format!(
                "workday-export-{}.json",
                workday_core::clock::now().format("%Y%m%d")
            ),
        ),
        Ok(Err(e)) => json_response(
            StatusCode::INTERNAL_SERVER_ERROR,
            &serde_json::json!({ "error": e }),
        ),
        Err(e) => json_response(
            StatusCode::INTERNAL_SERVER_ERROR,
            &serde_json::json!({ "error": e.to_string() }),
        ),
    }
}

async fn scenario_history_get(Query(q): Q) -> Response {
    let limit = arg_i(&q, "limit").unwrap_or(5);
    with_conn(move |c| h::scenario_history(c, limit)).await
}

async fn scenario_revert() -> Response {
    with_conn_logged(
        "撤销场景应用",
        "恢复上次场景应用前的设置与排班表".to_string(),
        |c| h::revert_scenario(c),
    )
    .await
}

async fn webhook_logs_get(Query(q): Q) -> Response {
    let limit = arg_i(&q, "limit").unwrap_or(10);
    with_conn(move |c| h::webhook_logs(c, limit)).await
}

async fn backup_verify() -> Response {
    let r = tokio::task::spawn_blocking(|| {
        let dir = workday_core::backup::backup_dir();
        let local = workday_core::backup::verify(&dir);
        let mirror = workday_core::db::connect()
            .ok()
            .map(|c| workday_core::db::get_setting(&c, "backup_mirror_dir"))
            .unwrap_or_default();
        let m = if mirror.trim().is_empty() {
            Vec::new()
        } else {
            workday_core::backup::verify(std::path::Path::new(mirror.trim()))
        };
        (local, m, mirror)
    })
    .await;
    match r {
        Ok((local, mirror, dir)) => json_response(
            StatusCode::OK,
            &serde_json::json!({ "local": local, "mirror": mirror, "mirror_dir": dir }),
        ),
        Err(e) => json_response(
            StatusCode::INTERNAL_SERVER_ERROR,
            &serde_json::json!({ "error": e.to_string() }),
        ),
    }
}

async fn backup_run() -> Response {
    let keep = tokio::task::spawn_blocking(|| {
        workday_core::db::connect()
            .ok()
            .map(|c| workday_core::db::get_setting(&c, "backup_keep"))
            .unwrap_or_else(|| "14".to_string())
    })
    .await
    .unwrap_or_else(|_| "14".to_string());
    let k: usize = keep.trim().parse().unwrap_or(14);
    let r = tokio::task::spawn_blocking(move || {
        let dir = workday_core::backup::backup_dir();
        workday_core::backup::run_once(&dir, k, true)
    })
    .await;
    match r {
        Ok(Ok(Some(p))) => json_response(
            StatusCode::OK,
            &serde_json::json!({ "ok": true, "name": p.file_name().map(|x| x.to_string_lossy().to_string()).unwrap_or_default() }),
        ),
        Ok(Ok(None)) => json_response(
            StatusCode::OK,
            &serde_json::json!({ "ok": true, "name": "" }),
        ),
        Ok(Err(e)) => json_response(
            StatusCode::INTERNAL_SERVER_ERROR,
            &serde_json::json!({ "error": e }),
        ),
        Err(e) => json_response(
            StatusCode::INTERNAL_SERVER_ERROR,
            &serde_json::json!({ "error": e.to_string() }),
        ),
    }
}

async fn backup_download() -> Response {
    let out = tokio::task::spawn_blocking(|| -> Result<Vec<u8>, String> {
        let conn = workday_core::db::connect().map_err(|e| e.to_string())?;
        workday_core::handlers::backup_db(&conn).map_err(|(_, m)| m)
    })
    .await;
    match out {
        Ok(Ok(b)) => file_response(b, "application/octet-stream", "data.db"),
        Ok(Err(m)) => json_response(StatusCode::INTERNAL_SERVER_ERROR, &serde_json::json!({ "error": m })),
        Err(e) => json_response(StatusCode::INTERNAL_SERVER_ERROR, &serde_json::json!({ "error": e.to_string() })),
    }
}

async fn roster_import(AxPath(id): AxPath<i64>, body: axum::body::Bytes) -> Response {
    let bytes = body.to_vec();
    let label = format!("名单 #{} 批量导入（{} 字节）", id, bytes.len());
    with_conn_audit("批量导入人员", label, &["persons"], move |c| h::import_persons(c, id, &bytes)).await
}

async fn persons_template() -> Response {
    let csv = h::persons_template_csv();
    Response::builder()
        .status(StatusCode::OK)
        .header(header::CONTENT_TYPE, "text/csv; charset=utf-8")
        .header(header::CONTENT_DISPOSITION, "attachment; filename=persons_template.csv")
        .header(header::CACHE_CONTROL, "no-store")
        .body(Body::from(csv))
        .unwrap()
}

async fn persons_restore(AxPath(id): AxPath<i64>) -> Response {
    with_conn_audit("恢复人员", format!("恢复人员 #{}", id), &["persons"], move |c| h::restore_persons(c, id)).await
}

async fn tasks_get(Extension(ident): Extension<Identity>) -> Response {
    with_conn(move |c| {
        let v = h::get_tasks(c)?;
        scope_filter(v, &ident, "roster_id")
    })
    .await
}
async fn tasks_post(axum::Json(b): axum::Json<Value>) -> Response {
    let label = format!("新增排班表：{}", sarg(&b, "name"));
    with_conn_audit(
        "新增排班表",
        label,
        &["tasks", "slots", "positions"],
        move |c| h::post_tasks(c, &b),
    )
    .await
}
async fn task_get(AxPath(id): AxPath<i64>) -> Response {
    with_conn(move |c| h::get_task(c, id)).await
}
async fn task_put(AxPath(id): AxPath<i64>, axum::Json(b): axum::Json<Value>) -> Response {
    let label = format!("修改排班表 #{}：{}", id, sarg(&b, "name"));
    with_conn_audit(
        "修改排班表",
        label,
        &["tasks", "slots", "positions", "schedules"],
        move |c| h::put_task(c, id, &b),
    )
    .await
}
async fn task_del(AxPath(id): AxPath<i64>) -> Response {
    with_conn_audit(
        "删除排班表",
        format!("删除排班表 #{}", id),
        &["tasks", "slots", "positions", "schedules"],
        move |c| h::delete_task(c, id),
    )
    .await
}
async fn task_on_duty(AxPath(id): AxPath<i64>, Query(q): Q) -> Response {
    let at = arg(&q, "at");
    let at = if at.is_empty() { None } else { Some(at) };
    with_conn(move |c| h::on_duty(c, id, at.as_deref())).await
}

async fn task_on_duty_webhook(AxPath(id): AxPath<i64>, Query(q): Q) -> Response {
    let at = arg(&q, "at");
    let at = if at.is_empty() { None } else { Some(at) };
    with_conn(move |c| h::on_duty(c, id, at.as_deref())).await
}

async fn task_generate(AxPath(id): AxPath<i64>, axum::Json(b): axum::Json<Value>) -> Response {
    let y = b.get("year").and_then(|v| v.as_i64()).unwrap_or(0);
    let m = b.get("month").and_then(|v| v.as_i64()).unwrap_or(0);
    let label = format!("自动排班 任务{} {}年{}月", id, y, m);
    let start = format!("{:04}-{:02}-01", y, m);
    let end = format!("{:04}-{:02}-31", y, m);
    with_conn_audit_range("自动排班", label, start, end, move |c| h::generate(c, id, &b)).await
}
async fn task_schedule(AxPath(id): AxPath<i64>, Query(q): Q) -> Response {
    let year = arg_i(&q, "year").unwrap_or(0) as i32;
    let month = arg_i(&q, "month").unwrap_or(0) as u32;
    with_conn(move |c| h::get_schedule(c, id, year, month)).await
}

async fn assign_put(axum::Json(b): axum::Json<Value>) -> Response {
    let tid = h::arg_i64(&b, "task_id").unwrap_or(0);
    let label = format!(
        "任务{} {} 岗位{} 人员{}",
        tid,
        sarg(&b, "date"),
        b.get("position_id").and_then(|v| v.as_i64()).unwrap_or(0),
        b.get("person_id").and_then(|v| v.as_i64()).map(|x| x.to_string()).unwrap_or_else(|| "清空".into())
    );
    let day = sarg(&b, "date");
    with_conn_audit_range("调整排班", label, day.clone(), day, move |c| h::assign(c, tid, &b)).await
}

async fn attendance_get(Query(q): Q) -> Response {
    let date = arg(&q, "date");
    with_conn(move |c| h::get_attendance(c, &date)).await
}
async fn attendance_post(axum::Json(b): axum::Json<Value>) -> Response {
    let label = format!(
        "人员{} {} {}",
        b.get("person_id").and_then(|v| v.as_i64()).unwrap_or(0),
        sarg(&b, "date"),
        sarg(&b, "kind")
    );
    let day = sarg(&b, "date");
    with_conn_audit_range("录入考勤", label, day.clone(), day, move |c| h::post_attendance(c, &b)).await
}
async fn attendance_range(axum::Json(b): axum::Json<Value>) -> Response {
    let label = format!(
        "人员{} {}~{} {}",
        b.get("person_id").and_then(|v| v.as_i64()).unwrap_or(0),
        sarg(&b, "start"),
        sarg(&b, "end"),
        sarg(&b, "kind")
    );
    let s0 = sarg(&b, "start");
    let e0 = sarg(&b, "end");
    with_conn_audit_range("批量考勤", label, s0, e0, move |c| h::post_attendance_range(c, &b)).await
}
async fn attendance_del(Query(q): Q) -> Response {
    let pid = arg_i(&q, "person_id").unwrap_or(0);
    let date = arg(&q, "date");
    let label = format!("人员{} {}", pid, date);
    let day = date.clone();
    with_conn_audit_range("删除考勤", label, day.clone(), day, move |c| h::delete_attendance(c, pid, &date)).await
}

async fn att_kinds_get() -> Response {
    with_conn(h::get_att_kinds).await
}
async fn att_kinds_put(axum::Json(b): axum::Json<Value>) -> Response {
    with_conn_audit("修改考勤类型", "考勤类型配置".to_string(), &["att_kinds"], move |c| h::put_att_kinds(c, &b)).await
}

async fn settings_get() -> Response {
    with_conn(h::get_settings).await
}
async fn settings_put(axum::Json(b): axum::Json<Value>) -> Response {
    let keys: Vec<String> = b
        .as_object()
        .map(|o| {
            o.keys()
                .filter(|k| k.as_str() != "admin_token")
                .cloned()
                .collect()
        })
        .unwrap_or_default();
    let label = if keys.is_empty() {
        "修改管理员口令".to_string()
    } else {
        format!("修改设置：{}", keys.join("、"))
    };
    with_conn_logged("修改设置", label, move |c| h::put_settings(c, &b)).await
}

async fn cover_suggest(Query(q): Q) -> Response {
    let tid = arg_i(&q, "task_id").unwrap_or(0);
    let date = arg(&q, "date");
    let pos = arg_i(&q, "position_id").unwrap_or(0);
    with_conn(move |c| h::cover_suggest(c, tid, &date, pos)).await
}
async fn cover_post(axum::Json(b): axum::Json<Value>) -> Response {
    let label = format!(
        "任务{} {} 岗位{} 顶班人{}",
        b.get("task_id").and_then(|v| v.as_i64()).unwrap_or(0),
        sarg(&b, "date"),
        b.get("position_id").and_then(|v| v.as_i64()).unwrap_or(0),
        b.get("person_id").and_then(|v| v.as_i64()).unwrap_or(0)
    );
    let day = sarg(&b, "date");
    with_conn_audit_range("应用顶班", label, day.clone(), day, move |c| h::cover_apply(c, &b)).await
}
async fn cover_del(Query(q): Q) -> Response {
    let tid = arg_i(&q, "task_id").unwrap_or(0);
    let date = arg(&q, "date");
    let pos = arg_i(&q, "position_id").unwrap_or(0);
    let label = format!("任务{} {} 岗位{}", tid, date, pos);
    let day = date.clone();
    with_conn_audit_range("撤销顶班", label, day.clone(), day, move |c| h::cover_remove(c, tid, &date, pos)).await
}

async fn scenarios_list() -> Response {
    with_conn(h::get_scenarios).await
}

async fn boost_add(AxPath(id): AxPath<i64>, axum::Json(b): axum::Json<Value>) -> Response {
    let label = format!(
        "任务{} 加强岗 {}（{} 个）",
        id,
        sarg(&b, "scope"),
        b.get("count").and_then(|x| x.as_i64()).unwrap_or(1)
    );
    with_conn_audit("自动添加加强岗", label, &["positions"], move |c| {
        h::add_boost_positions(c, id, &b)
    })
    .await
}

async fn periods_get(AxPath(id): AxPath<i64>) -> Response {
    with_conn(move |c| h::get_periods(c, id)).await
}
async fn periods_post(AxPath(id): AxPath<i64>, axum::Json(b): axum::Json<Value>) -> Response {
    let label = format!(
        "任务{} {}~{} {}",
        id,
        sarg(&b, "start"),
        sarg(&b, "end"),
        sarg(&b, "staffing_mode")
    );
    with_conn_audit("设置特殊时段", label, &["staffing_periods"], move |c| {
        h::post_period(c, id, &b)
    })
    .await
}
async fn period_del(AxPath(id): AxPath<i64>) -> Response {
    with_conn_audit(
        "删除特殊时段",
        format!("特殊时段 #{}", id),
        &["staffing_periods"],
        move |c| h::delete_period(c, id),
    )
    .await
}
async fn scenario_save(axum::Json(b): axum::Json<Value>) -> Response {
    let label = format!("保存场景：{}", sarg(&b, "name"));
    with_conn_audit("保存自定义场景", label, &["scenarios"], move |c| {
        h::save_scenario(c, &b)
    })
    .await
}
async fn scenario_del(AxPath(id): AxPath<i64>) -> Response {
    with_conn_audit(
        "删除自定义场景",
        format!("场景 #{}", id),
        &["scenarios"],
        move |c| h::delete_scenario(c, id),
    )
    .await
}

async fn scenario_apply(axum::Json(b): axum::Json<Value>) -> Response {
    let label = format!("场景：{}", sarg(&b, "scenario"));
    with_conn_logged("应用场景", label, move |c| h::apply_scenario(c, &b)).await
}

async fn calendar_get(Query(q): Q) -> Response {
    let year = arg_i(&q, "year").unwrap_or(0) as i32;
    let month = arg_i(&q, "month").filter(|m| (1..=12).contains(m)).map(|m| m as u32);
    with_conn(move |c| h::get_calendar(c, year, month)).await
}
async fn calendar_put(AxPath(date): AxPath<String>, axum::Json(b): axum::Json<Value>) -> Response {
    let label = format!("{} {}", date, sarg(&b, "kind"));
    with_conn_audit("设置日历", label, &["calendar_days"], move |c| h::put_calendar(c, &date, &b)).await
}
async fn calendar_del(AxPath(date): AxPath<String>) -> Response {
    let label = format!("恢复 {}", date);
    with_conn_audit("恢复日历默认", label, &["calendar_days"], move |c| h::delete_calendar(c, &date)).await
}
async fn calendar_batch(axum::Json(b): axum::Json<Value>) -> Response {
    let label = format!("{}~{} {}", sarg(&b, "start"), sarg(&b, "end"), sarg(&b, "kind"));
    with_conn_audit("批量设置日历", label, &["calendar_days"], move |c| h::batch_calendar(c, &b)).await
}
async fn calendar_fetch(axum::Json(b): axum::Json<Value>) -> Response {
    let year = b.get("year").and_then(|x| x.as_i64()).unwrap_or(0);
    let month = b
        .get("month")
        .and_then(|x| x.as_i64())
        .filter(|m| (1..=12).contains(m));
    let save = b.get("save").and_then(|x| x.as_bool()).unwrap_or(false);
    let preview_body = serde_json::json!({ "year": year, "month": month, "save": false });
    // 网络拉取放在事务之外，避免长时间占用数据库写锁
    let preview = tokio::task::spawn_blocking(move || -> Result<Value, (u16, String)> {
        let conn = workday_core::db::connect().map_err(|e| (500u16, e.to_string()))?;
        h::fetch_calendar(&conn, &preview_body)
    })
    .await;
    let preview = match preview {
        Ok(Ok(v)) => v,
        Ok(Err(e)) => {
            return json_response(
                StatusCode::from_u16(e.0).unwrap_or(StatusCode::BAD_REQUEST),
                &serde_json::json!({ "error": e.1 }),
            )
        }
        Err(e) => {
            return json_response(
                StatusCode::INTERNAL_SERVER_ERROR,
                &serde_json::json!({ "error": e.to_string() }),
            )
        }
    };
    if !save {
        return json_response(StatusCode::OK, &preview);
    }
    let items = preview
        .get("items")
        .and_then(|x| x.as_array())
        .cloned()
        .unwrap_or_default();
    let days: Vec<Value> = items
        .iter()
        .map(|x| {
            serde_json::json!({
                "date": x.get("date").cloned().unwrap_or(Value::Null),
                "name": x.get("name").cloned().unwrap_or(Value::Null),
                "isOffDay": x.get("kind").and_then(|k| k.as_str()) == Some("holiday"),
            })
        })
        .collect();
    let source = preview
        .get("source")
        .and_then(|x| x.as_str())
        .unwrap_or("network")
        .to_string();
    let warning = preview.get("warning").cloned().unwrap_or(Value::Null);
    let apply_body = serde_json::json!({
        "year": year, "month": month, "days": days, "save": true,
        "source": source, "warning": warning,
    });
    let label = format!(
        "{} 年{}",
        year,
        month
            .map(|m| format!("{} 月", m))
            .unwrap_or_else(|| "全年".into())
    );
    with_conn_audit("更新节假日", label, &["calendar_days"], move |c| {
        h::fetch_calendar(c, &apply_body)
    })
    .await
}
async fn calendar_import(axum::Json(b): axum::Json<Value>) -> Response {
    let label = format!(
        "导入 {} 年{}",
        b.get("year").and_then(|x| x.as_i64()).unwrap_or(0),
        b.get("month").and_then(|x| x.as_i64()).map(|m| format!("{} 月", m)).unwrap_or_else(|| "全年".into())
    );
    with_conn_audit("导入节假日", label, &["calendar_days"], move |c| h::import_calendar(c, &b)).await
}
async fn calendar_reset(axum::Json(b): axum::Json<Value>) -> Response {
    let label = format!("重置 {} 年", b.get("year").and_then(|x| x.as_i64()).unwrap_or(0));
    with_conn_audit("重置节假日", label, &["calendar_days"], move |c| h::reset_calendar(c, &b)).await
}
async fn calendar_export(Query(q): Q) -> Response {
    let year = arg_i(&q, "year").unwrap_or(0) as i32;
    let month = arg_i(&q, "month").filter(|m| (1..=12).contains(m)).map(|m| m as u32);
    let name = match month {
        Some(m) => format!("calendar-{}-{:02}.csv", year, m),
        None => format!("calendar-{}.csv", year),
    };
    let r = with_conn_bytes(move |c| h::export_calendar(c, year, month)).await;
    bytes_or_err(r, "text/csv; charset=utf-8", &name)
}

async fn audit_list(Query(q): Q) -> Response {
    let limit = arg_i(&q, "limit").unwrap_or(20);
    with_conn(move |c| {
        workday_core::audit::list(c, limit).map_err(|e| (500u16, e))
    })
    .await
}

async fn audit_undo(axum::Json(b): axum::Json<Value>) -> Response {
    let id = b.get("id").and_then(|v| v.as_i64());
    with_conn(move |c| match workday_core::audit::undo(c, id) {
        Ok(Some((aid, action, label))) => h::ok(serde_json::json!({
            "ok": true, "id": aid, "action": action, "label": label
        })),
        Ok(None) => Err((400u16, "没有可撤销的操作".to_string())),
        Err(e) => Err((500u16, e)),
    })
    .await
}

async fn stats_get(Query(q): Q) -> Response {
    let year = arg_i(&q, "year").unwrap_or(0) as i32;
    let month = arg_i(&q, "month").unwrap_or(0);
    with_conn(move |c| h::get_stats(c, year, month)).await
}
async fn stats_detail(Query(q): Q) -> Response {
    let pid = arg_i(&q, "person_id").unwrap_or(0);
    let tid = arg_i(&q, "task_id");
    let year = arg_i(&q, "year").unwrap_or(0) as i32;
    let month = arg_i(&q, "month").unwrap_or(0);
    if pid == 0 {
        return json_response(StatusCode::BAD_REQUEST, &serde_json::json!({"error":"缺少人员"}));
    }
    with_conn(move |c| h::get_stats_detail(c, pid, tid, year, month)).await
}

async fn selfcheck_get() -> Response {
    with_conn(h::selfcheck).await
}
async fn selfcheck_repair() -> Response {
    with_conn(h::repair_covers).await
}

fn file_response(bytes: Vec<u8>, content_type: &str, filename: &str) -> Response {
    Response::builder()
        .status(StatusCode::OK)
        .header(header::CONTENT_TYPE, content_type)
        .header(header::CONTENT_LENGTH, bytes.len().to_string())
        .header(
            header::CONTENT_DISPOSITION,
            format!("attachment; filename=\"{}\"", filename),
        )
        .header(header::CACHE_CONTROL, "no-store")
        .body(Body::from(bytes))
        .unwrap()
}

async fn with_conn_bytes<T>(f: T) -> Result<Vec<u8>, (u16, String)>
where
    T: FnOnce(&Connection) -> Result<Vec<u8>, (u16, String)> + Send + 'static,
{
    tokio::task::spawn_blocking(move || {
        let conn = pool().acquire().map_err(|e| (500u16, e.to_string()))?;
        conn.execute_batch("BEGIN").map_err(|e| (500u16, e.to_string()))?;
        let res = f(&conn);
        match res {
            Ok(v) => {
                let _ = conn.execute_batch("COMMIT");
                pool().release(conn);
                Ok(v)
            }
            Err(e) => {
                let _ = conn.execute_batch("ROLLBACK");
                pool().release(conn);
                Err(e)
            }
        }
    })
    .await
    .map_err(|e| (500u16, e.to_string()))?
}

fn bytes_or_err(r: Result<Vec<u8>, (u16, String)>, ct: &str, name: &str) -> Response {
    match r {
        Ok(b) => file_response(b, ct, name),
        Err((code, msg)) => {
            let st = StatusCode::from_u16(code).unwrap_or(StatusCode::BAD_REQUEST);
            json_response(st, &serde_json::json!({ "error": msg }))
        }
    }
}

fn safe_join(base: &Path, rel: &str) -> Option<PathBuf> {
    let rel = rel.replace('\\', "/");
    let mut out = PathBuf::from(base);
    for seg in rel.split('/') {
        if seg.is_empty() || seg == "." {
            continue;
        }
        if seg == ".." {
            return None;
        }
        out.push(seg);
    }
    for c in out.components() {
        if matches!(c, Component::ParentDir) {
            return None;
        }
    }
    Some(out)
}

fn serve_static(state: &AppState, rel: &str) -> Response {
    let path = match safe_join(&state.static_dir, rel) {
        Some(p) => p,
        None => return json_response(StatusCode::NOT_FOUND, &serde_json::json!({"error": "not found"})),
    };
    let raw = match std::fs::read(&path) {
        Ok(b) => b,
        Err(_) => {
            return json_response(
                StatusCode::NOT_FOUND,
                &serde_json::json!({"error": "not found"}),
            )
        }
    };
    let ext = path
        .extension()
        .and_then(|e| e.to_str())
        .unwrap_or("")
        .to_string();
    let mut body = raw;
    if ext == "html" && !state.version.is_empty() {
        let text = String::from_utf8_lossy(&body).to_string();
        let text = text
            .replace("/static/app.js", &format!("/static/app.js?v={}", state.version))
            .replace(
                "/static/style.css",
                &format!("/static/style.css?v={}", state.version),
            );
        body = text.into_bytes();
    }
    Response::builder()
        .status(StatusCode::OK)
        .header(header::CONTENT_TYPE, mime_of(&ext))
        .header(header::CONTENT_LENGTH, body.len().to_string())
        .header(
            header::CACHE_CONTROL,
            "no-store, no-cache, must-revalidate, max-age=0",
        )
        .header(header::PRAGMA, "no-cache")
        .header(header::EXPIRES, "0")
        .body(Body::from(body))
        .unwrap()
}

async fn index(State(state): State<AppState>) -> Response {
    serve_static(&state, "index.html")
}
async fn static_file(AxPath(rel): AxPath<String>, State(state): State<AppState>) -> Response {
    serve_static(&state, &rel)
}

async fn not_found(method: Method, uri: axum::http::Uri) -> Response {
    json_response(
        StatusCode::NOT_FOUND,
        &serde_json::json!({ "error": format!("接口不存在: {} {}", method, uri.path()) }),
    )
}


async fn shutdown_signal() {
    #[cfg(unix)]
    {
        use tokio::signal::unix::{signal, SignalKind};
        let mut term = match signal(SignalKind::terminate()) {
            Ok(s) => s,
            Err(_) => {
                let _ = tokio::signal::ctrl_c().await;
                return;
            }
        };
        tokio::select! {
            _ = term.recv() => println!("收到 SIGTERM，优雅退出…"),
            _ = tokio::signal::ctrl_c() => println!("收到 Ctrl+C，优雅退出…"),
        }
    }
    #[cfg(not(unix))]
    {
        let _ = tokio::signal::ctrl_c().await;
    }
}

pub async fn serve(host: &str, port: u16, static_dir: std::path::PathBuf) -> Result<(), String> {
    if let Err(e) = workday_core::db::init_db() {
        return Err(format!("初始化数据库失败: {e}"));
    }
    let version = asset_version(&static_dir);
    let state = AppState {
        static_dir: Arc::new(static_dir),
        version: Arc::new(version),
    };
    let app = Router::new()
        .route("/api/meta", get(api_meta))
        .route("/api/permissions", get(permissions_get).post(permissions_post))
        .route(
            "/api/permissions/:id",
            put(permissions_put).delete(permissions_del),
        )
        .route("/api/categories", get(categories_get))
        .route("/api/categories/:id", put(categories_put))
        .route("/api/rosters", get(rosters_get).post(rosters_post))
        .route("/api/rosters/:id", put(rosters_put).delete(rosters_del))
        .route("/api/rosters/:id/persons", get(roster_persons))
        .route("/api/rosters/:id/persons/import", post(roster_import))
        .route("/api/rosters/:id/persons/export", get(export_persons_ep))
        .route("/api/templates/persons.csv", get(persons_template))
        .route("/api/persons", get(all_persons_get).post(persons_post))
        .route("/api/ics/token", post(ics_token_ep))
        .route("/api/tasks/:id/calendar.ics", get(task_ics_ep))
        .route("/api/persons/:id/calendar.ics", get(person_ics_ep))
        .route("/api/reports/monthly", get(monthly_report_ep))
        .route("/api/requests", get(requests_get).post(request_create))
        .route("/api/requests/:id/approve", post(request_approve))
        .route("/api/requests/:id/reject", post(request_reject))
        .route("/api/requests/:id/cancel", post(request_cancel))
        .route("/api/requests/:id/revoke", post(request_revoke))
        .route("/api/persons/:id", put(persons_put).delete(persons_del))
        .route("/api/persons/:id/restore", post(persons_restore))
        .route("/api/tasks", get(tasks_get).post(tasks_post))
        .route(
            "/api/tasks/:id",
            get(task_get).put(task_put).delete(task_del),
        )
        .route("/api/tasks/:id/generate", post(task_generate))
        .route("/api/tasks/:id/on-duty", get(task_on_duty))
        .route("/webhook/tasks/:id/on-duty", get(task_on_duty_webhook))
        .route("/api/tasks/:id/schedule", get(task_schedule))
        .route("/api/tasks/:id/schedule/export", get(export_schedule_ep))
        .route("/api/schedule/assign", put(assign_put))
        .route(
            "/api/attendance",
            get(attendance_get).post(attendance_post).delete(attendance_del),
        )
        .route("/api/attendance/range", post(attendance_range))
        .route(
            "/api/att_kinds",
            get(att_kinds_get).post(att_kinds_put).put(att_kinds_put),
        )
        .route(
            "/api/settings",
            get(settings_get).post(settings_put).put(settings_put),
        )
        .route("/api/cover/suggest", get(cover_suggest))
        .route("/api/cover", post(cover_post).delete(cover_del))
        .route("/api/stats", get(stats_get))
        .route("/api/stats/export", get(export_stats_ep))
        .route("/api/stats/detail", get(stats_detail))
        .route("/api/backup/download", get(backup_download))
        .route("/api/backup/restore", post(backup_restore))
        .route("/api/export/full", get(export_full))
        .route("/api/webhook/logs", get(webhook_logs_get))
        .route("/api/scenario/history", get(scenario_history_get))
        .route("/api/scenario/revert", post(scenario_revert))
        .route("/api/backup/run", post(backup_run))
        .route("/api/backup/verify", post(backup_verify))
        .route("/api/backups", get(backups_list))
        .route("/api/backups/:name", get(backup_file))
        .route("/api/webhook/test", post(webhook_test))
        .route("/api/scenarios", get(scenarios_list).post(scenario_save))
        .route("/api/scenarios/:id", axum::routing::delete(scenario_del))
        .route("/api/scenario", post(scenario_apply))
        .route(
            "/api/tasks/:id/periods",
            get(periods_get).post(periods_post),
        )
        .route("/api/tasks/:id/boost", post(boost_add))
        .route("/api/periods/:id", axum::routing::delete(period_del))
        .route("/api/calendar", get(calendar_get))
        .route("/api/calendar/fetch", post(calendar_fetch))
        .route("/api/calendar/import", post(calendar_import))
        .route("/api/calendar/batch", post(calendar_batch))
        .route("/api/calendar/reset", post(calendar_reset))
        .route("/api/calendar/export", get(calendar_export))
        .route("/api/calendar/:date", put(calendar_put).delete(calendar_del))
        .route("/api/audit", get(audit_list))
        .route("/api/audit/undo", post(audit_undo))
        .route("/api/selfcheck", get(selfcheck_get))
        .route("/api/selfcheck/repair", post(selfcheck_repair))
        .route("/healthz", get(healthz))
        .route("/api/login", post(login))
        .route("/api/setup", post(setup))
        .route("/api/logout", post(logout))
        .route("/api/me", get(me))
        .route("/api/users", get(users_list).post(users_create))
        .route(
            "/api/users/:id",
            put(users_update).delete(users_delete),
        )
        .route("/api/auth/verify", post(auth_verify))
        .route("/api/version", get(version_info))
        .route("/", get(index))
        .route("/static/*path", get(static_file))
        .fallback(not_found)
        .layer(axum::middleware::from_fn(access_log))
        .layer(tower_http::compression::CompressionLayer::new())
        .layer(axum::middleware::from_fn(auth_middleware))
        .layer(axum::middleware::from_fn(notify_change))
        .with_state(state);

    tokio::spawn(async {
        loop {
            let (enabled, keep) = tokio::task::spawn_blocking(|| {
                match workday_core::db::connect() {
                    Ok(c) => (
                        workday_core::db::get_setting(&c, "auto_backup"),
                        workday_core::db::get_setting(&c, "backup_keep"),
                    ),
                    Err(_) => ("0".to_string(), "14".to_string()),
                }
            })
            .await
            .unwrap_or_else(|_| ("0".to_string(), "14".to_string()));
            let on = matches!(
                enabled.trim().to_ascii_lowercase().as_str(),
                "1" | "true" | "yes" | "on"
            );
            if on {
                let k: usize = keep.trim().parse().unwrap_or(14);
                let r = tokio::task::spawn_blocking(move || {
                    let dir = workday_core::backup::backup_dir();
                    workday_core::backup::run_once(&dir, k, false)
                })
                .await;
                match r {
                    Ok(Ok(Some(p))) => println!("自动备份完成: {}", p.display()),
                    Ok(Ok(None)) => {}
                    Ok(Err(e)) => eprintln!("[WARN] 自动备份失败: {}", e),
                    Err(e) => eprintln!("[WARN] 自动备份任务错误: {}", e),
                }
            }
            tokio::time::sleep(std::time::Duration::from_secs(3600)).await;
        }
    });

    let (hook_tx, hook_rx) = tokio::sync::mpsc::channel::<String>(256);
    let _ = HOOK_TX.set(hook_tx);
    tokio::spawn(hook_worker(hook_rx));

    let addr: SocketAddr = format!("{host}:{port}")
        .parse()
        .map_err(|e| format!("非法监听地址: {e}"))?;
    let listener = tokio::net::TcpListener::bind(addr)
        .await
        .map_err(|e| format!("端口 {port} 绑定失败: {e}"))?;
    axum::serve(
        listener,
        app.into_make_service_with_connect_info::<SocketAddr>(),
    )
        .with_graceful_shutdown(shutdown_signal())
        .await
        .map_err(|e| e.to_string())
}
