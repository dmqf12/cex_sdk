//! # cex_sdk
//!
//! `bn`（Binance）/ `okx`（OKX）/ `bg`（Bitget）三家交易所的统一 SDK。
//!
//! | 能力 | 方法 | 返回 |
//! |------|------|------|
//! | 现货 / 合约价格 | [`Cex::price`] | `f64` |
//! | 账户资产 | [`Cex::assets`] | `Vec<Asset>` |
//! | 合约仓位 | [`Cex::positions`] | `serde_json::Value`（JSON 数组） |
//! | USDT 兑 CNY 的 U 价 | [`u_price`] | `Vec<f64>`（`[bid, ask]`） |
//!
//! 密钥从 `config/cex_key.json` 读取（可用环境变量 `CEX_KEY_FILE` 覆盖路径），格式见 [`Config`]。
//!
//! ```no_run
//! use cex_sdk::{Cex, Market};
//!
//! # async fn demo() -> cex_sdk::Result<()> {
//! let bn = Cex::bn().await?;
//!
//! // 现货价、合约价（币种可写 BTC / BTCUSDT / BTC-USDT-SWAP）
//! let spot: f64 = bn.price("BTC", Market::Spot).await?;
//! let swap: f64 = bn.price("BTC", Market::Futures).await?;
//! println!("{spot} {swap}");
//!
//! // 资产
//! for asset in bn.assets().await? {
//!     println!("{asset}");
//! }
//!
//! // 仓位：[{ "coin": "BTC", "side": "long", "leverage": 100.0, ... }]
//! let positions = bn.positions().await?;
//! println!("{}", serde_json::to_string_pretty(&positions).unwrap());
//! # Ok(())
//! # }
//! ```
//!
//! ## 模块划分
//!
//! - [`config`]：读取 `config/cex_key.json`
//! - [`exchanges`]：三所各自的签名与接口实现（`bn` / `okx` / `bg`）
//! - [`model`]：对外数据结构（[`Asset`] / [`Position`] / [`Market`]）
//! - [`util`]：时间、签名、HTTP 封装
//! - [`dns`]：域名 DNS 污染时的兜底解析
//! - [`error`]：统一错误类型

pub mod config;
pub mod dns;
pub mod error;
pub mod exchanges;
pub mod model;
pub mod util;

pub use config::{Config, Keys};
pub use error::{Error, Result};
pub use model::{Asset, Market, Position, Side};

use exchanges::{bg, bn, okx};
use reqwest::Client;
use serde_json::Value;
use std::net::SocketAddr;
use std::time::Duration;

/// 交易所标识。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Kind {
    /// Binance
    Bn,
    /// OKX
    Okx,
    /// Bitget
    Bg,
}

impl Kind {
    /// 全部交易所。
    pub const ALL: [Kind; 3] = [Kind::Bn, Kind::Okx, Kind::Bg];

    /// 缩写名。
    pub fn name(self) -> &'static str {
        match self {
            Kind::Bn => "bn",
            Kind::Okx => "okx",
            Kind::Bg => "bg",
        }
    }
}

impl std::fmt::Display for Kind {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(self.name())
    }
}

/// 交易所客户端，三家共用同一套调用方式。
///
/// ```no_run
/// # async fn demo() -> cex_sdk::Result<()> {
/// use cex_sdk::{Cex, Market};
/// let okx = Cex::okx().await?;
/// let p = okx.price("ETH", Market::Spot).await?;
/// # Ok(())
/// # }
/// ```
pub struct Cex {
    kind: Kind,
    client: Client,
    keys: Keys,
}

impl Cex {
    /// 按默认配置路径创建。创建时会把密钥读进来，但不会校验是否为空
    /// （行情类接口不需要密钥）。
    pub async fn new(kind: Kind) -> Result<Self> {
        let cfg = Config::load()?;
        Self::with_config(kind, &cfg).await
    }

    /// 用给定的配置创建。
    pub async fn with_config(kind: Kind, cfg: &Config) -> Result<Self> {
        let keys = match kind {
            Kind::Bn => cfg.bn.clone(),
            Kind::Okx => cfg.okx.clone(),
            Kind::Bg => cfg.bg.clone(),
        };
        Ok(Self {
            kind,
            client: build_client(kind).await,
            keys,
        })
    }

    /// Binance 客户端。
    pub async fn bn() -> Result<Self> {
        Self::new(Kind::Bn).await
    }

    /// OKX 客户端。
    pub async fn okx() -> Result<Self> {
        Self::new(Kind::Okx).await
    }

    /// Bitget 客户端。
    pub async fn bg() -> Result<Self> {
        Self::new(Kind::Bg).await
    }

    /// 当前客户端对应的交易所。
    pub fn kind(&self) -> Kind {
        self.kind
    }

    /// 现货 / 合约最新价。`symbol` 支持 `BTC`、`BTCUSDT`、`BTC-USDC-SWAP` 等写法，
    /// 计价币按 symbol 识别（缺省 USDT）。
    pub async fn price(&self, symbol: &str, market: Market) -> Result<f64> {
        match self.kind {
            Kind::Bn => bn::price(&self.client, symbol, market).await,
            Kind::Okx => okx::price(&self.client, symbol, market).await,
            Kind::Bg => bg::price(&self.client, symbol, market).await,
        }
    }

    /// 账户资产（只返回余额大于 0 的币种）。
    pub async fn assets(&self) -> Result<Vec<Asset>> {
        match self.kind {
            Kind::Bn => bn::assets(&self.client, &self.keys).await,
            Kind::Okx => okx::assets(&self.client, &self.keys).await,
            Kind::Bg => bg::assets(&self.client, &self.keys).await,
        }
    }

    /// 合约仓位（只返回有持仓的），返回 JSON 数组，字段见 [`Position::to_json`]。
    pub async fn positions(&self) -> Result<Value> {
        let list = match self.kind {
            Kind::Bn => bn::positions(&self.client, &self.keys).await?,
            Kind::Okx => okx::positions(&self.client, &self.keys).await?,
            Kind::Bg => bg::positions(&self.client, &self.keys).await?,
        };
        Ok(Value::Array(list.iter().map(Position::to_json).collect()))
    }
}

/// USDT 兑人民币（CNY）的 C2C 价格，走 OKX C2C。
///
/// 返回 `Vec<f64>` = `[bid, ask]`：`bid` 是卖出 USDT 的最优价，`ask` 是买入 USDT 的最优价。
/// `amount_cny`：希望成交的金额（CNY），只保留单笔限额覆盖该金额的挂单；
/// 传 `None` 用默认值 1000 CNY。
///
/// ```no_run
/// # async fn demo() -> cex_sdk::Result<()> {
/// let u = cex_sdk::u_price(None).await?;            // 默认 1000 CNY 档 → [卖价, 买价]
/// let u2 = cex_sdk::u_price(Some(50_000.0)).await?; // 5 万 CNY 档
/// println!("卖={} 买={}", u[0], u[1]);
/// # Ok(())
/// # }
/// ```
pub async fn u_price(amount_cny: Option<f64>) -> Result<Vec<f64>> {
    let cex = Cex::okx().await?;
    let amount = amount_cny.unwrap_or(okx::C2C_DEFAULT_AMOUNT_CNY);
    okx::u_price(&cex.client, amount).await
}

/// 构建 HTTP 客户端；OKX 域名在部分网络下被 DNS 污染，这里补一个 IP 覆盖。
async fn build_client(kind: Kind) -> Client {
    let base = Client::builder()
        .timeout(Duration::from_secs(15))
        .connect_timeout(Duration::from_secs(10))
        .user_agent(concat!("cex_sdk/", env!("CARGO_PKG_VERSION")))
        // 默认的 rustls-platform-verifier 在 Termux / Android 上无法初始化，
        // 这里改用内置的 Mozilla 根证书。
        .use_preconfigured_tls(tls_config())
        .build()
        .expect("构建 HTTP 客户端失败");

    if kind == Kind::Okx {
        if let Some(ip) = dns::fallback_ip(&base, okx::HOST).await {
            return Client::builder()
                .timeout(Duration::from_secs(15))
                .connect_timeout(Duration::from_secs(10))
                .user_agent(concat!("cex_sdk/", env!("CARGO_PKG_VERSION")))
                .use_preconfigured_tls(tls_config())
                .resolve(okx::HOST, SocketAddr::new(ip, 443))
                .build()
                .expect("构建 HTTP 客户端失败");
        }
    }

    base
}

/// 使用内置根证书的 rustls 配置。
fn tls_config() -> rustls::ClientConfig {
    let provider = rustls::crypto::aws_lc_rs::default_provider();
    let mut roots = rustls::RootCertStore::empty();
    roots.extend(webpki_roots::TLS_SERVER_ROOTS.iter().cloned());
    rustls::ClientConfig::builder_with_provider(std::sync::Arc::new(provider))
        .with_safe_default_protocol_versions()
        .expect("rustls 默认协议版本不可用")
        .with_root_certificates(roots)
        .with_no_client_auth()
}
