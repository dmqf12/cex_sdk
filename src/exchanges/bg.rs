//! Bitget（bg）。
//!
//! - 现货价：`GET /api/v2/spot/market/tickers?symbol=BTCUSDT`
//! - 合约价：`GET /api/v2/mix/market/ticker?symbol=BTCUSDT&productType=USDT-FUTURES`
//! - 资产：`GET /api/v2/spot/account/assets`（无估值字段，非 USDT/USDC 币用现货价折算）
//! - 仓位：`GET /api/v2/mix/position/all-position?productType=...&marginCoin=...`
//!   （USDT-FUTURES 和 USDC-FUTURES 都查一遍再合并）
//!
//! 签名：`base64(HMAC-SHA256(secret, timestamp + method + requestPath))`，
//! `requestPath` 含 query，时间戳为毫秒，header 带 `ACCESS-*`。

use super::split_pair;
use crate::config::Keys;
use crate::error::{Error, Result};
use crate::model::{Asset, Market, Position, Side};
use crate::util::{base64, f, get_json, hmac_sha256, now_ms, opt};
use reqwest::Client;
use serde_json::Value;

const HOST: &str = "https://api.bitget.com";
const NAME: &str = "bg";

/// 合约产品类型：计价币 → `productType`
fn product_type(quote: &str) -> String {
    format!("{quote}-FUTURES")
}

/// 现货 / 合约最新价。
pub async fn price(client: &Client, symbol: &str, market: Market) -> Result<f64> {
    let (base, quote) = split_pair(symbol);
    let pair = format!("{base}{quote}");
    let url = match market {
        Market::Spot => format!("{HOST}/api/v2/spot/market/tickers?symbol={pair}"),
        Market::Futures => format!(
            "{HOST}/api/v2/mix/market/ticker?symbol={pair}&productType={}",
            product_type(&quote)
        ),
    };
    let v = check(get_json(client, &url, &[]).await?)?;
    Ok(f(&pick(&v, &pair)?["lastPr"]))
}

/// 现货账户各币种余额，按币折算 USD 估值。
pub async fn assets(client: &Client, keys: &Keys) -> Result<Vec<Asset>> {
    ensure_keys(keys)?;
    let path = "/api/v2/spot/account/assets";
    let url = format!("{HOST}{path}");
    let v = check(get_json(client, &url, &auth(keys, "GET", path)).await?)?;

    let mut out = Vec::new();
    for a in v["data"].as_array().into_iter().flatten() {
        let free = f(&a["available"]);
        let locked = f(&a["frozen"]) + f(&a["locked"]);
        let total = free + locked;
        if total <= 0.0 {
            continue;
        }
        let coin = a["coin"].as_str().unwrap_or_default().to_string();
        // 接口本身不带估值字段，非稳定币用现货价折算
        let usd_value = if coin == "USDT" || coin == "USDC" {
            Some(total)
        } else {
            usd_price(client, &coin).await
        };
        out.push(Asset {
            exchange: NAME,
            coin,
            free,
            locked,
            total,
            usd_value,
        });
    }
    Ok(out)
}

/// 合约持仓：USDT 本位 + USDC 本位都查，合并返回。
pub async fn positions(client: &Client, keys: &Keys) -> Result<Vec<Position>> {
    ensure_keys(keys)?;

    let mut out = Vec::new();
    let mut last_err = None;
    let mut ok_once = false;
    for margin in ["USDT", "USDC"] {
        let path = format!(
            "/api/v2/mix/position/all-position?productType={}&marginCoin={margin}",
            product_type(margin)
        );
        let url = format!("{HOST}{path}");
        match get_json(client, &url, &auth(keys, "GET", &path)).await.and_then(check) {
            Ok(v) => {
                ok_once = true;
                out.extend(parse_positions(&v));
            }
            Err(e) => last_err = Some(e),
        }
    }
    // 两个产品都查失败才算失败
    if !ok_once {
        return Err(last_err.unwrap_or_else(|| Error::Parse("仓位接口无返回".to_string())));
    }
    Ok(out)
}

fn parse_positions(v: &Value) -> Vec<Position> {
    let mut out = Vec::new();
    for a in v["data"].as_array().into_iter().flatten() {
        let size = f(&a["total"]).abs(); // 币数
        if size == 0.0 {
            continue;
        }
        let entry_price = f(&a["avgPrice"]);
        let mark_price = {
            let m = f(&a["markPrice"]);
            if m > 0.0 { m } else { entry_price }
        };
        let symbol = a["symbol"].as_str().unwrap_or_default().to_string();
        let (coin, _quote) = split_pair(&symbol);
        out.push(Position {
            coin,
            symbol,
            side: match a["holdSide"].as_str().unwrap_or("long") {
                "short" => Side::Short,
                _ => Side::Long,
            },
            leverage: f(&a["leverage"]).max(1.0),
            entry_price,
            contracts: size,
            size,
            notional: size * mark_price,
            margin: f(&a["margin"]),
            pnl: f(&a["unrealizedPL"]),
            liq_price: opt(&a["liquidationPrice"]),
        });
    }
    out
}

// ─── 内部辅助 ───────────────────────────────────────────────

fn ensure_keys(keys: &Keys) -> Result<()> {
    if keys.is_configured() {
        Ok(())
    } else {
        Err(Error::MissingKey(NAME))
    }
}

/// 生成带签名的请求头。`request_path` 需含 query string。
fn auth(keys: &Keys, method: &str, request_path: &str) -> Vec<(&'static str, String)> {
    let ts = now_ms().to_string();
    let sign = base64(&hmac_sha256(&keys.secret, &format!("{ts}{method}{request_path}")));
    vec![
        ("ACCESS-KEY", keys.api_key.clone()),
        ("ACCESS-SIGN", sign),
        ("ACCESS-TIMESTAMP", ts),
        ("ACCESS-PASSPHRASE", keys.passphrase.clone()),
        ("Content-Type", "application/json".to_string()),
        ("locale", "zh-CN".to_string()),
    ]
}

/// 校验业务码 `code == "00000"`。
fn check(v: Value) -> Result<Value> {
    let code = v["code"].as_str().unwrap_or_default();
    if code != "00000" {
        return Err(Error::Api {
            exchange: NAME,
            code: if code.is_empty() { "?".to_string() } else { code.to_string() },
            msg: v["msg"].as_str().unwrap_or_default().to_string(),
        });
    }
    Ok(v)
}

/// 行情接口返回数组，挑出 symbol 匹配的那一条（找不到就用第一条）。
fn pick<'a>(v: &'a Value, pair: &str) -> Result<&'a Value> {
    let arr = v["data"]
        .as_array()
        .ok_or_else(|| Error::Parse("data 不是数组".to_string()))?;
    let found = arr
        .iter()
        .find(|x| x["symbol"].as_str().is_some_and(|s| s.eq_ignore_ascii_case(pair)))
        .or_else(|| arr.first());
    found.ok_or_else(|| Error::Parse(format!("未找到交易对 {pair}")))
}

/// 用现货价估算某币的 USD 价值（先 USDT 交易对，再 USDC），取不到返回 `None`。
async fn usd_price(client: &Client, coin: &str) -> Option<f64> {
    for quote in ["USDT", "USDC"] {
        let pair = format!("{coin}{quote}");
        let url = format!("{HOST}/api/v2/spot/market/tickers?symbol={pair}");
        if let Ok(v) = get_json(client, &url, &[]).await {
            if let Ok(v) = check(v) {
                if let Some(p) = pick(&v, &pair).ok().and_then(|x| opt(&x["lastPr"])) {
                    return Some(p);
                }
            }
        }
    }
    None
}
