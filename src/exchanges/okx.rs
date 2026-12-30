//! OKX（okx）。
//!
//! - 现货价：`GET /api/v5/market/ticker?instId=BTC-USDT`
//! - 合约价：`GET /api/v5/market/ticker?instId=BTC-USDT-SWAP`
//! - 资产：`GET /api/v5/account/balance`
//! - 仓位：`GET /api/v5/account/positions?instType=SWAP`
//!
//! 签名：`base64(HMAC-SHA256(secret, timestamp + method + requestPath))`，
//! 时间戳为 ISO8601 毫秒格式，header 带 `OK-ACCESS-*` 三件套。

use super::split_pair;
use crate::config::Keys;
use crate::error::{Error, Result};
use crate::model::{Asset, Market, Position, Side};
use crate::util::{base64, f, get_json, hmac_sha256, now_iso8601, opt};
use reqwest::Client;
use serde_json::Value;

/// API 域名（部分网络下该域名 DNS 被污染，[`crate::dns`] 会做兜底解析）。
pub const HOST: &str = "www.okx.com";
const NAME: &str = "okx";

/// 现货 / 合约最新价。
pub async fn price(client: &Client, symbol: &str, market: Market) -> Result<f64> {
    let (base, quote) = split_pair(symbol);
    let inst = match market {
        Market::Spot => format!("{base}-{quote}"),
        Market::Futures => format!("{base}-{quote}-SWAP"),
    };
    let url = format!("https://{HOST}/api/v5/market/ticker?instId={inst}");
    let v = check(get_json(client, &url, &[]).await?)?;
    Ok(f(&v["data"][0]["last"]))
}

/// 交易账户各币种余额。
pub async fn assets(client: &Client, keys: &Keys) -> Result<Vec<Asset>> {
    ensure_keys(keys)?;
    let path = "/api/v5/account/balance";
    let url = format!("https://{HOST}{path}");
    let v = check(get_json(client, &url, &auth(keys, "GET", path)).await?)?;

    let mut out = Vec::new();
    for d in v["data"][0]["details"].as_array().into_iter().flatten() {
        let total = f(&d["eq"]);
        if total <= 0.0 {
            continue;
        }
        let avail_eq = f(&d["availEq"]);
        out.push(Asset {
            exchange: NAME,
            coin: d["ccy"].as_str().unwrap_or_default().to_string(),
            free: if avail_eq > 0.0 { avail_eq } else { f(&d["availBal"]) },
            locked: f(&d["frozenBal"]),
            total,
            usd_value: opt(&d["eqUsd"]),
        });
    }
    Ok(out)
}

/// 永续合约持仓（USDT / USDC 本位都在 `instType=SWAP` 里）。
pub async fn positions(client: &Client, keys: &Keys) -> Result<Vec<Position>> {
    ensure_keys(keys)?;
    let path = "/api/v5/account/positions?instType=SWAP";
    let url = format!("https://{HOST}{path}");
    let v = check(get_json(client, &url, &auth(keys, "GET", path)).await?)?;

    let mut out = Vec::new();
    for a in v["data"].as_array().into_iter().flatten() {
        let pos = f(&a["pos"]); // 张数，净仓模式下带符号
        if pos == 0.0 {
            continue;
        }
        let notional = f(&a["notionalUsd"]).abs();
        let mark_price = f(&a["markPx"]);
        let side = match a["posSide"].as_str().unwrap_or("net") {
            "long" => Side::Long,
            "short" => Side::Short,
            _ => {
                if pos > 0.0 {
                    Side::Long
                } else {
                    Side::Short
                }
            }
        };
        // BTC-USDT-SWAP → (BTC, USDT)
        let (coin, quote) = split_pair(a["instId"].as_str().unwrap_or_default());
        out.push(Position {
            symbol: format!("{coin}{quote}"),
            coin,
            side,
            leverage: f(&a["lever"]).max(1.0),
            entry_price: f(&a["avgPx"]),
            contracts: pos.abs(), // okx 是张数
            size: if mark_price > 0.0 { notional / mark_price } else { 0.0 },
            notional,
            margin: f(&a["imr"]),
            pnl: f(&a["upl"]),
            liq_price: opt(&a["liqPx"]),
        });
    }
    Ok(out)
}

// ─── C2C U 价 ───────────────────────────────────────────────

/// 默认只看单笔限额能覆盖 1000 CNY 的挂单。
pub const C2C_DEFAULT_AMOUNT_CNY: f64 = 1000.0;

/// USDT 兑 CNY 的 C2C 价格，返回 `[bid, ask]`：
/// `bid` 是卖出 USDT 的最优价（商家买单最高），`ask` 是买入 USDT 的最优价（商家卖单最低）。
///
/// `amount_cny` 是希望成交的金额（CNY），只保留限额区间覆盖该金额的挂单。
/// 某一侧没有可用挂单时返回错误，因此成功时返回值恒为 2 个元素。
pub async fn u_price(client: &Client, amount_cny: f64) -> Result<Vec<f64>> {
    let url = format!(
        "https://{HOST}/v3/c2c/tradingOrders/books\
         ?quoteCurrency=cny&baseCurrency=usdt&paymentMethod=all&size=20"
    );
    let v = get_json(client, &url, &[]).await?;

    // 商家买单：你卖出 USDT 的价格，取最高
    let mut bid: Option<f64> = None;
    for o in v["data"]["buy"].as_array().into_iter().flatten() {
        if !covers(o, amount_cny) {
            continue;
        }
        let p = f(&o["price"]);
        if p > 0.0 && bid.is_none_or(|b| p > b) {
            bid = Some(p);
        }
    }

    // 商家卖单：你买入 USDT 的价格，取最低
    let mut ask: Option<f64> = None;
    for o in v["data"]["sell"].as_array().into_iter().flatten() {
        if !covers(o, amount_cny) {
            continue;
        }
        let p = f(&o["price"]);
        if p > 0.0 && ask.is_none_or(|a| p < a) {
            ask = Some(p);
        }
    }

    match (bid, ask) {
        (Some(b), Some(a)) => Ok(vec![b, a]),
        (None, _) => Err(Error::Parse(format!("{amount_cny} CNY 档没有可用的 C2C 买单"))),
        (_, None) => Err(Error::Parse(format!("{amount_cny} CNY 档没有可用的 C2C 卖单"))),
    }
}

/// 该挂单的限额区间是否覆盖给定金额。
fn covers(order: &Value, amount: f64) -> bool {
    let min = f(&order["quoteMinAmountPerOrder"]);
    let max = f(&order["quoteMaxAmountPerOrder"]);
    (min <= 0.0 || min < amount) && (max <= 0.0 || max > amount)
}

// ─── 内部辅助 ───────────────────────────────────────────────

fn ensure_keys(keys: &Keys) -> Result<()> {
    if keys.is_configured() {
        Ok(())
    } else {
        Err(Error::MissingKey(NAME))
    }
}

/// 生成带签名的请求头。
fn auth(keys: &Keys, method: &str, request_path: &str) -> Vec<(&'static str, String)> {
    let ts = now_iso8601();
    let sign = base64(&hmac_sha256(&keys.secret, &format!("{ts}{method}{request_path}")));
    vec![
        ("OK-ACCESS-KEY", keys.api_key.clone()),
        ("OK-ACCESS-SIGN", sign),
        ("OK-ACCESS-TIMESTAMP", ts),
        ("OK-ACCESS-PASSPHRASE", keys.passphrase.clone()),
        ("Content-Type", "application/json".to_string()),
    ]
}

/// 校验业务码 `code == "0"`。
fn check(v: Value) -> Result<Value> {
    let code = v["code"].as_str().unwrap_or_default();
    if code != "0" {
        return Err(Error::Api {
            exchange: NAME,
            code: if code.is_empty() { "?".to_string() } else { code.to_string() },
            msg: v["msg"].as_str().unwrap_or_default().to_string(),
        });
    }
    Ok(v)
}
