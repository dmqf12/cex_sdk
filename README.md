# cex_sdk

`bn`（Binance）/ `okx`（OKX）/ `bg`（Bitget）三家交易所的统一 Rust SDK：现货与合约价格、账户资产、合约仓位。

## 目录结构

```
cex_sdk/
├── config/cex_key.json     # 密钥（chmod 600）
└── src/
    ├── lib.rs              # 对外入口：Cex 客户端 + 统一导出
    ├── config.rs           # 配置加载
    ├── error.rs            # 统一错误类型
    ├── model.rs            # Asset / Position / Market / Side
    ├── util.rs             # 时间、HMAC 签名、hex/base64、HTTP 封装
    ├── dns.rs              # 域名被污染时的 DoH 兜底
    └── exchanges/
        ├── mod.rs          # 交易对归一化
        ├── bn.rs           # Binance
        ├── okx.rs          # OKX
        └── bg.rs           # Bitget
```

## 用法

```rust
use cex_sdk::{Cex, Market};

let bn = Cex::bn().await?;                            // 或 Cex::okx() / Cex::bg()

let spot: f64 = bn.price("BTC", Market::Spot).await?;     // 现货价
let swap: f64 = bn.price("BTC", Market::Futures).await?;  // 合约价
let usdc: f64 = bn.price("BTCUSDC", Market::Futures).await?; // 计价币可指定 USDC

let assets = bn.assets().await?;                      // Vec<Asset>
let positions: serde_json::Value = bn.positions().await?;  // JSON 数组

let u = cex_sdk::u_price(None).await?;                // USDT/CNY 的 C2C 价格，默认 1000 CNY 档
let u2 = cex_sdk::u_price(Some(50_000.0)).await?;     // 指定金额档
// 返回 Vec<f64> = [bid, ask]：bid = 卖出 USDT 的最优价，ask = 买入 USDT 的最优价
println!("卖={} 买={}", u[0], u[1]);
```

`symbol` 支持 `BTC` / `BTCUSDT` / `BTC-USDC-SWAP`，计价币按 symbol 识别，缺省 USDT。

### 仓位 JSON 字段

```json
{
  "coin": "BTC",
  "symbol": "BTCUSDT",
  "side": "long",
  "leverage": 100.0,
  "entry_price": 50770.3686,
  "contracts": 2.0,
  "size": 0.0199788,
  "notional": 962.59,
  "margin": 9.6371,
  "pnl": -51.69,
  "liq_price": 23293.1246
}
```

- `side`：`long` / `short`
- `contracts`：交易所原始持仓量（okx 是张数，bn / bg 是币数）
- `size`：统一换算成币的持仓数量
- `notional` / `margin` / `pnl`：金额，单位为**计价币**（看 `symbol` 后缀，可能是 USDT 也可能是 USDC）
- `liq_price`：无强平价时为 `null`

## 配置

`config/cex_key.json`：

```json
{
  "bn":   { "api_key": "", "secret": "" },
  "okx":  { "api_key": "", "secret": "", "passphrase": "" },
  "bg":   { "api_key": "", "secret": "", "passphrase": "" }
}
```

查找顺序：环境变量 `CEX_KEY_FILE` → `./config/cex_key.json` → 项目根 `config/cex_key.json`。
行情类接口（`price`）不需要密钥；`assets` / `positions` 缺 key 会返回 `Error::MissingKey`。

## 接口对照

| 能力 | bn | okx | bg |
|---|---|---|---|
| 现货价 | `/api/v3/ticker/price` | `/api/v5/market/ticker` | `/api/v2/spot/market/tickers` |
| 合约价 | `/fapi/v1/ticker/price` | `/api/v5/market/ticker`（SWAP） | `/api/v2/mix/market/ticker` |
| 资产 | `/api/v3/account` + `/sapi/v1/asset/get-funding-asset` | `/api/v5/account/balance` | `/api/v2/spot/account/assets` |
| 仓位 | `/fapi/v2/positionRisk` | `/api/v5/account/positions?instType=SWAP` | `/api/v2/mix/position/all-position`（USDT + USDC 本位） |
| U 价（USDT/CNY） | — | `/v3/c2c/tradingOrders/books`（C2C，1000 CNY 档） | — |

资产估值的来源：
- bn / bg 接口不带估值字段，非 USDT/USDC 币用现货 ticker 折算（先查 `{coin}USDT`，再查 `{coin}USDC`，都取不到则 `usd_value = null`）
- okx 用接口自带的 `eqUsd`

仓位来源：
- bn：`/fapi/v2/positionRisk`（USDT / USDC 本位都在里面）
- okx：`/api/v5/account/positions?instType=SWAP`（USDT / USDC 本位都在里面）
- bg：分别查 `productType=USDT-FUTURES` 和 `USDC-FUTURES` 再合并

## 环境适配（Termux / Android）

- `rustls-platform-verifier` 在 Android 上无法初始化，`src/lib.rs` 改用内置 webpki 根证书（`use_preconfigured_tls`）。
- `www.okx.com` 在部分网络下被 DNS 污染（解析到 `169.254.x.x`），`src/dns.rs` 会用 `dns.google` 的 DoH 结果给 reqwest 做 `resolve` 覆盖。

