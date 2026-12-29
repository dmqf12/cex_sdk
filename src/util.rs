//! 通用工具：时间、签名、编解码、HTTP 封装。

use crate::error::{Error, Result};
use base64::{Engine, engine::general_purpose::STANDARD as B64};
use hmac::{Hmac, KeyInit, Mac};
use reqwest::Client;
use serde_json::Value;
use sha2::Sha256;
use std::time::{SystemTime, UNIX_EPOCH};

type HmacSha256 = Hmac<Sha256>;

/// 当前 UTC 毫秒时间戳。
pub fn now_ms() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .expect("系统时间早于 1970")
        .as_millis() as u64
}

/// 当前 UTC 时间，ISO8601 毫秒精度，例如 `2026-01-01T00:00:00.123Z`（OKX 签名要求）。
pub fn now_iso8601() -> String {
    let t = SystemTime::now().duration_since(UNIX_EPOCH).expect("系统时间早于 1970");
    let secs = t.as_secs();
    let millis = t.subsec_millis();
    let (y, m, d) = civil_from_days((secs / 86_400) as i64);
    let rest = secs % 86_400;
    format!(
        "{y:04}-{m:02}-{d:02}T{:02}:{:02}:{:02}.{millis:03}Z",
        rest / 3600,
        (rest % 3600) / 60,
        rest % 60,
    )
}

/// HMAC-SHA256 原始字节。
pub fn hmac_sha256(key: &str, msg: &str) -> Vec<u8> {
    let mut mac = HmacSha256::new_from_slice(key.as_bytes()).expect("HMAC key 长度合法");
    mac.update(msg.as_bytes());
    mac.finalize().into_bytes().to_vec()
}

/// 小写 hex 编码。
pub fn hex(bytes: &[u8]) -> String {
    bytes.iter().map(|b| format!("{b:02x}")).collect()
}

/// 标准 base64 编码。
pub fn base64(bytes: &[u8]) -> String {
    B64.encode(bytes)
}

/// 把 JSON 数字或数字字符串解析成 `f64`，解析失败返回 `0.0`。
pub fn f(v: &Value) -> f64 {
    v.as_f64()
        .or_else(|| v.as_str().and_then(|s| s.trim().parse::<f64>().ok()))
        .unwrap_or(0.0)
}

/// 可选数值：解析不出或为 0 时返回 `None`（用于强平价这类 0 表示「无」的字段）。
pub fn opt(v: &Value) -> Option<f64> {
    let x = f(v);
    if x > 0.0 { Some(x) } else { None }
}

/// GET 并解析 JSON。
pub async fn get_json(client: &Client, url: &str, headers: &[(&'static str, String)]) -> Result<Value> {
    send_json(client.get(url), headers).await
}

/// POST 并解析 JSON。
pub async fn post_json(client: &Client, url: &str, headers: &[(&'static str, String)]) -> Result<Value> {
    send_json(client.post(url), headers).await
}

async fn send_json(req: reqwest::RequestBuilder, headers: &[(&'static str, String)]) -> Result<Value> {
    let mut req = req;
    for (k, v) in headers {
        req = req.header(*k, v.as_str());
    }
    let resp = req.send().await.map_err(|e| Error::Http(e.to_string()))?;
    let status = resp.status();
    let text = resp.text().await.map_err(|e| Error::Http(e.to_string()))?;
    if !status.is_success() {
        return Err(Error::Http(format!("HTTP {status}: {}", clip(&text))));
    }
    serde_json::from_str(&text).map_err(|e| Error::Parse(format!("{e}: {}", clip(&text))))
}

fn clip(s: &str) -> String {
    s.chars().take(300).collect()
}

/// 公历日期换算（Howard Hinnant 算法），供 [`now_iso8601`] 使用。
fn civil_from_days(days: i64) -> (i64, u32, u32) {
    let z = days + 719_468;
    let era = (if z >= 0 { z } else { z - 146_096 }) / 146_097;
    let doe = (z - era * 146_097) as u64;
    let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;
    let y = yoe as i64 + era * 400;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let d = (doy - (153 * mp + 2) / 5 + 1) as u32;
    let m = (if mp < 10 { mp + 3 } else { mp - 9 }) as u32;
    (if m <= 2 { y + 1 } else { y }, m, d)
}
