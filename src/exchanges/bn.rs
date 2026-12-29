//! Binance（bn）。
//!
//! - 现货价：`GET /api/v3/ticker/price`
//! - 合约价：`GET /fapi/v1/ticker/price`
//! - 资产：现货账户 `GET /api/v3/account` + 资金账户 `POST /sapi/v1/asset/get-funding-asset`
//! - 仓位：`GET /fapi/v2/positionRisk`
//!
//! 签名：`HMAC-SHA256(secret, query)` 取 hex 附在 query 末尾，header 带 `X-MBX-APIKEY`。

use super::split_pair;
use crate::config::Keys;
use crate::error::{Error, Result};
use crate::model::{Asset, Market, Position, Side};
use crate::util::{f, get_json, hex, hmac_sha256, now_ms, opt, post_json};
use reqwest::Client;
use serde_json::Value;
use std::collections::BTreeMap;

const SPOT_HOST: &str = "https://api.binance.com";
const FUTURES_HOST: &str = "https://fapi.binance.com";
const NAME: &str = "bn";

/// 现货 / 合约最新价。
pub async fn price(client: &Client, symbol: &str, market: Market) -> Result<f64> {
    let (base, quote) = split_pair(symbol);
    let pair = format!("{base}{quote}");
    let url = match market {
        Market::Spot => format!("{SPOT_HOST}/api/v3/ticker/price?symbol={pair}"),
        Market::Futures => format!("{FUTURES_HOST}/fapi/v1/ticker/price?symbol={pair}"),
    };
    let v = get_json(client, &url, &[]).await?;
    Ok(f(&v["price"]))
}

/// 现货账户 + 资金账户的币种余额，按币合并，附 USD 估值。
pub async fn assets(client: &Client, keys: &Keys) -> Result<Vec<Asset>> {
    ensure_keys(keys)?;

    // 现货账户
    let spot = signed_get(client, SPOT_HOST, "/api/v3/account", "", keys).await?;
    // 资金账户（POST，但参数仍在 query）
    let funding = signed_post(client, SPOT_HOST, "/sapi/v1/asset/get-funding-asset", "", keys).await?;

    let mut totals: BTreeMap<String, (f64, f64)> = BTreeMap::new(); // coin -> (free, locked)
    for b in spot["balances"].as_array().into_iter().flatten() {
        let coin = string_at(b, "asset");
        if coin.is_empty() {
            continue;
        }
        let entry = totals.entry(coin).or_default();
        entry.0 += f(&b["free"]);
        entry.1 += f(&b["locked"]);
    }
    for b in funding.as_array().into_iter().flatten() {
        let coin = string_at(b, "asset");
        if coin.is_empty() {
            continue;
        }
        let entry = totals.entry(coin).or_default();
        entry.0 += f(&b["free"]);
        entry.1 += f(&b["freeze"]) + f(&b["withdrawing"]);
    }

    let mut out = Vec::new();
    for (coin, (free, locked)) in totals {
        let total = free + locked;
        if total <= 0.0 {
            continue;
        }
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

/// U 本位合约持仓，`positionAmt` 非 0 的。
pub async fn positions(client: &Client, keys: &Keys) -> Result<Vec<Position>> {
    ensure_keys(keys)?;
    let v = signed_get(client, FUTURES_HOST, "/fapi/v2/positionRisk", "", keys).await?;

    let mut out = Vec::new();
    for a in v.as_array().into_iter().flatten() {
        let amt = f(&a["positionAmt"]);
        if amt == 0.0 {
            continue;
        }
        let symbol = string_at(a, "symbol");
        let (coin, _quote) = split_pair(&symbol);
        let notional = f(&a["notional"]).abs();
        let leverage = f(&a["leverage"]).max(1.0);
        out.push(Position {
            coin,
            symbol,
            side: if amt > 0.0 { Side::Long } else { Side::Short },
            leverage,
            entry_price: f(&a["entryPrice"]),
            contracts: amt.abs(), // bn 持仓量本身就是币数
            size: amt.abs(),
            notional,
            margin: if notional > 0.0 { notional / leverage } else { 0.0 },
            pnl: f(&a["unRealizedProfit"]),
            liq_price: opt(&a["liquidationPrice"]),
        });
    }
    Ok(out)
}

// ─── 内部辅助 ───────────────────────────────────────────────

fn ensure_keys(keys: &Keys) -> Result<()> {
    if keys.is_configured() {
        Ok(())
    } else {
        Err(Error::MissingKey(NAME))
    }
}

fn string_at(v: &Value, key: &str) -> String {
    v[key].as_str().unwrap_or_default().to_string()
}

fn auth(keys: &Keys) -> Vec<(&'static str, String)> {
    vec![("X-MBX-APIKEY", keys.api_key.clone())]
}

/// 给 query 追加 `timestamp` 并用 secret 签名。
fn signed_url(host: &str, path: &str, params: &str, keys: &Keys) -> String {
    let ts = now_ms();
    let query = if params.is_empty() {
        format!("timestamp={ts}")
    } else {
        format!("{params}&timestamp={ts}")
    };
    let signature = hex(&hmac_sha256(&keys.secret, &query));
    format!("{host}{path}?{query}&signature={signature}")
}

async fn signed_get(client: &Client, host: &str, path: &str, params: &str, keys: &Keys) -> Result<Value> {
    let url = signed_url(host, path, params, keys);
    get_json(client, &url, &auth(keys)).await
}

async fn signed_post(client: &Client, host: &str, path: &str, params: &str, keys: &Keys) -> Result<Value> {
    let url = signed_url(host, path, params, keys);
    post_json(client, &url, &auth(keys)).await
}

/// 用现货价估算某币的 USD 价值（先 USDT 交易对，再 USDC），取不到返回 `None`。
async fn usd_price(client: &Client, coin: &str) -> Option<f64> {
    for quote in ["USDT", "USDC"] {
        let url = format!("{SPOT_HOST}/api/v3/ticker/price?symbol={coin}{quote}");
        if let Ok(v) = get_json(client, &url, &[]).await {
            if let Some(p) = opt(&v["price"]) {
                return Some(p);
            }
        }
    }
    None
}
