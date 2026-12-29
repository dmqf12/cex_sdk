//! 三家交易所的实现，每所都提供同样签名的三个函数：
//! `price` / `assets` / `positions`，由 [`crate::Cex`] 统一分派。

pub mod bg;
pub mod bn;
pub mod okx;

/// 常见计价币种（按长度从长到短匹配，避免 `USDT` 之外的写法漏掉）。
const QUOTES: [&str; 4] = ["USDT", "USDC", "BUSD", "USD"];

/// 拆出 `(base, quote)`，支持 `BTC`、`BTCUSDT`、`BTC-USDC-SWAP`、`BTC_USDT` 等写法；
/// 没有计价币时默认 `USDT`。
pub(crate) fn split_pair(symbol: &str) -> (String, String) {
    let s = symbol.trim().to_uppercase();
    let parts: Vec<&str> = s.split(['-', '_', '/']).filter(|p| !p.is_empty()).collect();
    if parts.len() >= 2 {
        // BTC-USDC-SWAP → (BTC, USDC)
        return (parts[0].to_string(), parts[1].to_string());
    }
    let head = parts.first().copied().unwrap_or("");
    for quote in QUOTES {
        if let Some(base) = head.strip_suffix(quote) {
            if !base.is_empty() {
                return (base.to_string(), quote.to_string());
            }
        }
    }
    (head.to_string(), "USDT".to_string())
}
