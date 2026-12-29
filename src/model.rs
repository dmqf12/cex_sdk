//! SDK 对外数据结构。

use serde_json::{Map, Value, json};
use std::fmt;

/// 市场类型。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Market {
    /// 现货
    Spot,
    /// 合约（永续）
    Futures,
}

impl Market {
    /// 小写名称，用于展示。
    pub fn name(self) -> &'static str {
        match self {
            Market::Spot => "spot",
            Market::Futures => "futures",
        }
    }
}

impl fmt::Display for Market {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.name())
    }
}

/// 仓位方向。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Side {
    /// 多
    Long,
    /// 空
    Short,
}

impl Side {
    /// 英文名，也是 JSON 里的取值。
    pub fn name(self) -> &'static str {
        match self {
            Side::Long => "long",
            Side::Short => "short",
        }
    }
}

impl fmt::Display for Side {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.name())
    }
}

/// 单个币种的资产。
#[derive(Debug, Clone)]
pub struct Asset {
    /// 交易所：`bn` / `okx` / `bg`
    pub exchange: &'static str,
    /// 币种，如 `USDT`
    pub coin: String,
    /// 可用
    pub free: f64,
    /// 冻结 / 挂单占用
    pub locked: f64,
    /// 总量（含锁定）
    pub total: f64,
    /// 折合 USD（USDT/USDC）的估值，取不到时为 `None`
    pub usd_value: Option<f64>,
}

impl fmt::Display for Asset {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(
            f,
            "{} {:<8} 总量={} 可用={} 冻结={}",
            self.exchange, self.coin, self.total, self.free, self.locked
        )?;
        if let Some(v) = self.usd_value {
            write!(f, " 估值={v:.2}")?;
        }
        Ok(())
    }
}

/// USDT 兑人民币（CNY）的 C2C 价格，取单笔限额覆盖 1000 CNY 的挂单。
///
/// - `bid`：你卖出 USDT 能拿到的最高价
/// - `ask`：你买入 USDT 需要付的最低价
#[derive(Debug, Clone, Copy)]
pub struct UPrice {
    /// 卖出 USDT 的最优价
    pub bid: Option<f64>,
    /// 买入 USDT 的最优价
    pub ask: Option<f64>,
}

impl UPrice {
    /// 中间价（买价与卖价的均值）。
    pub fn mid(&self) -> Option<f64> {
        match (self.bid, self.ask) {
            (Some(b), Some(a)) => Some((a + b) / 2.0),
            _ => None,
        }
    }
}

impl fmt::Display for UPrice {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let show = |v: Option<f64>| v.map_or_else(|| "--".to_string(), |x| format!("{x:.2}"));
        write!(f, "U价 卖出={} 买入={}", show(self.bid), show(self.ask))
    }
}

/// 合约仓位。
/// 金额类字段（`notional` / `margin` / `pnl`）的单位是合约的**计价币**，
/// 可能是 USDT 也可能是 USDC，由 [`Position::symbol`] 的后缀决定。
#[derive(Debug, Clone)]
pub struct Position {
    /// 币种，如 `BTC`
    pub coin: String,
    /// 交易对，如 `BTCUSDT` / `BTCUSDC`
    pub symbol: String,
    /// 方向
    pub side: Side,
    /// 杠杆倍数
    pub leverage: f64,
    /// 开仓均价
    pub entry_price: f64,
    /// 交易所原始持仓量（okx 为张数，bn / bg 为币数）
    pub contracts: f64,
    /// 持仓数量（统一为币）
    pub size: f64,
    /// 名义价值（计价币）
    pub notional: f64,
    /// 占用保证金（计价币）
    pub margin: f64,
    /// 未实现盈亏（计价币）
    pub pnl: f64,
    /// 强平价（无则 `None`）
    pub liq_price: Option<f64>,
}

impl Position {
    /// 转成对外返回的 JSON 对象：
    ///
    /// ```json
    /// {
    ///   "coin": "BTC", "symbol": "BTCUSDT", "side": "long", "leverage": 100.0,
    ///   "entry_price": 50770.3686, "contracts": 2.0, "size": 0.0199788,
    ///   "notional": 962.59, "margin": 9.6371,
    ///   "pnl": -51.69, "liq_price": 23293.1246
    /// }
    /// ```
    ///
    /// `notional` / `margin` / `pnl` 的计价币跟着 `symbol` 走（USDT 或 USDC）。
    pub fn to_json(&self) -> Value {
        let mut obj = Map::new();
        obj.insert("coin".into(), json!(self.coin));
        obj.insert("symbol".into(), json!(self.symbol));
        obj.insert("side".into(), json!(self.side.name()));
        obj.insert("leverage".into(), json!(self.leverage));
        obj.insert("entry_price".into(), json!(self.entry_price));
        obj.insert("contracts".into(), json!(self.contracts));
        obj.insert("size".into(), json!(self.size));
        obj.insert("notional".into(), json!(self.notional));
        obj.insert("margin".into(), json!(self.margin));
        obj.insert("pnl".into(), json!(self.pnl));
        obj.insert(
            "liq_price".into(),
            self.liq_price.map_or(Value::Null, |p| json!(p)),
        );
        Value::Object(obj)
    }
}
