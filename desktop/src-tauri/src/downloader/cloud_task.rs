//! A cloud link (MEGA, Google Drive, Dropbox, GoFile) as a row of the engine's queue: its folder
//! (creator / post folders as for files; none when the filters leave its post out), its download
//! with the row's progress, speed and error, pausing and stopping with the queue. A port of
//! bridge/app_bridge.py _cloud_target_dir and _run_cloud_tasks (the folder checked against it by
//! tools/golden_cloud_target.py); the downloads themselves are cloud.rs and gdrive.rs.
//!
//! The row's details travel with the task ("cloud": title, platform, creator, service, tags,
//! post_id, content, base_dir, include_service). With PAWCHIVE_PYTHON_CLOUD=1 the app runs cloud
//! links itself, as before.

use super::fetch::{Cell, Ctl, Hooks};
use super::filters::{should_keep_post, Options};
use super::naming::{clean_filesystem_text, pick_creator_folder};
use super::py::{basename, join};
use serde_json::{json, Value};
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::{Duration, Instant};

/// The engine runs the queue's cloud links (else the app does, as before)
pub fn engine_runs_cloud() -> bool {
    std::env::var("PAWCHIVE_PYTHON_CLOUD").ok().as_deref() != Some("1")
}

/// The host of a cloud link the downloaders know: "mega", "gdrive", "dropbox", "gofile"
/// (core/cloud_links.py cloud_platform)
pub fn platform_of(url: &str) -> Option<&'static str> {
    let u = url.to_lowercase();
    if u.contains("mega.nz") || u.contains("mega.co.nz") || u.contains("mega.io") {
        Some("mega")
    } else if u.contains("drive.google.com") || u.contains("docs.google.com") || u.contains("drive.usercontent.google.com") {
        Some("gdrive")
    } else if u.contains("dropbox.com") {
        Some("dropbox")
    } else if u.contains("gofile.io") {
        Some("gofile")
    } else {
        None
    }
}

fn s(v: &Value, k: &str) -> String {
    match v.get(k) {
        Some(Value::String(x)) => x.clone(),
        None | Some(Value::Null) => String::new(),
        Some(o) => o.to_string(),
    }
}

fn log(level: &str, msg: &str, category: &str, details: &str) {
    super::service::log_app(level, msg, category, details);
}

/// The folder a cloud link downloads into, made; None when the filters leave its post out
pub fn target_dir(item: &Value, o: &Options, download_dir: &str) -> Option<String> {
    let base = { let b = s(item, "base_dir"); if b.is_empty() { download_dir.to_string() } else { b } };
    let title = if item.get("title").is_some() { s(item, "title") } else { "Cloud File".into() };
    let (creator, service, post_id, content) = (s(item, "creator"), s(item, "service"), s(item, "post_id"), s(item, "content"));
    let tags = item.get("tags").cloned().unwrap_or(json!([]));
    let include_service = item.get("include_service").and_then(Value::as_bool).unwrap_or(true);
    let skip_scope = o.str("skip_scope");
    if !o.str("characters").is_empty() || (!o.str("skip_words").is_empty() && (skip_scope == "posts" || skip_scope == "both")) {
        let (keep, reason) = should_keep_post(&json!({"title": title, "tags": tags, "id": post_id, "content": content}), o);
        if !keep {
            log("info", &format!("☁️ Skipping cloud link for '{title}': {reason}"), "filter", "");
            return None;
        }
    }
    let mut parts: Vec<String> = vec![base];
    let creator_clean = if creator.is_empty() { String::new() } else { clean_filesystem_text(&creator, 80, "") };
    if !creator_clean.is_empty() {
        if service.is_empty() {
            parts.push(creator_clean);
        } else {
            let here = join(&parts.iter().map(String::as_str).collect::<Vec<_>>());
            let f = pick_creator_folder(std::path::Path::new(&here), &creator_clean, &service, include_service);
            parts.push(basename(&f.to_string_lossy()).to_string());
        }
    }
    if o.flag("subfolder_per_post") && !title.is_empty() && title != "Cloud File" && title != "Untitled" {
        parts.push(clean_filesystem_text(&title, 100, "Untitled"));
    }
    let target = join(&parts.iter().map(String::as_str).collect::<Vec<_>>());
    let _ = std::fs::create_dir_all(&target);
    Some(target)
}

/// Downloads a cloud row of the queue: (ok, message), the row's status, progress and error kept up
/// to date. `token`: GoFile Premium's API token ("" without one)
pub fn fetch(c: &Cell, o: &Options, ctl: &Ctl, hooks: &dyn Hooks, download_dir: &str, token: &str) -> (bool, String) {
    let task = c.lock().unwrap().task.clone();
    let item = if task.cloud.is_object() { task.cloud.clone() } else { json!({"title": task.post_title, "post_id": task.post_id}) };
    let url = task.url.clone();
    let platform = { let p = s(&item, "platform"); if p.is_empty() { platform_of(&url).unwrap_or("other").to_string() } else { p } };
    let Some(target) = target_dir(&item, o, download_dir) else {
        let mut it = c.lock().unwrap();
        it.st.status = "skipped".into();
        it.st.error_msg = "Skipped by your filters".into();
        it.st.progress_pct = 100;
        drop(it);
        hooks.changed(c);
        return (true, "Skipped by your filters".into());
    };
    log("info", &format!("☁️ [{}] Starting -> {target}: {url}", platform.to_uppercase()), "downloader", "");
    {
        let mut it = c.lock().unwrap();
        it.st.downloaded_bytes = 0;
        it.task.file_size = 0;
        it.st.status = "downloading".into();
    }
    hooks.changed(c);

    // Stopping: the queue's Stop, or this row cancelled; pausing: the queue's pause (watched while
    // the download runs, below)
    let stop = AtomicBool::new(false);
    let running = AtomicBool::new(true);

    let problem = std::sync::Mutex::new(String::new());
    let cloud_log = |text: &str| {
        if let Some((_, rest)) = text.split_once('❌') {
            *problem.lock().unwrap() = rest.trim().to_string(); // (shown on the queue row)
            log("error", text, "cloud", &format!("link: {url}"));
        } else if text.contains('⚠') {
            log("warning", text, "cloud", &format!("link: {url}"));
        } else {
            log("info", text, "cloud", "");
        }
    };
    struct Last {
        shown: Instant,
        bytes: u64,
        at: Instant,
        counted: u64,
    }
    let last = std::sync::Mutex::new(Last { shown: Instant::now() - Duration::from_secs(1), bytes: 0, at: Instant::now(), counted: 0 });
    let progress = |fname: &str, done: u64, total: u64, idx: usize, count: usize| {
        let now = Instant::now();
        let mut l = last.lock().unwrap();
        let mut it = c.lock().unwrap();
        if !fname.is_empty() {
            it.task.target_path = join(&[&target, fname]);
        }
        it.st.downloaded_bytes = done;
        it.task.file_size = total as i64;
        let frac = if count > 0 { ((idx.max(1) - 1) as f64 + if total > 0 { done as f64 / total as f64 } else { 0.0 }) / count as f64 } else { 0.0 };
        it.st.progress_pct = (frac * 100.0).clamp(0.0, 100.0) as u32;
        // (the run's byte count, for its speed and the footer)
        if done >= l.counted {
            ctl.bytes.fetch_add(done - l.counted, Ordering::Relaxed);
        }
        l.counted = done;
        let dt = now.duration_since(l.at).as_secs_f64();
        if dt >= 0.5 {
            let bps = done.saturating_sub(l.bytes) as f64 / dt;
            it.st.speed_str = if bps >= 1048576.0 { format!("{:.1} MB/s", bps / 1048576.0) } else { format!("{:.0} KB/s", bps / 1024.0) };
            l.bytes = done;
            l.at = now;
        }
        let show = now.duration_since(l.shown) >= Duration::from_millis(250); // (a few updates a second)
        if show {
            l.shown = now;
        }
        drop(it);
        drop(l);
        if show {
            hooks.changed(c);
        }
    };
    let limit = hooks.limit_bps();
    crate::transfer::limiter::set(limit);
    let net = super::cloud::Net::new();
    let job = super::cloud::Job {
        web: &net,
        log: &cloud_log,
        progress: &progress,
        cancel: &stop,
        skip_words: o.str("skip_words"),
        options: Some(o.clone()),
        workers: 4,
    };
    let dir = std::path::PathBuf::from(&target);
    let ok = std::thread::scope(|sc| {
        sc.spawn(|| {
            while running.load(Ordering::Relaxed) {
                let row_cancelled = c.lock().map(|it| it.st.status == "cancelled").unwrap_or(false);
                if ctl.cancelled() || row_cancelled {
                    stop.store(true, Ordering::Relaxed);
                }
                super::cloud::PAUSED.store(ctl.paused(), Ordering::Relaxed);
                std::thread::sleep(Duration::from_millis(200));
            }
        });
        let ok = match platform.as_str() {
            "mega" => super::cloud::mega(&job, &url, &dir),
            "gdrive" => super::gdrive::gdrive(&job, &url, &dir),
            "dropbox" => super::cloud::dropbox(&job, &url, &dir),
            "gofile" => super::cloud::gofile(&job, &url, &dir, token),
            other => {
                log("warning", &format!("'{other}' links can't be downloaded directly: {url}"), "downloader", "");
                false
            }
        };
        running.store(false, Ordering::Relaxed);
        ok
    });
    let cancelled = stop.load(Ordering::Relaxed);
    super::cloud::PAUSED.store(false, Ordering::Relaxed);
    if ok {
        let mut it = c.lock().unwrap();
        it.st.progress_pct = 100;
        it.st.error_msg.clear();
        return (true, "Success".into());
    }
    if cancelled {
        return (false, "Cancelled".into());
    }
    log("warning", &format!("☁️ [{}] didn't finish: {url}", platform.to_uppercase()), "cloud", "");
    let p = problem.lock().unwrap().clone();
    (false, if p.is_empty() { "The download didn't finish (details in the Activity log)".into() } else { p })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn folders_match_python() {
        let fx: Value = serde_json::from_str(include_str!("../../tests/fixtures/cloud_target.json")).unwrap();
        let d = std::env::temp_dir().join(format!("pawchive_cloudt_{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&d);
        std::fs::create_dir_all(&d).unwrap();
        let base = super::super::py::normpath(&std::fs::canonicalize(&d).unwrap().to_string_lossy().replace(r"\\?\", ""));
        let fix = |v: &Value| -> Value { serde_json::from_str(&v.to_string().replace("<B>", &base.replace('\\', "\\\\"))).unwrap() };
        let dl = fix(&fx["download_dir"]).as_str().unwrap().to_string();
        for sub in ["Alice [patreon]", "carol", "Dave [fantia]"] {
            std::fs::create_dir_all(std::path::Path::new(&dl).join(sub)).unwrap();
        }
        // (in order: a folder one case makes is there for the next, as in Python)
        for c in fx["cases"].as_array().unwrap() {
            let mut item = fix(&c["cloud_item"]);
            item["include_service"] = c["include_service"].clone();
            let o = Options::from_dict(&c["options"]);
            let got = target_dir(&item, &o, &dl);
            assert_eq!(json!(got), fix(&c["folder"]), "{} {} include={}", c["options_name"], c["url"], c["include_service"]);
        }
        let _ = std::fs::remove_dir_all(&d);
    }
}
