//! 检查 GitHub Release 更新：后台抓取最新版本、比较语义版本号并解析更新日志。

use std::time::Duration;

use serde_json::Value;

const DEFAULT_API: &str = "https://api.github.com/repos/fyh386/Omall/releases/latest";
const API_ENV: &str = "OMALL_UPDATE_API_URL";

#[derive(Clone, Debug)]
pub struct UpdateInfo {
    pub version: String,
    pub html_url: String,
    pub body: String,
    pub published_at: String,
}

pub fn current_version() -> &'static str {
    env!("CARGO_PKG_VERSION")
}

fn normalize_version(raw: &str) -> String {
    raw.trim()
        .trim_start_matches(['v', 'V'])
        .split(['-', '+'])
        .next()
        .unwrap_or("")
        .to_string()
}

fn parse_version(raw: &str) -> Vec<u64> {
    normalize_version(raw)
        .split('.')
        .map(|part| part.parse::<u64>().unwrap_or(0))
        .collect()
}

pub fn is_newer(latest: &str, current: &str) -> bool {
    let a = parse_version(latest);
    let b = parse_version(current);
    let len = a.len().max(b.len());
    for i in 0..len {
        let av = a.get(i).copied().unwrap_or(0);
        let bv = b.get(i).copied().unwrap_or(0);
        if av != bv {
            return av > bv;
        }
    }
    false
}

pub fn fetch_latest() -> Result<UpdateInfo, String> {
    let rt = tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()
        .map_err(|e| format!("创建更新检查运行时失败：{e}"))?;
    rt.block_on(async {
        let url = std::env::var(API_ENV)
            .ok()
            .filter(|value| !value.trim().is_empty())
            .unwrap_or_else(|| DEFAULT_API.to_string());
        let client = reqwest::Client::builder()
            .user_agent(format!("omall/{}", current_version()))
            .connect_timeout(Duration::from_secs(8))
            .timeout(Duration::from_secs(15))
            .build()
            .map_err(|e| format!("创建网络客户端失败：{e}"))?;
        let resp = client
            .get(&url)
            .header(reqwest::header::ACCEPT, "application/vnd.github+json")
            .send()
            .await
            .map_err(|e| format!("检查更新失败：{e}"))?;
        let status = resp.status();
        let text = resp.text().await.unwrap_or_default();
        if !status.is_success() {
            let detail = text.chars().take(300).collect::<String>();
            return Err(format!("检查更新失败（{status}）：{detail}"));
        }
        let value: Value =
            serde_json::from_str(&text).map_err(|e| format!("解析更新信息失败：{e}"))?;
        let tag = value
            .get("tag_name")
            .and_then(|v| v.as_str())
            .unwrap_or("")
            .trim()
            .to_string();
        if tag.is_empty() {
            return Err("更新信息缺少版本号".into());
        }
        Ok(UpdateInfo {
            version: normalize_version(&tag),
            html_url: value
                .get("html_url")
                .and_then(|v| v.as_str())
                .unwrap_or("https://github.com/fyh386/Omall/releases")
                .to_string(),
            body: value
                .get("body")
                .and_then(|v| v.as_str())
                .unwrap_or("")
                .to_string(),
            published_at: value
                .get("published_at")
                .and_then(|v| v.as_str())
                .unwrap_or("")
                .to_string(),
        })
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn compares_semver_tags() {
        assert!(is_newer("v0.23.0", "0.22.0"));
        assert!(is_newer("0.22.1", "v0.22.0"));
        assert!(!is_newer("v0.22.0", "0.22.0"));
        assert!(!is_newer("v0.21.9", "0.22.0"));
        assert_eq!(normalize_version("V1.2.3-beta"), "1.2.3");
    }
}
