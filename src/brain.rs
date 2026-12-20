//! Minimal OpenAI-compatible client for the master brain (default Lobotomy Labs profile API).
//!
//! Loopback HTTP only; no TLS stack is linked. Authentication comes from
//! `COMMUNITY_BUILD_BRAIN_KEY` or `API_SERVER_KEY` in `~/.lobotomy/.env`.

use serde_json::{json, Value};
use std::env;
use std::io::{Read, Write};
use std::net::TcpStream;
use std::time::Duration;

/// Where and how to reach the master brain.
#[derive(Clone, Debug)]
pub struct BrainConfig {
    pub base_url: String,
    pub api_key: String,
    pub model: String,
}

impl BrainConfig {
    /// Build config from environment: `COMMUNITY_BUILD_BRAIN_URL`, `COMMUNITY_BUILD_BRAIN_KEY`,
    /// `COMMUNITY_BUILD_MODEL`; falls back to the default profile API on port 8642 and the
    /// `API_SERVER_KEY` entry in `~/.lobotomy/.env`. Model defaults to `lobotomy-agent`
    /// (the agent execution the default profile exposes).
    pub fn from_env() -> Result<Self, String> {
        let base_url = env::var("COMMUNITY_BUILD_BRAIN_URL")
            .ok()
            .filter(|s| !s.is_empty())
            .unwrap_or_else(|| "http://127.0.0.1:8642/v1".to_string());
        let model = env::var("COMMUNITY_BUILD_MODEL")
            .ok()
            .filter(|s| !s.is_empty())
            .unwrap_or_else(|| "lobotomy-agent".to_string());
        let api_key = match env::var("COMMUNITY_BUILD_BRAIN_KEY").ok().filter(|s| !s.is_empty()) {
            Some(k) => k,
            None => read_env_file_key("API_SERVER_KEY").ok_or_else(|| {
                "no master brain key: set COMMUNITY_BUILD_BRAIN_KEY or API_SERVER_KEY in ~/.lobotomy/.env"
                    .to_string()
            })?,
        };
        Ok(Self { base_url, api_key, model })
    }

    /// Config with explicit parts (tests).
    pub fn new(base_url: &str, api_key: &str, model: &str) -> Self {
        Self {
            base_url: base_url.trim_end_matches('/').to_string(),
            api_key: api_key.to_string(),
            model: model.to_string(),
        }
    }
}

/// Read `KEY=value` from `~/.lobotomy/.env` (values may be quoted).
pub fn read_env_file_key(key: &str) -> Option<String> {
    let home = env::var("HOME").ok()?;
    let path = std::path::Path::new(&home).join(".lobotomy").join(".env");
    let text = std::fs::read_to_string(path).ok()?;
    for line in text.lines() {
        let line = line.trim();
        if line.starts_with('#') {
            continue;
        }
        let Some((k, v)) = line.split_once('=') else {
            continue;
        };
        if k.trim() == key {
            let v = v.trim().trim_matches('"').trim_matches('\'').to_string();
            if !v.is_empty() {
                return Some(v);
            }
        }
    }
    None
}

/// A single chat request.
pub fn chat(cfg: &BrainConfig, system: &str, user: &str, timeout_s: u64) -> Result<String, String> {
    let body = json!({
        "model": cfg.model,
        "messages": [
            {"role": "system", "content": system},
            {"role": "user", "content": user}
        ],
        "max_tokens": 4000,
        "stream": false
    });
    let value = post_chat(cfg, &body, timeout_s)?;
    if let Some(err) = value.get("error") {
        return Err(format!("master brain error: {}", short(&err.to_string(), 400)));
    }
    let content =
        value.pointer("/choices/0/message/content").and_then(|v| v.as_str()).ok_or_else(|| {
            format!("master brain returned no content: {}", short(&value.to_string(), 300))
        })?;
    Ok(content.to_string())
}

/// POST `/chat/completions` and return the parsed JSON response.
pub fn post_chat(cfg: &BrainConfig, body: &Value, timeout_s: u64) -> Result<Value, String> {
    let (host, port, path) = parse_http_url(&cfg.base_url)?;
    let payload = body.to_string();
    let req = format!(
        "POST {path}/chat/completions HTTP/1.1\r\nHost: {host}:{port}\r\nAuthorization: Bearer {}\r\nContent-Type: application/json\r\nAccept: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{}",
        cfg.api_key,
        payload.len(),
        payload
    );
    let (status, raw) = http_exchange(&host, port, req.as_bytes(), timeout_s)?;
    let text = decode_body(&raw);
    if status != 200 {
        return Err(format!("master brain HTTP {status}: {}", short(&text, 400)));
    }
    serde_json::from_str(&text)
        .map_err(|e| format!("master brain JSON: {e}: {}", short(&text, 300)))
}

fn parse_http_url(url: &str) -> Result<(String, u16, String), String> {
    let rest = url
        .strip_prefix("http://")
        .ok_or_else(|| format!("master brain URL must be http:// (loopback), got {url}"))?;
    let (authority, path) = match rest.split_once('/') {
        Some((a, p)) => (a, format!("/{p}")),
        None => (rest, String::new()),
    };
    let (host, port) = match authority.rsplit_once(':') {
        Some((h, p)) => {
            (h.to_string(), p.parse::<u16>().map_err(|_| format!("bad port in {url}"))?)
        }
        None => (authority.to_string(), 80),
    };
    let path = path.trim_end_matches('/').to_string();
    Ok((host, port, path))
}

fn http_exchange(
    host: &str,
    port: u16,
    req: &[u8],
    timeout_s: u64,
) -> Result<(u16, Vec<u8>), String> {
    let addr = format!("{host}:{port}");
    let mut stream = TcpStream::connect(&addr).map_err(|e| format!("connect {addr}: {e}"))?;
    let _ = stream.set_read_timeout(Some(Duration::from_secs(timeout_s)));
    let _ = stream.set_write_timeout(Some(Duration::from_secs(30)));
    stream.write_all(req).map_err(|e| format!("write {addr}: {e}"))?;
    let mut buf = Vec::new();
    stream.read_to_end(&mut buf).map_err(|e| format!("read {addr}: {e}"))?;
    let pos = buf
        .windows(4)
        .position(|w| w == b"\r\n\r\n")
        .ok_or_else(|| "master brain response has no header terminator".to_string())?;
    let head = String::from_utf8_lossy(&buf[..pos]).to_string();
    let status = head
        .lines()
        .next()
        .and_then(|l| l.split_whitespace().nth(1))
        .and_then(|s| s.parse::<u16>().ok())
        .ok_or_else(|| format!("bad status line: {}", short(&head, 120)))?;
    Ok((status, buf[pos + 4..].to_vec()))
}

/// Decode a chunked or identity body.
pub fn decode_body(raw: &[u8]) -> String {
    if let Some(text) = decode_chunked(raw) {
        return text;
    }
    String::from_utf8_lossy(raw).to_string()
}

fn decode_chunked(raw: &[u8]) -> Option<String> {
    let mut out = Vec::new();
    let mut i = 0usize;
    loop {
        let line_end = raw[i..].windows(2).position(|w| w == b"\r\n")? + i;
        let line = String::from_utf8_lossy(&raw[i..line_end]);
        let size = usize::from_str_radix(line.split(';').next()?.trim(), 16).ok()?;
        i = line_end + 2;
        if size == 0 {
            break;
        }
        if i + size > raw.len() {
            return None;
        }
        out.extend_from_slice(&raw[i..i + size]);
        i += size + 2;
    }
    Some(String::from_utf8_lossy(&out).to_string())
}

/// Pull a JSON object out of model text that may be fenced or wrapped in prose.
pub fn extract_json(content: &str) -> Result<Value, String> {
    let mut text = content.trim().to_string();
    if text.starts_with("```") {
        if let Some(first_nl) = text.find('\n') {
            let after = &text[first_nl + 1..];
            if let Some(end) = after.rfind("```") {
                text = after[..end].trim().to_string();
            }
        }
    }
    if let Ok(v) = serde_json::from_str::<Value>(&text) {
        if v.is_object() {
            return Ok(v);
        }
    }
    let start =
        text.find('{').ok_or_else(|| "master brain reply has no JSON object".to_string())?;
    let end = text
        .rfind('}')
        .ok_or_else(|| "master brain reply has an unterminated JSON object".to_string())?;
    if end <= start {
        return Err("master brain reply has no JSON object".to_string());
    }
    serde_json::from_str::<Value>(&text[start..=end])
        .map_err(|e| format!("master brain reply is not valid JSON: {e}"))
}

fn short(s: &str, n: usize) -> String {
    let flat: String = s.chars().map(|c| if c == '\n' { ' ' } else { c }).collect();
    if flat.chars().count() <= n {
        flat
    } else {
        format!("{}…", flat.chars().take(n).collect::<String>())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::net::TcpListener;
    use std::thread;

    #[test]
    fn extracts_fenced_json() {
        let v = extract_json("```json\n{\"title\":\"t\"}\n```").unwrap();
        assert_eq!(v["title"], "t");
    }

    #[test]
    fn extracts_wrapped_json() {
        let v = extract_json("Here is the plan: {\"title\":\"t\",\"changes\":[]} thanks").unwrap();
        assert_eq!(v["title"], "t");
    }

    #[test]
    fn chunked_body_decodes() {
        let raw = b"0f\r\n{\"ok\":true}    \r\n2\r\n }\r\n0\r\n\r\n";
        let s = decode_body(raw);
        assert!(s.trim_start().starts_with("{\"ok\":true}"));
    }

    #[test]
    fn parses_default_url() {
        let (h, p, path) = parse_http_url("http://127.0.0.1:8642/v1").unwrap();
        assert_eq!(h, "127.0.0.1");
        assert_eq!(p, 8642);
        assert_eq!(path, "/v1");
    }

    #[test]
    fn chat_roundtrips_against_mock() {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let addr = listener.local_addr().unwrap();
        let handle = thread::spawn(move || {
            let (mut s, _) = listener.accept().unwrap();
            let mut buf = [0u8; 65536];
            let _ = s.read(&mut buf);
            let body = "{\"choices\":[{\"message\":{\"content\":\"pong\"}}]}";
            let resp = format!(
                "HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{}",
                body.len(),
                body
            );
            s.write_all(resp.as_bytes()).unwrap();
        });
        let cfg = BrainConfig::new(&format!("http://{}", addr), "k", "lobotomy-agent");
        let out = chat(&cfg, "sys", "hi", 10).unwrap();
        assert_eq!(out, "pong");
        handle.join().unwrap();
    }
}
