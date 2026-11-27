//! Webhook 主动推送：自动适配 企业微信 / 钉钉 / 飞书 群机器人，其他地址使用通用 JSON。

use serde_json::{json, Value};
use std::time::Duration;

pub struct Outcome {
    pub status: u16,
    pub platform: &'static str,
    pub detail: String,
}

pub fn platform(url: &str) -> &'static str {
    let u = url.to_ascii_lowercase();
    if u.contains("qyapi.weixin.qq.com") {
        "企业微信"
    } else if u.contains("oapi.dingtalk.com") {
        "钉钉"
    } else if u.contains("open.feishu.cn") || u.contains("larksuite.com") {
        "飞书"
    } else {
        "通用"
    }
}

fn payload(url: &str, content: &str) -> Value {
    match platform(url) {
        "飞书" => json!({ "msg_type": "text", "content": { "text": content } }),
        "企业微信" | "钉钉" => json!({ "msgtype": "text", "text": { "content": content } }),
        _ => json!({
            "event": "write",
            "message": content,
            "at": crate::clock::now().to_rfc3339(),
        }),
    }
}

/// 发送一条文本通知。平台错误码（errcode/code）非 0 时返回 Err。
pub fn send(url: &str, content: &str) -> Result<Outcome, String> {
    let u = url.trim();
    if u.is_empty() {
        return Err("webhook_url 未配置".to_string());
    }
    if !(u.starts_with("http://") || u.starts_with("https://")) {
        return Err("webhook_url 必须以 http:// 或 https:// 开头".to_string());
    }
    let agent: ureq::Agent = ureq::Agent::config_builder()
        .timeout_global(Some(Duration::from_secs(8)))
        .ip_family(ureq::config::IpFamily::Ipv4Only)
        .build()
        .into();
    let body = payload(u, content).to_string();
    let (status, text) = match agent
        .post(u)
        .header("Content-Type", "application/json")
        .header("User-Agent", "workday-webhook/1.0")
        .send(body)
    {
        Ok(mut r) => {
            let st = r.status().as_u16();
            let t = r.body_mut().read_to_string().unwrap_or_default();
            (st, t)
        }
        Err(ureq::Error::StatusCode(code)) => (code, String::new()),
        Err(e) => return Err(e.to_string()),
    };
    let plat = platform(u);
    if let Ok(v) = serde_json::from_str::<Value>(&text) {
        if let Some(ec) = v.get("errcode").and_then(|x| x.as_i64()) {
            if ec != 0 {
                let msg = v
                    .get("errmsg")
                    .and_then(|x| x.as_str())
                    .unwrap_or("")
                    .to_string();
                return Err(format!("{}返回错误 errcode={} {}", plat, ec, msg));
            }
        }
        if let Some(c) = v.get("code").and_then(|x| x.as_i64()) {
            if c != 0 {
                let msg = v
                    .get("msg")
                    .and_then(|x| x.as_str())
                    .unwrap_or("")
                    .to_string();
                return Err(format!("{}返回错误 code={} {}", plat, c, msg));
            }
        }
        if let Some(s) = v.get("StatusCode").and_then(|x| x.as_i64()) {
            if s != 0 {
                return Err(format!("{}返回错误 StatusCode={}", plat, s));
            }
        }
    }
    if status >= 400 {
        return Err(format!("HTTP {}", status));
    }
    Ok(Outcome {
        status,
        platform: plat,
        detail: text.chars().take(300).collect(),
    })
}
