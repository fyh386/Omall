//! 检查 GitHub Release 更新：后台抓取最新版本、比较语义版本号并解析更新日志。

use std::time::Duration;

use serde_json::Value;

const DEFAULT_API: &str = "https://api.github.com/repos/fyh386/Omall/releases/latest";
const DEFAULT_FEED: &str = "https://github.com/fyh386/Omall/releases.atom";
const API_ENV: &str = "OMALL_UPDATE_API_URL";
const FEED_ENV: &str = "OMALL_UPDATE_FEED_URL";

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
        let client = reqwest::Client::builder()
            .user_agent(format!("omall/{}", current_version()))
            .connect_timeout(Duration::from_secs(8))
            .timeout(Duration::from_secs(15))
            .build()
            .map_err(|e| format!("创建网络客户端失败：{e}"))?;
        let api_url = env_or(API_ENV, DEFAULT_API);
        match fetch_from_api(&client, &api_url).await {
            Ok(info) => Ok(info),
            Err(api_err) => {
                // GitHub API 匿名请求有速率限制（403），失败时回退到 Releases Atom 源。
                let feed_url = env_or(FEED_ENV, DEFAULT_FEED);
                fetch_from_feed(&client, &feed_url)
                    .await
                    .map_err(|feed_err| format!("{api_err}；备用源失败：{feed_err}"))
            }
        }
    })
}

fn env_or(key: &str, default: &str) -> String {
    std::env::var(key)
        .ok()
        .filter(|value| !value.trim().is_empty())
        .unwrap_or_else(|| default.to_string())
}

async fn fetch_from_api(client: &reqwest::Client, url: &str) -> Result<UpdateInfo, String> {
    let resp = client
        .get(url)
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
}

async fn fetch_from_feed(client: &reqwest::Client, url: &str) -> Result<UpdateInfo, String> {
    let resp = client
        .get(url)
        .header(
            reqwest::header::ACCEPT,
            "application/atom+xml, application/xml;q=0.9, */*;q=0.8",
        )
        .send()
        .await
        .map_err(|e| format!("检查更新失败：{e}"))?;
    let status = resp.status();
    let text = resp.text().await.unwrap_or_default();
    if !status.is_success() {
        let detail = text.chars().take(300).collect::<String>();
        return Err(format!("检查更新失败（{status}）：{detail}"));
    }
    parse_feed_latest(&text)
}

fn tag_content<'a>(block: &'a str, tag: &str) -> Option<&'a str> {
    let open = format!("<{tag}");
    let close = format!("</{tag}>");
    let start = block.find(&open)?;
    let after = &block[start + open.len()..];
    let gt = after.find('>')?;
    let content_start = start + open.len() + gt + 1;
    let end = block[content_start..].find(&close)?;
    Some(&block[content_start..content_start + end])
}

fn link_alternate(block: &str) -> String {
    for part in block.split("<link") {
        if !part.contains("rel=\"alternate\"") {
            continue;
        }
        let Some(href_pos) = part.find("href=\"") else {
            continue;
        };
        let rest = &part[href_pos + 6..];
        if let Some(end) = rest.find('"') {
            return decode_entities(&rest[..end]);
        }
    }
    String::new()
}

fn decode_entities(input: &str) -> String {
    let mut out = String::with_capacity(input.len());
    let mut chars = input.chars().peekable();
    while let Some(c) = chars.next() {
        if c != '&' {
            out.push(c);
            continue;
        }
        let mut ent = String::new();
        let mut found = false;
        while let Some(&next) = chars.peek() {
            chars.next();
            if next == ';' {
                found = true;
                break;
            }
            if ent.len() >= 12 || next.is_whitespace() {
                out.push('&');
                out.push_str(&ent);
                if !next.is_whitespace() {
                    out.push(next);
                }
                ent.clear();
                found = false;
                break;
            }
            ent.push(next);
        }
        if !found {
            if !ent.is_empty() {
                out.push('&');
                out.push_str(&ent);
            }
            continue;
        }
        let decoded = match ent.as_str() {
            "lt" => Some('<'),
            "gt" => Some('>'),
            "amp" => Some('&'),
            "quot" => Some('"'),
            "apos" => Some('\''),
            "nbsp" => Some(' '),
            _ if ent.starts_with("#x") || ent.starts_with("#X") => {
                u32::from_str_radix(&ent[2..], 16).ok().and_then(char::from_u32)
            }
            _ if ent.starts_with('#') => ent[1..].parse::<u32>().ok().and_then(char::from_u32),
            _ => None,
        };
        match decoded {
            Some(ch) => out.push(ch),
            None => {
                out.push('&');
                out.push_str(&ent);
                out.push(';');
            }
        }
    }
    out
}

fn html_to_text(html: &str) -> String {
    let mut out = String::with_capacity(html.len());
    let mut rest = html;
    while let Some(lt) = rest.find('<') {
        out.push_str(&rest[..lt]);
        let after = &rest[lt..];
        let Some(gt) = after.find('>') else {
            out.push_str(after);
            rest = "";
            break;
        };
        let tag = after[1..gt].trim().to_ascii_lowercase();
        let tag_name = tag
            .trim_start_matches('/')
            .split(|c: char| c.is_whitespace() || c == '/')
            .next()
            .unwrap_or("");
        match tag_name {
            "br" => out.push('\n'),
            "li" => {
                if !out.ends_with('\n') {
                    out.push('\n');
                }
                out.push_str("• ");
            }
            "p" | "div" | "h1" | "h2" | "h3" | "h4" | "h5" | "h6" | "tr" | "ul" | "ol" => {
                if tag.starts_with('/') && !out.ends_with('\n') {
                    out.push('\n');
                } else if !tag.starts_with('/') && !out.is_empty() && !out.ends_with('\n') {
                    out.push('\n');
                }
            }
            _ => {}
        }
        rest = &after[gt + 1..];
    }
    out.push_str(rest);
    let text = decode_entities(&out);
    let mut lines: Vec<String> = Vec::new();
    for line in text.lines() {
        let line = line.trim_end().to_string();
        if line.trim().is_empty() {
            if lines.last().is_some_and(|l: &String| !l.is_empty()) {
                lines.push(String::new());
            }
        } else {
            lines.push(line);
        }
    }
    while lines.last().is_some_and(|l| l.is_empty()) {
        lines.pop();
    }
    lines.join("\n")
}

fn parse_feed_latest(xml: &str) -> Result<UpdateInfo, String> {
    let entry_start = xml.find("<entry").ok_or_else(|| "更新源没有发布记录".to_string())?;
    let entry_rest = &xml[entry_start..];
    let entry_end = entry_rest
        .find("</entry>")
        .map(|i| i + "</entry>".len())
        .unwrap_or(entry_rest.len());
    let entry = &entry_rest[..entry_end];
    let title = tag_content(entry, "title")
        .map(decode_entities)
        .unwrap_or_default();
    if title.trim().is_empty() {
        return Err("更新源缺少版本号".into());
    }
    let content = tag_content(entry, "content")
        .map(decode_entities)
        .unwrap_or_default();
    let published_at = tag_content(entry, "updated")
        .map(decode_entities)
        .unwrap_or_default();
    let href = link_alternate(entry);
    Ok(UpdateInfo {
        version: normalize_version(&title),
        html_url: if href.is_empty() {
            "https://github.com/fyh386/Omall/releases".to_string()
        } else {
            href
        },
        body: html_to_text(&content),
        published_at,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_atom_feed_release() {
        let xml = r#"<?xml version="1.0" encoding="UTF-8"?>
<feed xmlns="http://www.w3.org/2005/Atom">
  <entry>
    <id>tag:github.com,2008:Repository/1/v0.22.0</id>
    <updated>2026-12-18T06:55:49Z</updated>
    <link rel="alternate" type="text/html" href="https://github.com/fyh386/Omall/releases/tag/v0.22.0"/>
    <title>v0.22.0</title>
    <content type="html">&lt;h2&gt;omall v0.22.0&lt;/h2&gt;
&lt;ul&gt;
&lt;li&gt;&lt;strong&gt;主题系统升级&lt;/strong&gt;：9 套主题 &amp;amp; 自定义样式&lt;/li&gt;
&lt;/ul&gt;</content>
  </entry>
  <entry><title>v0.21.0</title></entry>
</feed>"#;
        let info = parse_feed_latest(xml).unwrap();
        assert_eq!(info.version, "0.22.0");
        assert_eq!(
            info.html_url,
            "https://github.com/fyh386/Omall/releases/tag/v0.22.0"
        );
        assert_eq!(info.published_at, "2026-12-18T06:55:49Z");
        assert!(info.body.contains("omall v0.22.0"), "body={}", info.body);
        assert!(info.body.contains("• 主题系统升级"), "body={}", info.body);
        assert!(info.body.contains("9 套主题 & 自定义样式"), "body={}", info.body);
        assert!(!info.body.contains("<"), "body={}", info.body);
    }

    #[test]
    fn compares_semver_tags() {
        assert!(is_newer("v0.23.0", "0.22.0"));
        assert!(is_newer("0.22.1", "v0.22.0"));
        assert!(!is_newer("v0.22.0", "0.22.0"));
        assert!(!is_newer("v0.21.9", "0.22.0"));
        assert_eq!(normalize_version("V1.2.3-beta"), "1.2.3");
    }
}
