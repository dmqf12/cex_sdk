//! 密钥配置：从 `config/cex_key.json` 读取。
//!
//! 查找顺序：
//! 1. 环境变量 `CEX_KEY_FILE` 指定的路径
//! 2. 当前工作目录下的 `config/cex_key.json`
//! 3. 编译时所在项目的 `config/cex_key.json`（方便从任意目录跑 example）

use crate::error::{Error, Result};
use serde::Deserialize;
use std::path::{Path, PathBuf};

/// 单个交易所的密钥。
#[derive(Debug, Clone, Deserialize, Default)]
pub struct Keys {
    /// API Key
    #[serde(default)]
    pub api_key: String,
    /// API Secret
    #[serde(default)]
    pub secret: String,
    /// 口令（OKX / Bitget 需要，Binance 留空）
    #[serde(default)]
    pub passphrase: String,
}

impl Keys {
    /// 是否已配置（api_key 和 secret 都非空）。
    pub fn is_configured(&self) -> bool {
        !self.api_key.is_empty() && !self.secret.is_empty()
    }
}

/// 配置文件整体结构。
#[derive(Debug, Clone, Deserialize)]
pub struct Config {
    /// Binance（bn）
    pub bn: Keys,
    /// OKX（okx）
    pub okx: Keys,
    /// Bitget（bg）
    pub bg: Keys,
}

impl Config {
    /// 按默认路径加载配置。
    pub fn load() -> Result<Self> {
        let candidates = Self::candidate_paths();
        for path in &candidates {
            if path.exists() {
                return Self::load_from(path);
            }
        }
        Err(Error::Config(format!(
            "找不到配置文件，尝试过: {}",
            candidates
                .iter()
                .map(|p| p.display().to_string())
                .collect::<Vec<_>>()
                .join(", ")
        )))
    }

    /// 从指定路径加载配置。
    pub fn load_from(path: impl AsRef<Path>) -> Result<Self> {
        let path = path.as_ref();
        let text = std::fs::read_to_string(path)
            .map_err(|e| Error::Config(format!("读取 {} 失败: {e}", path.display())))?;
        serde_json::from_str(&text)
            .map_err(|e| Error::Config(format!("解析 {} 失败: {e}", path.display())))
    }

    fn candidate_paths() -> Vec<PathBuf> {
        let mut paths = Vec::new();
        if let Ok(p) = std::env::var("CEX_KEY_FILE") {
            paths.push(PathBuf::from(p));
        }
        paths.push(PathBuf::from("config/cex_key.json"));
        paths.push(PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("config/cex_key.json"));
        paths
    }
}
