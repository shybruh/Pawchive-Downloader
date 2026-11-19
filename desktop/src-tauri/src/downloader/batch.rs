//! Links in bulk and the failed files' report: the links of a pasted text or a text file (comments
//! left out, each link once), what a queued link stands for (a creator, one of their posts, an
//! album… so the same thing isn't queued twice), and the report of failed files with their posts
//! and links. A port of services/batch_loader.py, bridge/app_bridge.py _get_link_identity and
//! _failed_report_text, checked against them by tools/golden_batch.py.

use super::links::{self, ParsedLink};
use serde_json::{json, Value};
use std::collections::HashSet;

/// str.splitlines: every line break Python knows
fn py_splitlines(s: &str) -> Vec<&str> {
    let mut out = Vec::new();
    let mut start = 0;
    let mut it = s.char_indices().peekable();
    while let Some((i, c)) = it.next() {
        if matches!(c, '\n' | '\r' | '\x0b' | '\x0c' | '\x1c' | '\x1d' | '\x1e' | '\u{85}' | '\u{2028}' | '\u{2029}') {
            out.push(&s[start..i]);
            let mut end = i + c.len_utf8();
            if c == '\r' && it.peek().is_some_and(|(_, n)| *n == '\n') {
                it.next();
                end += 1;
            }
            start = end;
        }
    }
    if start < s.len() {
        out.push(&s[start..]);
    }
    out
}

/// BatchLoader.parse_urls_from_text: the links of a text, comment lines ("#", "//") left out,
/// each link once in order
pub fn parse_urls(text: &str) -> Vec<String> {
    let url = regex::Regex::new(r#"https?://[^\s"'<>]+"#).unwrap();
    let mut out: Vec<String> = Vec::new();
    for line in py_splitlines(text) {
        let cleaned = line.trim();
        if cleaned.is_empty() || cleaned.starts_with('#') || cleaned.starts_with("//") {
            continue;
        }
        if let Some(m) = url.find(cleaned) {
            out.push(m.as_str().trim_end_matches(|c| ".,;!?'\")>]}".contains(c)).to_string());
        } else if cleaned.contains("nhentai.net/g/") || cleaned.contains("saint2.su") {
            out.push(format!("https://{}", cleaned.trim_start_matches('/')));
        }
    }
    let mut seen = HashSet::new();
    out.retain(|u| seen.insert(u.clone()));
    out
}

/// BatchLoader.load_urls_from_file: (links, error)
pub fn load_urls_from_file(path: &str) -> (Vec<String>, String) {
    if !std::path::Path::new(path).exists() {
        return (Vec::new(), format!("File not found: {path}"));
    }
    match std::fs::read(path) {
        Ok(b) => (parse_urls(&String::from_utf8_lossy(&b)), String::new()),
        Err(e) => (Vec::new(), format!("Error reading batch file: {e}")),
    }
}

fn capitalize(s: &str) -> String {
    let mut c = s.chars();
    match c.next() {
        Some(f) => f.to_uppercase().collect::<String>() + &c.as_str().to_lowercase(),
        None => String::new(),
    }
}

/// What a link stands for in the queue: (kind "artist" | "post" | "external", key, the creator's
/// key for a post, a name for the log)
pub fn link_identity(p: &ParsedLink) -> (String, String, Option<String>, String) {
    if p.is_external() {
        let pid = p.post_id.clone().filter(|i| !i.is_empty()).unwrap_or_else(|| p.raw_url.clone());
        return ("external".into(), format!("{}:{pid}", p.provider.to_lowercase()), None, format!("{} ({pid})", capitalize(&p.provider)));
    }
    let (service, user) = (p.service.to_lowercase(), p.user_id.to_lowercase());
    let artist = format!("artist:{service}:{user}");
    match p.post_id.as_deref().filter(|i| p.is_single_post && !i.is_empty()) {
        Some(post) => ("post".into(), format!("post:{service}:{user}:{}", post.to_lowercase()), Some(artist),
                       format!("post {post} ({} / user {})", p.service, p.user_id)),
        None => ("artist".into(), artist, None, format!("artist {} ({})", p.user_id, p.service)),
    }
}

fn text(t: &Value, k: &str) -> String {
    match t.get(k) {
        Some(Value::String(s)) => s.clone(),
        None | Some(Value::Null) => String::new(),
        Some(o) => o.to_string(),
    }
}

/// The failed files' report (files as DownloadTask.to_dict)
pub fn failed_report(tasks: &[Value], export_date: &str) -> String {
    let bar = "=".repeat(80);
    let post_link = |t: &Value| {
        let p = text(t, "post_url");
        if p.is_empty() && !text(t, "service").is_empty() && !text(t, "post_id").is_empty() {
            format!("https://pawchive.pw/{}/user/{}/post/{}", text(t, "service"), text(t, "creator_name"), text(t, "post_id"))
        } else {
            p
        }
    };
    let or = |s: String, d: &str| if s.is_empty() { d.to_string() } else { s };
    let mut lines = vec![bar.clone(), "Pawchive Downloader — Failed Downloads Manual Inspection & Links Export".into(),
                         format!("Export Date: {export_date}"), format!("Total Failed Tasks Exported: {}", tasks.len()), bar.clone(), String::new()];
    for (i, t) in tasks.iter().enumerate() {
        let name = super::py::basename(&text(t, "target_path")).to_string();
        lines.push(format!("[{}] File: {name}", i + 1));
        lines.push(format!("    File Size: {}", super::queue_view::format_size(t["file_size"].as_i64().unwrap_or(0))));
        lines.push(format!("    Post Title: {}", or(text(t, "post_title"), "Untitled")));
        lines.push(format!("    Post ID: {}", or(text(t, "post_id"), "N/A")));
        lines.push(format!("    Creator: {} [{}]", or(text(t, "creator_name"), "Unknown"), or(text(t, "service"), "N/A")));
        lines.push(format!("    Post Link: {}", or(post_link(t), "N/A")));
        lines.push(format!("    Direct Download Link: {}", text(t, "url")));
        lines.push(format!("    Target Destination: {}", text(t, "target_path")));
        lines.push(format!("    Error Reason: {}", or(text(t, "error_msg"), "Download failed")));
        lines.push(format!("    Retries Attempted: {}", t["retry_count"].as_i64().unwrap_or(0)));
        let fb: Vec<String> = t["fallback_urls"].as_array().into_iter().flatten().map(|u| text(&json!({"u": u}), "u")).collect();
        if !fb.is_empty() {
            lines.push("    Alternative Mirror URLs:".into());
            lines.extend(fb.iter().take(3).map(|u| format!("      - {u}")));
        }
        lines.push(String::new());
    }
    lines.extend([bar.clone(), "RAW DIRECT DOWNLOAD URLS (For curl / wget / browser / download manager):".into(), bar.clone()]);
    lines.extend(tasks.iter().map(|t| text(t, "url")).filter(|u| !u.is_empty()));
    lines.extend([String::new(), bar.clone(), "RAW CANONICAL POST URLS (For browser inspection):".into(), bar]);
    let mut seen = HashSet::new();
    for t in tasks {
        let p = post_link(t);
        if !p.is_empty() && seen.insert(p.clone()) {
            lines.push(p);
        }
    }
    lines.push(String::new());
    lines.join("\n")
}

/// Call "batch": {"op": "links", "input"} → {"urls", "error", "links": [{"url", "valid", "identity"}]}
/// (the input is a file when one is there by that name, else the text itself);
/// {"op": "failed_report", "path", "tasks", "export_date"} → null (the report written)
pub fn call(a: &Value) -> Result<Value, String> {
    match a["op"].as_str().unwrap_or("") {
        "links" => {
            let input = a["input"].as_str().unwrap_or("");
            let (urls, error) = if !input.is_empty() && std::path::Path::new(input).exists() { load_urls_from_file(input) } else { (parse_urls(input), String::new()) };
            let links: Vec<Value> = urls.iter().map(|u| {
                let p = links::parse(u);
                let identity = p.is_valid.then(|| {
                    let (k, key, parent, name) = link_identity(&p);
                    json!([k, key, parent, name])
                });
                json!({"url": u, "valid": p.is_valid, "identity": identity})
            }).collect();
            Ok(json!({"urls": urls, "error": error, "links": links}))
        }
        "failed_report" => {
            let tasks = a["tasks"].as_array().cloned().unwrap_or_default();
            let text = failed_report(&tasks, a["export_date"].as_str().unwrap_or(""));
            // (written as Python wrote it, in text mode)
            let text = if cfg!(windows) { text.replace('\n', "\r\n") } else { text };
            std::fs::write(a["path"].as_str().unwrap_or(""), text).map_err(|e| e.to_string())?;
            Ok(Value::Null)
        }
        other => Err(format!("unknown batch op {other}")),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn matches_python() {
        let fx: Value = serde_json::from_str(include_str!("../../tests/fixtures/batch.json")).unwrap();
        for r in fx["reports"].as_array().unwrap() {
            assert_eq!(failed_report(r["tasks"].as_array().unwrap(), "2026-11-19 12:00:00"), r["text"].as_str().unwrap());
        }
        for t in fx["texts"].as_array().unwrap() {
            assert_eq!(json!(parse_urls(t["text"].as_str().unwrap())), t["urls"], "{:?}", t["text"]);
        }
        for l in fx["links"].as_array().unwrap() {
            let p = links::parse(l["url"].as_str().unwrap());
            assert_eq!(p.is_valid, l["valid"].as_bool().unwrap(), "{}", l["url"]);
            if p.is_valid {
                let (k, key, parent, name) = link_identity(&p);
                assert_eq!(json!([k, key, parent, name]), l["identity"], "{}", l["url"]);
            }
        }
    }
}
