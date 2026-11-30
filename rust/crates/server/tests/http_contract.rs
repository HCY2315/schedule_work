//! HTTP 契约测试：健康、404、参数校验、鉴权、下载保护、还原二次确认、
//! Webhook 合并推送、限速。单测函数内串行执行，避免环境变量/端口竞争。
//! `cargo test -p workday-server --test http_contract -- --nocapture`

use serde_json::{json, Value};
use std::io::{Read, Write};
use std::net::{TcpListener, TcpStream};
use std::path::PathBuf;
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

fn start_server() -> (String, PathBuf) {
    let dir = std::env::temp_dir().join(format!(
        "workday-http-{}-{}",
        std::process::id(),
        chrono::Local::now().timestamp_nanos_opt().unwrap_or(0)
    ));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    std::env::set_var("WORKDAY_DB", dir.join("data.db"));
    let static_dir = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../../static");
    let port = 19700 + (std::process::id() % 200) as u16;
    std::thread::spawn(move || {
        let rt = tokio::runtime::Builder::new_multi_thread()
            .enable_all()
            .build()
            .unwrap();
        rt.block_on(async move {
            let _ = workday_server::serve("127.0.0.1", port, static_dir).await;
        });
    });
    let base = format!("http://127.0.0.1:{}", port);
    let deadline = Instant::now() + Duration::from_secs(10);
    while Instant::now() < deadline {
        if let Ok(r) = ureq::get(&format!("{}/healthz", base)).call() {
            if r.status().as_u16() == 200 {
                return (base, dir);
            }
        }
        std::thread::sleep(Duration::from_millis(100));
    }
    panic!("服务启动超时");
}

fn with_headers<B>(
    r: ureq::RequestBuilder<B>,
    token: Option<&str>,
    reauth: Option<&str>,
) -> ureq::RequestBuilder<B> {
    let mut r = r;
    if let Some(t) = token {
        r = r.header("X-Admin-Token", t).header("X-Session-Token", t);
    }
    if let Some(x) = reauth {
        r = r.header("X-Reauth-Token", x);
    }
    r
}

fn call(
    base: &str,
    method: &str,
    path: &str,
    body: Option<&Value>,
    token: Option<&str>,
    reauth: Option<&str>,
) -> (u16, Value) {
    let url = format!("{}{}", base, path);
    let res = match method {
        "GET" => with_headers(ureq::get(&url), token, reauth).call(),
        "DELETE" => with_headers(ureq::delete(&url), token, reauth).call(),
        "POST" => with_headers(ureq::post(&url), token, reauth)
            .header("Content-Type", "application/json")
            .send(body.expect("POST 需要 body").to_string()),
        "PUT" => with_headers(ureq::put(&url), token, reauth)
            .header("Content-Type", "application/json")
            .send(body.expect("PUT 需要 body").to_string()),
        _ => panic!("method"),
    };
    match res {
        Ok(mut r) => {
            let status = r.status().as_u16();
            let text = r.body_mut().read_to_string().unwrap_or_default();
            (status, serde_json::from_str(&text).unwrap_or(json!({})))
        }
        Err(ureq::Error::StatusCode(c)) => (c, json!({})),
        Err(e) => panic!("请求失败 {}: {}", path, e),
    }
}

fn mock_webhook() -> (u16, Arc<Mutex<Vec<String>>>) {
    let l = TcpListener::bind("127.0.0.1:0").unwrap();
    let port = l.local_addr().unwrap().port();
    let bodies = Arc::new(Mutex::new(Vec::new()));
    let b2 = bodies.clone();
    std::thread::spawn(move || {
        for stream in l.incoming().take(10) {
            let mut s = stream.unwrap();
            let mut buf = Vec::new();
            let mut tmp = [0u8; 8192];
            loop {
                match s.read(&mut tmp) {
                    Ok(0) => break,
                    Ok(n) => {
                        buf.extend_from_slice(&tmp[..n]);
                        let text = String::from_utf8_lossy(&buf).to_string();
                        if let Some(pos) = text.find("\r\n\r\n") {
                            let head = &text[..pos];
                            let len = head
                                .lines()
                                .find_map(|l| {
                                    let ll = l.to_ascii_lowercase();
                                    ll.strip_prefix("content-length:")
                                        .map(|v| v.trim().parse::<usize>().unwrap_or(0))
                                })
                                .unwrap_or(0);
                            if buf.len() >= pos + 4 + len {
                                let body =
                                    String::from_utf8_lossy(&buf[pos + 4..]).to_string();
                                b2.lock().unwrap().push(body);
                                break;
                            }
                        }
                    }
                    Err(_) => break,
                }
            }
            let payload = b"{\"errcode\":0,\"errmsg\":\"ok\"}".to_vec();
            let resp = format!(
                "HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n",
                payload.len()
            );
            let _ = s.write_all(resp.as_bytes());
            let _ = s.write_all(&payload);
        }
    });
    (port, bodies)
}

#[test]
fn http_contract_end_to_end() {
    let (base, dir) = start_server();

    // 1) 健康与 404
    let (c, _) = call(&base, "GET", "/healthz", None, None, None);
    assert_eq!(c, 200);
    let (c, _) = call(&base, "GET", "/api/not-exist", None, None, None);
    assert_eq!(c, 404);
    println!("  健康/404: OK");

    // 2) 参数校验
    let (c, _) = call(&base, "POST", "/api/tasks", Some(&json!({})), None, None);
    assert_eq!(c, 400, "空任务应 400");
    let (c, _) = call(&base, "POST", "/api/attendance", Some(&json!({})), None, None);
    assert_eq!(c, 400, "缺参数应 400");
    println!("  参数校验: OK");

    // 3) Webhook 合并推送
    let (hook_port, hook_bodies) = mock_webhook();
    let hook_url = format!("http://127.0.0.1:{}/hook", hook_port);
    let (c, _) = call(
        &base,
        "PUT",
        "/api/settings",
        Some(&json!({ "webhook_url": hook_url })),
        None,
        None,
    );
    assert_eq!(c, 200);
    for i in 1..=2 {
        let (c, _) = call(
            &base,
            "POST",
            "/api/rosters",
            Some(&json!({ "name": format!("推送测试{}", i) })),
            None,
            None,
        );
        assert_eq!(c, 200);
    }
    std::thread::sleep(Duration::from_secs(6));
    let bodies = hook_bodies.lock().unwrap().clone();
    assert_eq!(bodies.len(), 1, "4 秒内多次变更应合并为一条: {:?}", bodies);
    assert!(bodies[0].contains("合并 2 项变更"), "{}", bodies[0]);
    let (_, logs) = call(&base, "GET", "/api/webhook/logs?limit=5", None, None, None);
    assert_eq!(logs.as_array().unwrap().len(), 1);
    assert_eq!(logs[0]["ok"], true);
    println!("  Webhook 合并/记录: OK");

    // 4) 鉴权与下载保护
    let token = "insur132";
    let (c, _) = call(
        &base,
        "PUT",
        "/api/settings",
        Some(&json!({ "admin_token": token })),
        None,
        None,
    );
    assert_eq!(c, 200);
    let (c, _) = call(
        &base,
        "POST",
        "/api/rosters",
        Some(&json!({ "name": "无口令" })),
        None,
        None,
    );
    assert_eq!(c, 401);
    let (c, _) = call(
        &base,
        "POST",
        "/api/rosters",
        Some(&json!({ "name": "带口令" })),
        Some(token),
        None,
    );
    assert_eq!(c, 200);
    let (c, _) = call(&base, "GET", "/api/backup/download", None, None, None);
    assert_eq!(c, 401);
    let (c, body) = call(&base, "GET", "/api/backup/download", None, Some(token), None);
    assert_eq!(c, 200);
    let _ = body;
    let (c, _) = call(&base, "GET", "/api/auth/verify", None, Some(token), None);
    assert_eq!(c, 405, "verify 只接受 POST");
    let (c, _) = call(&base, "POST", "/api/auth/verify", Some(&json!({})), Some(token), None);
    assert_eq!(c, 200);
    println!("  鉴权/下载保护: OK");

    // 5) 还原二次确认（不做真实还原）
    let (c, b) = call(&base, "POST", "/api/backup/run", Some(&json!({})), Some(token), None);
    assert_eq!(c, 200);
    let name = b["name"].as_str().unwrap().to_string();
    let (c, _) = call(
        &base,
        "POST",
        "/api/backup/restore",
        Some(&json!({ "name": name })),
        Some(token),
        Some(token),
    );
    assert_eq!(c, 400);
    let (c, _) = call(
        &base,
        "POST",
        "/api/backup/restore",
        Some(&json!({ "name": name, "confirm_name": name })),
        Some(token),
        Some("bad"),
    );
    assert_eq!(c, 403);
    println!("  还原二次确认: OK");

    // 6) 全量导出
    let (c, v) = call(&base, "GET", "/api/export/full", None, Some(token), None);
    assert_eq!(c, 200);
    assert!(v["tables"]["persons"].is_array());
    println!("  全量导出: OK");

    // 7) 多用户/角色/审计操作人
    let (c, _) = call(
        &base,
        "PUT",
        "/api/settings",
        Some(&json!({ "admin_token": "" })),
        Some(token),
        None,
    );
    assert_eq!(c, 200, "清除旧口令");
    let (c, s) = call(
        &base,
        "POST",
        "/api/setup",
        Some(&json!({ "username": "admin", "password": "Admin@123" })),
        None,
        None,
    );
    assert_eq!(c, 200, "初始化管理员: {:?}", s);
    let adm = s["token"].as_str().unwrap().to_string();
    let (c, _) = call(
        &base,
        "POST",
        "/api/users",
        Some(&json!({ "username": "sched", "password": "Sched@123", "role": "scheduler" })),
        Some(&adm),
        None,
    );
    assert_eq!(c, 200);
    let (c, _) = call(
        &base,
        "POST",
        "/api/users",
        Some(&json!({ "username": "view", "password": "View@123", "role": "viewer" })),
        Some(&adm),
        None,
    );
    assert_eq!(c, 200);
    let (_, s) = call(
        &base,
        "POST",
        "/api/login",
        Some(&json!({ "username": "sched", "password": "Sched@123" })),
        None,
        None,
    );
    let sch = s["token"].as_str().unwrap().to_string();
    let (_, s) = call(
        &base,
        "POST",
        "/api/login",
        Some(&json!({ "username": "view", "password": "View@123" })),
        None,
        None,
    );
    let vw = s["token"].as_str().unwrap().to_string();
    // 排班员：可排班、不可改设置/用户
    let (c, _) = call(
        &base,
        "PUT",
        "/api/settings",
        Some(&json!({ "multi_shift": "1" })),
        Some(&sch),
        None,
    );
    assert_eq!(c, 403, "排班员不应能改设置");
    let (c, b) = call(
        &base,
        "POST",
        "/api/rosters",
        Some(&json!({ "name": "sched-roster" })),
        Some(&sch),
        None,
    );
    assert_eq!(c, 200, "排班员应能建名单");
    let rid = b["id"].as_i64().unwrap();
    let (c, _) = call(
        &base,
        "PUT",
        &format!("/api/rosters/{}", rid),
        Some(&json!({ "name": "sched-renamed" })),
        Some(&sch),
        None,
    );
    assert_eq!(c, 200);
    let (c, _) = call(&base, "GET", "/api/users", None, Some(&sch), None);
    assert_eq!(c, 403, "排班员不应能看用户列表");
    // 只读：可读不可写
    let (c, _) = call(&base, "GET", "/api/tasks", None, Some(&vw), None);
    assert_eq!(c, 200);
    let (c, _) = call(
        &base,
        "POST",
        "/api/rosters",
        Some(&json!({ "name": "viewer-x" })),
        Some(&vw),
        None,
    );
    assert_eq!(c, 403, "只读账号不应能写");
    // 审计操作人
    let (c, a) = call(&base, "GET", "/api/audit?limit=5", None, Some(&adm), None);
    assert_eq!(c, 200);
    let actor = a
        .as_array()
        .unwrap()
        .iter()
        .find(|x| x["action"].as_str() == Some("重命名名单"))
        .map(|x| x["actor"].as_str().unwrap_or(""))
        .unwrap_or("");
    assert_eq!(actor, "sched", "审计应记录操作人: {:?}", a);
    println!("  多用户/角色/审计操作人: OK");

    // 7.5) 申请审批 / 报表 / ICS 角色
    let (_, ro) = call(
        &base,
        "POST",
        "/api/rosters",
        Some(&json!({ "name": "申请测试名单" })),
        Some(&adm),
        None,
    );
    let rid2 = ro["id"].as_i64().unwrap();
    let (_, per) = call(
        &base,
        "POST",
        "/api/persons",
        Some(&json!({ "roster_id": rid2, "name": "申请人" })),
        Some(&adm),
        None,
    );
    let pid = per["id"].as_i64().unwrap();
    let (_, tk) = call(
        &base,
        "POST",
        "/api/tasks",
        Some(&json!({
            "name": "申请测试任务", "roster_id": rid2,
            "slots": [{ "start": "08:00", "end": "16:00", "positions": [{ "name": "岗", "perm_ids": [] }] }]
        })),
        Some(&adm),
        None,
    );
    let task_id = tk["id"].as_i64().unwrap();
    // 只读可提交申请
    let (c, rq) = call(
        &base,
        "POST",
        "/api/requests",
        Some(&json!({ "kind": "leave", "person_id": pid, "date": "2026-12-20", "att_kind": "a" })),
        Some(&vw),
        None,
    );
    assert_eq!(c, 200, "只读应可提交申请");
    let req_id = rq["id"].as_i64().unwrap();
    // 只读不能审批
    let (c, _) = call(
        &base,
        "POST",
        &format!("/api/requests/{}/approve", req_id),
        Some(&json!({})),
        Some(&vw),
        None,
    );
    assert_eq!(c, 403, "只读不应能审批");
    // 排班员可以审批
    let (c, _) = call(
        &base,
        "POST",
        &format!("/api/requests/{}/approve", req_id),
        Some(&json!({})),
        Some(&sch),
        None,
    );
    assert_eq!(c, 200, "排班员应能审批");
    // 报表：只读 403，排班员 200
    let (c, _) = call(&base, "GET", "/api/reports/monthly?year=2026&month=12", None, Some(&vw), None);
    assert_eq!(c, 403);
    let (c, _) = call(&base, "GET", "/api/reports/monthly?year=2026&month=12", None, Some(&sch), None);
    assert_eq!(c, 200);
    // ICS 令牌：只读 403，排班员 200
    let (c, _) = call(&base, "POST", "/api/ics/token", Some(&json!({})), Some(&vw), None);
    assert_eq!(c, 403);
    let (c, t) = call(&base, "POST", "/api/ics/token", Some(&json!({})), Some(&sch), None);
    assert_eq!(c, 200);
    let ics_token = t["token"].as_str().unwrap().to_string();
    let (c, _) = call(
        &base,
        "GET",
        &format!("/api/tasks/{}/calendar.ics?token={}", task_id, ics_token),
        None,
        None,
        None,
    );
    assert_eq!(c, 200, "ICS 应可访问");
    let (c, _) = call(
        &base, "POST", &format!("/api/requests/{}/revoke", req_id),
        Some(&json!({})), Some(&sch), None,
    );
    assert_eq!(c, 200, "撤销已通过申请");
    let (c, _) = call(
        &base, "POST", &format!("/api/requests/{}/revoke", req_id),
        Some(&json!({})), Some(&sch), None,
    );
    assert_eq!(c, 400, "重复撤销应失败");
    println!("  申请/报表/ICS/撤销权限: OK");

    // 7.6) 按名单授权
    let (_, ra) = call(&base, "POST", "/api/rosters", Some(&json!({ "name": "A部门" })), Some(&adm), None);
    let rid_a = ra["id"].as_i64().unwrap();
    let (_, rb) = call(&base, "POST", "/api/rosters", Some(&json!({ "name": "B部门" })), Some(&adm), None);
    let rid_b = rb["id"].as_i64().unwrap();
    let (_, ta) = call(
        &base, "POST", "/api/tasks",
        Some(&json!({ "name": "A任务", "roster_id": rid_a,
            "slots": [{ "start": "08:00", "end": "16:00", "positions": [{ "name": "岗", "perm_ids": [] }] }] })),
        Some(&adm), None,
    );
    let task_a = ta["id"].as_i64().unwrap();
    let (_, tb) = call(
        &base, "POST", "/api/tasks",
        Some(&json!({ "name": "B任务", "roster_id": rid_b,
            "slots": [{ "start": "08:00", "end": "16:00", "positions": [{ "name": "岗", "perm_ids": [] }] }] })),
        Some(&adm), None,
    );
    let task_b = tb["id"].as_i64().unwrap();
    let (c, _) = call(
        &base, "POST", "/api/users",
        Some(&json!({ "username": "dept", "password": "Dept@123", "role": "scheduler" })),
        Some(&adm), None,
    );
    assert_eq!(c, 200);
    let (_, ul) = call(&base, "GET", "/api/users", None, Some(&adm), None);
    let dept_id = ul.as_array().unwrap().iter()
        .find(|u| u["username"].as_str() == Some("dept"))
        .and_then(|u| u["id"].as_i64()).unwrap();
    let (c, _) = call(
        &base, "PUT", &format!("/api/users/{}", dept_id),
        Some(&json!({ "rosters": [rid_a] })), Some(&adm), None,
    );
    assert_eq!(c, 200, "分配名单");
    let (c, _) = call(
        &base, "PUT", "/api/settings",
        Some(&json!({ "roster_scope_enabled": "1" })), Some(&adm), None,
    );
    assert_eq!(c, 200, "开启按名单授权");
    let (_, ds) = call(&base, "POST", "/api/login", Some(&json!({ "username": "dept", "password": "Dept@123" })), None, None);
    let dt = ds["token"].as_str().unwrap().to_string();
    let (c, rs) = call(&base, "GET", "/api/rosters", None, Some(&dt), None);
    assert_eq!(c, 200);
    let names: Vec<String> = rs.as_array().unwrap().iter()
        .filter_map(|r| r["name"].as_str().map(|x| x.to_string())).collect();
    assert!(names.iter().any(|n| n == "A部门"), "应看到 A 部门: {:?}", names);
    assert!(!names.iter().any(|n| n == "B部门"), "不应看到 B 部门: {:?}", names);
    let (c, ts) = call(&base, "GET", "/api/tasks", None, Some(&dt), None);
    assert_eq!(c, 200);
    let tids: Vec<i64> = ts.as_array().unwrap().iter().filter_map(|t| t["id"].as_i64()).collect();
    assert!(tids.contains(&task_a), "应看到 A 任务: {:?}", tids);
    assert!(!tids.contains(&task_b), "不应看到 B 任务: {:?}", tids);
    let (c, _) = call(&base, "GET", &format!("/api/tasks/{}", task_b), None, Some(&dt), None);
    assert_eq!(c, 403, "跨名单任务应 403");
    let (c, _) = call(&base, "GET", &format!("/api/tasks/{}", task_a), None, Some(&dt), None);
    assert_eq!(c, 200);
    let (c, _) = call(&base, "GET", "/api/stats?year=2026&month=12", None, Some(&dt), None);
    assert_eq!(c, 403, "按名单授权下统计仅管理员");
    let (c, _) = call(&base, "GET", "/api/attendance?year=2026&month=12", None, Some(&dt), None);
    assert_eq!(c, 403, "按名单授权下考勤仅管理员");
    let (c, _) = call(
        &base, "PUT", "/api/settings",
        Some(&json!({ "roster_scope_enabled": "0" })), Some(&adm), None,
    );
    assert_eq!(c, 200, "关闭按名单授权");
    println!("  按名单授权: OK");

    // 8) 口令限速（最后执行）
    let mut last = 0;
    for _ in 0..10 {
        let (c, _) = call(
            &base,
            "POST",
            "/api/rosters",
            Some(&json!({ "name": "x" })),
            Some("wrong"),
            None,
        );
        last = c;
        if c == 429 {
            break;
        }
    }
    assert_eq!(last, 429, "连续错误应触发限速");
    println!("  口令限速: OK (429)");

    let _ = std::fs::remove_dir_all(&dir);
    std::env::remove_var("WORKDAY_DB");
    let _ = TcpStream::connect("127.0.0.1:1");
}
