//! 统一错误类型。

use thiserror::Error;

/// SDK 统一错误。
#[derive(Debug, Error)]
pub enum Error {
    /// 配置文件缺失或格式不对
    #[error("配置错误: {0}")]
    Config(String),

    /// 该交易所未配置密钥
    #[error("{0} 未配置 api_key / secret")]
    MissingKey(&'static str),

    /// 网络层失败（超时、连接、HTTP 非 2xx）
    #[error("请求失败: {0}")]
    Http(String),

    /// 响应不是合法 JSON 或字段缺失
    #[error("解析失败: {0}")]
    Parse(String),

    /// 交易所业务错误码
    #[error("{exchange} 返回错误 {code}: {msg}")]
    Api {
        exchange: &'static str,
        code: String,
        msg: String,
    },

    /// 本地 IO
    #[error(transparent)]
    Io(#[from] std::io::Error),
}

/// 统一 `Result` 别名。
pub type Result<T> = std::result::Result<T, Error>;
