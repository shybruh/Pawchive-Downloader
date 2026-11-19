//! The queue's own file: the export's snapshot (a summary, the settings it was made with, the
//! posts and the files) and reading one back. A queue file can come from anywhere, so its save
//! paths are never trusted as they are: paths inside your download folders are kept, paths under
//! the exporting computer's download folder are moved under yours, anything else is placed inside
//! your download folder (one could otherwise make the app write into any folder, the Windows
//! Startup folder say). Files already on disk are marked finished; restored files too (the
//! crash journal's). A port of bridge/app_bridge.py _read_queue_file, _safe_import_path,
//! _verify_task_on_disk and _queue_snapshot, checked against them by tools/golden_queue_file.py.

use super::naming::clean_filesystem_text;
use super::py::{abspath, commonpath, dirname, join, normcase, normpath, relpath, splitroot};
use crate::path_translation::Translator;
use serde_json::{json, Map, Value};
use std::collections::HashSet;

fn log(level: &str, msg: &str) {
    super::service::log_app(level, msg, "session", "");
}

fn text(v: Option<&Value>) -> String {
    match v {
        Some(Value::String(s)) => s.clone(),
        None | Some(Value::Null) => String::new(),
        Some(o) => o.to_string(),
    }
}

fn int(v: Option<&Value>) -> i64 {
    match v {
        Some(Value::Number(n)) => n.as_i64().unwrap_or_else(|| n.as_f64().unwrap_or(0.0) as i64),
        Some(Value::String(s)) => s.trim().parse().unwrap_or(0),
        Some(Value::Bool(b)) => *b as i64,
        _ => 0,
    }
}

/// os.path.isabs (Python 3.13: a drive and a root, or a share)
fn isabs(p: &str) -> bool {
    let (drive, root, _) = splitroot(p);
    !drive.is_empty() && !root.is_empty()
}

/// The download folders (the app's and the Watchlist's), as compared
pub fn roots_of(download_dir: &str, more: &[String]) -> HashSet<String> {
    std::iter::once(download_dir.to_string()).chain(more.iter().cloned()).filter(|r| !r.is_empty())
        .map(|r| normcase(&normpath(&abspath(&r)))).collect()
}

fn inside_allowed_root(norm: &str, roots: &HashSet<String>) -> bool {
    let mut p = normcase(norm);
    let mut parent = dirname(&p);
    while !parent.is_empty() && parent != p {
        if roots.contains(&parent) {
            return true;
        }
        p = parent;
        parent = dirname(&p);
    }
    false
}

fn inside(p: &str, root: &str) -> bool {
    let r = normcase(root);
    commonpath(&[normcase(p), r.clone()]).is_some_and(|c| c == r)
}

/// Where an imported file may be saved: (path, it pointed somewhere unexpected); ("", false): nowhere
pub fn safe_import_path(target: &str, old_root: &str, download_dir: &str, roots: &HashSet<String>, t: &mut Translator) -> (String, bool) {
    if target.is_empty() || download_dir.is_empty() {
        return (String::new(), false);
    }
    let base = normpath(&abspath(download_dir));
    let (target, old_root) = (t.localize(target, None), t.localize(old_root, None));
    let norm = if isabs(&target) { normpath(&abspath(&target)) } else { String::new() };
    if !norm.is_empty() && inside_allowed_root(&norm, roots) {
        return (norm, false);
    }
    // Rebuilt from its last folders, cleaned, inside the download folder
    let mut rel = String::new();
    if !old_root.is_empty() && !norm.is_empty() {
        let old = normpath(&abspath(&old_root));
        if inside(&norm, &old) && norm != old {
            rel = relpath(&norm, &old).unwrap_or_default();
        }
    }
    let src = if rel.is_empty() { &target } else { &rel };
    let mut parts: Vec<&str> = src.split(['\\', '/']).filter(|p| !p.is_empty() && *p != "." && *p != ".." && !p.ends_with(':')).collect();
    if parts.is_empty() {
        return (String::new(), false);
    }
    if rel.is_empty() {
        parts = parts[parts.len().saturating_sub(3)..].to_vec(); // creator / post / file
    }
    let clean: Vec<String> = parts.iter().map(|p| clean_filesystem_text(p, 150, "file")).collect();
    let mut all: Vec<&str> = vec![&base];
    all.extend(clean.iter().map(String::as_str));
    let new_path = normpath(&join(&all));
    if !inside(&new_path, &base) || new_path == base {
        return (String::new(), false);
    }
    (new_path, rel.is_empty())
}

/// A file already saved under its real name is finished (downloads are written to "<name>.part"
/// first); one that was being downloaded is waiting again
pub fn verify_on_disk(d: &mut Map<String, Value>) {
    let target = text(d.get("target_path"));
    let size = std::fs::metadata(&target).ok().filter(|m| m.is_file() || m.is_dir()).map(|m| m.len()).unwrap_or(0);
    let exists = !target.is_empty() && std::path::Path::new(&target).exists();
    if exists && size > 0 {
        let want = int(d.get("file_size"));
        if want <= 0 || size as i64 >= want {
            d.insert("status".into(), json!("completed"));
            d.insert("downloaded_bytes".into(), json!(size));
            d.insert("progress_pct".into(), json!(100));
            return;
        }
        d.insert("status".into(), json!("pending"));
    } else if matches!(text(d.get("status")).as_str(), "downloading" | "retrying") {
        d.insert("status".into(), json!("pending"));
    }
}

/// A queue file's files, their save paths made safe and checked against the disk; Err when it
/// isn't a queue file
pub fn read(path: &str, download_dir: &str, roots: &HashSet<String>) -> Result<Vec<Value>, String> {
    let raw = std::fs::read(path).map_err(|e| e.to_string())?;
    let data: Value = serde_json::from_str(&String::from_utf8(raw).map_err(|e| e.to_string())?).map_err(|e| e.to_string())?;
    let raw_tasks = match data.get("tasks") {
        Some(Value::Array(a)) if !a.is_empty() && data.is_object() => a.clone(),
        _ => return Err("The selected JSON file does not contain a valid 'tasks' list.".into()),
    };
    // Where the files were meant to go on the computer that exported the queue
    let mut old_root = data.get("settings").filter(|s| s.is_object()).map(|s| text(s.get("download_dir"))).unwrap_or_default();
    if old_root.is_empty() {
        old_root = data.get("_summary").filter(|s| s.is_object()).map(|s| text(s.get("destination_directory"))).unwrap_or_default();
    }
    let link = regex::Regex::new(r"(?i)^(https?|tg)://").unwrap();
    let mut t = Translator::here();
    let (mut tasks, mut moved, mut skipped) = (Vec::new(), 0, 0);
    for d in raw_tasks {
        let Value::Object(mut d) = d else { continue };
        if !link.is_match(&text(d.get("url"))) {
            skipped += 1;
            continue;
        }
        let target = t.localize(&text(d.get("target_path")), None);
        let (safe, was_moved) = safe_import_path(&target, &old_root, download_dir, roots, &mut t);
        if safe.is_empty() {
            skipped += 1;
            continue;
        }
        d.insert("target_path".into(), json!(safe));
        moved += was_moved as usize;
        verify_on_disk(&mut d);
        tasks.push(Value::Object(d));
    }
    if moved > 0 {
        log("warning", &format!("{moved} file(s) in the imported queue pointed outside your download folders; they'll be saved inside {download_dir} instead."));
    }
    if skipped > 0 {
        log("warning", &format!("{skipped} entr(y/ies) in the imported queue had no usable link and were left out."));
    }
    Ok(tasks)
}

/// The export's snapshot of the queue's files (DownloadTask.to_dict) and posts
pub fn snapshot(tasks: &[Value], groups: &[Value], app_version: &str, exported_at: &str, settings: &Map<String, Value>) -> Value {
    let st = |t: &Value| text(t.get("status"));
    let count = |f: &dyn Fn(&str) -> bool| tasks.iter().filter(|t| f(&st(t))).count();
    let completed = count(&|s| s == "completed");
    let failed = count(&|s| s == "failed");
    let pending = count(&|s| s == "pending" || s == "cancelled");
    let downloading = count(&|s| s == "downloading" || s == "retrying");
    let total: i64 = tasks.iter().map(|t| int(t.get("file_size")).max(int(t.get("downloaded_bytes")))).sum();
    let saved: i64 = tasks.iter().map(|t| int(t.get("downloaded_bytes"))).sum();
    let pct = if total > 0 { saved as f64 / total as f64 * 100.0 } else if completed == tasks.len() && !tasks.is_empty() { 100.0 } else { 0.0 };
    let mut creators: Vec<String> = tasks.iter().filter_map(|t| t.get("creator_name").and_then(Value::as_str).filter(|c| !c.is_empty()).map(str::to_string))
        .collect::<HashSet<_>>().into_iter().collect();
    creators.sort();
    let g = |k: &str| settings.get(k).cloned().unwrap_or(Value::Null);
    let size = super::queue_view::format_size;
    json!({
        "_summary": {
            "title": "Pawchive Downloader Queue State Backup", "app_version": app_version, "exported_at": exported_at,
            "creators": creators, "total_batches": groups.len(), "total_files": tasks.len(), "completed_files": completed,
            "pending_files": pending + downloading, "failed_files": failed, "overall_progress": format!("{pct:.1}%"),
            "current_saved_data": size(saved), "total_queue_data": size(total), "destination_directory": g("download_dir"),
        },
        "settings": {
            "download_dir": g("download_dir"), "threads": g("threads"), "user_agent": g("user_agent"),
            "subfolder_per_post": g("subfolder_per_post"), "date_prefix": g("date_prefix"), "file_index_prefix": g("file_index_prefix"),
        },
        "batches": groups,
        "tasks": tasks,
    })
}

/// Call "queue_file": {"op": "read", "path", "download_dir", "roots"} → [task fields];
/// {"op": "verify", "tasks"} → the tasks checked against the disk; {"op": "export", "path", "tasks",
/// "groups", "app_version", "exported_at", "settings"} → null (the file written)
pub fn call(a: &Value) -> Result<Value, String> {
    let s = |k: &str| a[k].as_str().unwrap_or("").to_string();
    let list = |k: &str| a[k].as_array().cloned().unwrap_or_default();
    match a["op"].as_str().unwrap_or("") {
        "read" => {
            let roots: Vec<String> = list("roots").iter().filter_map(|r| r.as_str().map(str::to_string)).collect();
            let dl = s("download_dir");
            Ok(json!(read(&s("path"), &dl, &roots_of(&dl, &roots))?))
        }
        "verify" => Ok(Value::Array(list("tasks").into_iter().map(|t| match t {
            Value::Object(mut m) => {
                verify_on_disk(&mut m);
                Value::Object(m)
            }
            o => o,
        }).collect())),
        "export" => {
            let v = snapshot(&list("tasks"), &list("groups"), &s("app_version"), &s("exported_at"), &a["settings"].as_object().cloned().unwrap_or_default());
            let path = s("path");
            if let Some(d) = std::path::Path::new(&path).parent().filter(|d| !d.as_os_str().is_empty()) {
                std::fs::create_dir_all(d).map_err(|e| e.to_string())?;
            }
            std::fs::write(&path, crate::settings::py_json_file(&v)).map_err(|e| e.to_string())?;
            Ok(Value::Null)
        }
        other => Err(format!("unknown queue_file op {other}")),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn matches_python() {
        let fx: Value = serde_json::from_str(include_str!("../../tests/fixtures/queue_file.json")).unwrap();
        let d = std::env::temp_dir().join(format!("pawchive_qfile_{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&d);
        std::fs::create_dir_all(&d).unwrap();
        let base = normpath(&std::fs::canonicalize(&d).unwrap().to_string_lossy().replace(r"\\?\", ""));
        let fix = |v: &Value| -> Value { serde_json::from_str(&v.to_string().replace("<B>", &base.replace('\\', "\\\\"))).unwrap() };
        for sub in ["dl\\Alice [patreon]\\post", "wl1\\Bob", "wl2"] {
            std::fs::create_dir_all(std::path::Path::new(&base).join(sub)).unwrap();
        }
        for (f, n) in fx["files"].as_object().unwrap() {
            std::fs::write(std::path::Path::new(&base).join(f), vec![b'x'; n.as_u64().unwrap() as usize]).unwrap();
        }
        let dl = fix(&fx["download_dir"]).as_str().unwrap().to_string();
        let roots = roots_of(&dl, &[format!("{base}\\wl1"), format!("{base}\\wl2")]);
        for r in fx["reads"].as_array().unwrap() {
            let name = r["name"].as_str().unwrap();
            let path = format!("{base}\\{}.json", name.replace(' ', "_"));
            let content = fix(&r["content"]);
            std::fs::write(&path, match &content { Value::String(t) => t.clone(), v => v.to_string() }).unwrap();
            let got = read(&path, &dl, &roots);
            if !r["ok"].as_bool().unwrap() {
                assert!(got.is_err(), "{name} should be refused");
                continue;
            }
            let got: Vec<Value> = got.unwrap().into_iter().map(|t| {
                let mut o = Map::new();
                for k in ["url", "target_path", "status", "downloaded_bytes", "file_size", "creator_name"] {
                    o.insert(k.into(), t.get(k).cloned().unwrap_or(match k {
                        "status" => json!("pending"),
                        "downloaded_bytes" | "file_size" => json!(0),
                        _ => json!(""),
                    }));
                }
                o.insert("progress_pct".into(), t.get("progress_pct").cloned().unwrap_or(json!(0)));
                Value::Object(o)
            }).collect();
            assert_eq!(Value::Array(got), fix(&r["tasks"]), "{name}");
        }
        for s in fx["snapshots"].as_array().unwrap() {
            let settings = json!({"download_dir": dl, "threads": 4, "user_agent": "UA", "subfolder_per_post": true, "date_prefix": false, "file_index_prefix": true});
            let got = snapshot(s["tasks"].as_array().unwrap(), s["groups"].as_array().unwrap(), "2.0.4", "2026-11-15 10:00:00", settings.as_object().unwrap());
            assert_eq!(got, fix(&s["snapshot"]));
        }
        let _ = std::fs::remove_dir_all(&d);
    }
}
