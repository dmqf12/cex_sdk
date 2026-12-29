//! DNS 兜底。
//!
//! 部分网络下 `www.okx.com` 会被 DNS 污染成链路本地地址（169.254.x.x），
//! 系统解析直接不可用。这里先看系统解析结果，拿不到公网 IP 时用
//! DNS-over-HTTPS（dns.google）取一个真实 IP，供 reqwest 的 `resolve` 使用。

use std::net::{IpAddr, Ipv4Addr, Ipv6Addr};

/// 返回需要覆盖的 IP：系统 DNS 已能解析出公网地址时返回 `None`。
///
/// `client` 用来发 DoH 请求（复用 SDK 的 TLS 配置）。
pub async fn fallback_ip(client: &reqwest::Client, host: &str) -> Option<IpAddr> {
    if let Ok(addrs) = tokio::net::lookup_host((host, 443u16)).await {
        if addrs.map(|a| a.ip()).any(is_public) {
            return None;
        }
    }
    doh_lookup(client, host).await
}

/// 通过 dns.google 查询 A 记录。
async fn doh_lookup(client: &reqwest::Client, host: &str) -> Option<IpAddr> {
    let url = format!("https://dns.google/resolve?name={host}&type=A");
    let value: serde_json::Value = client
        .get(url)
        .header("accept", "application/dns-json")
        .send()
        .await
        .ok()?
        .json()
        .await
        .ok()?;
    value["Answer"]
        .as_array()?
        .iter()
        .filter(|a| a["type"].as_u64() == Some(1))
        .filter_map(|a| a["data"].as_str()?.parse::<IpAddr>().ok())
        .find(|ip| is_public(*ip))
}

/// 是否是公网地址（排除私有、回环、链路本地、组播等）。
fn is_public(ip: IpAddr) -> bool {
    match ip {
        IpAddr::V4(v4) => is_public_v4(v4),
        IpAddr::V6(v6) => is_public_v6(v6),
    }
}

fn is_public_v4(v4: Ipv4Addr) -> bool {
    !(v4.is_private()
        || v4.is_loopback()
        || v4.is_link_local()
        || v4.is_unspecified()
        || v4.is_broadcast()
        || v4.is_multicast()
        || v4.octets()[0] == 0)
}

fn is_public_v6(v6: Ipv6Addr) -> bool {
    !(v6.is_loopback() || v6.is_unspecified() || v6.is_unique_local() || v6.is_multicast())
}
