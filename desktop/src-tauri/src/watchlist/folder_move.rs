//! Moving a creator's downloaded files to another folder ("Change download folder" in the Watchlist).
//!
//! Everything in the old folder goes into the new one, keeping sub-folders. Folders that exist on
//! both sides are merged; a file that's already there with the same size is a duplicate (the old copy
//! is removed); a different file with the same name is kept as "name (2).ext". Nothing is
//! overwritten. The old folder is removed only when it ends up empty. Which of a creator's folders
//! may move: never the download folder itself, nor a folder holding the new one or inside it.
//! A port of core/folder_mover.py and bridge/app_bridge.py _folders_to_move, checked against them by
//! tools/golden_folder_move.py.

use crate::bridge::gallery::move_path;
use crate::downloader::py::{join, normcase, normpath, relpath, splitext};
use serde_json::{json, Value};
use std::fs;
use std::sync::atomic::{AtomicBool, Ordering};

#[derive(Default, Debug)]
pub struct MoveResult {
    pub moved: usize,
    pub duplicates: usize,
    pub renamed: usize,
    pub errors: Vec<String>,
}

fn is_dir(p: &str) -> bool {
    fs::metadata(p).map(|m| m.is_dir()).unwrap_or(false)
}

fn is_link(p: &str) -> bool {
    fs::symlink_metadata(p).map(|m| m.file_type().is_symlink()).unwrap_or(false)
}

fn exists(p: &str) -> bool {
    fs::metadata(p).is_ok()
}

/// The files of a folder and its sub-folders (os.walk: linked folders not entered)
fn walk_files(folder: &str, out: &mut Vec<String>) {
    let Ok(rd) = fs::read_dir(folder) else { return };
    let mut dirs = Vec::new();
    for e in rd.flatten() {
        let p = join(&[folder, &e.file_name().to_string_lossy()]);
        let ft = e.file_type();
        if ft.as_ref().is_ok_and(|t| t.is_dir()) {
            dirs.push(p);
        } else if ft.as_ref().is_ok_and(|t| t.is_symlink()) && is_dir(&p) {
            // (os.walk lists a linked folder among the folders and doesn't enter it)
        } else {
            out.push(p);
        }
    }
    for d in dirs {
        walk_files(&d, out);
    }
}

/// (files, bytes) in a folder and its sub-folders
pub fn count_files(folder: &str) -> (usize, u64) {
    let mut files = Vec::new();
    walk_files(folder, &mut files);
    let size = files.iter().map(|f| fs::metadata(f).map(|m| m.len()).unwrap_or(0)).sum();
    (files.len(), size)
}

fn free_name(path: &str) -> String {
    let (stem, ext) = splitext(path);
    let mut n = 2;
    while exists(&format!("{stem} ({n}){ext}")) {
        n += 1;
    }
    format!("{stem} ({n}){ext}")
}

fn remove_if_empty(folder: &str) {
    if is_dir(folder) && fs::read_dir(folder).map(|mut r| r.next().is_none()).unwrap_or(false) {
        let _ = fs::remove_dir(folder);
    }
}

/// Moves everything inside `src` into `dst` (see the module notes); `on_file(old, new)` for every
/// file that now lives somewhere else
pub fn move_folder_contents(src: &str, dst: &str, cancel: &AtomicBool, on_file: &mut dyn FnMut(&str, &str)) -> MoveResult {
    let mut r = MoveResult::default();
    let _ = fs::create_dir_all(dst);
    let mut names: Vec<String> = fs::read_dir(src).into_iter().flatten().flatten().map(|e| e.file_name().to_string_lossy().into_owned()).collect();
    names.sort();
    for name in names {
        if cancel.load(Ordering::Relaxed) {
            break;
        }
        let (s, mut d) = (join(&[src, &name]), join(&[dst, &name]));
        let step = (|| -> std::io::Result<()> {
            if is_dir(&s) && !is_link(&s) {
                if is_dir(&d) {
                    let sub = move_folder_contents(&s, &d, cancel, on_file);
                    r.moved += sub.moved;
                    r.duplicates += sub.duplicates;
                    r.renamed += sub.renamed;
                    r.errors.extend(sub.errors);
                    remove_if_empty(&s);
                    return Ok(());
                }
                if exists(&d) {
                    d = free_name(&d);
                    r.renamed += 1;
                }
                let mut files = Vec::new();
                walk_files(&s, &mut files);
                move_path(&s, &d)?;
                r.moved += files.len();
                for old in files {
                    let rel = relpath(&old, &s).unwrap_or_default();
                    on_file(&old, &join(&[&d, &rel]));
                }
                return Ok(());
            }
            if exists(&d) {
                let size = |p: &str| fs::metadata(p).map(|m| m.len()).ok();
                if fs::metadata(&d).is_ok_and(|m| m.is_file()) && size(&d) == size(&s) {
                    fs::remove_file(&s)?; // the same file is already there
                    r.duplicates += 1;
                    on_file(&s, &d);
                    return Ok(());
                }
                d = free_name(&d);
                r.renamed += 1;
            }
            move_path(&s, &d)?;
            r.moved += 1;
            on_file(&s, &d);
            Ok(())
        })();
        if let Err(e) = step {
            r.errors.push(format!("{name}: {e}"));
        }
    }
    remove_if_empty(src);
    r
}

/// A creator's current folders whose files could follow them to `new_dir`
pub fn folders_to_move(dirs: &[String], new_dir: &str, download_dir: &str) -> Vec<String> {
    let key = |p: &str| normcase(&normpath(p));
    let new_k = key(new_dir);
    let root = if download_dir.is_empty() { None } else { Some(key(download_dir)) };
    let (mut out, mut seen) = (Vec::new(), std::collections::HashSet::new());
    for d in dirs {
        if d.is_empty() || !is_dir(d) {
            continue;
        }
        let k = key(d);
        if seen.contains(&k) || k == new_k || root.as_ref() == Some(&k)
            || new_k.starts_with(&format!("{k}\\")) || k.starts_with(&format!("{new_k}\\")) {
            continue;
        }
        seen.insert(k);
        out.push(normpath(d));
    }
    out
}

/// Call "folder_move": {"dirs", "new_dir", "download_dir"} → the folders that can move, then moves
/// their files with progress {"done", "total"}: {"folders", "total", "moved", "duplicates",
/// "renamed", "errors", "stopped"}
pub fn call(id: u64, a: &Value) -> Result<Value, String> {
    let s = |k: &str| a[k].as_str().unwrap_or("").to_string();
    let dirs: Vec<String> = a["dirs"].as_array().into_iter().flatten().filter_map(|d| d.as_str().map(str::to_string)).collect();
    let new_dir = normpath(&s("new_dir"));
    let folders = folders_to_move(&dirs, &new_dir, &s("download_dir"));
    if a["pick_only"].as_bool().unwrap_or(false) {
        return Ok(json!({"folders": folders}));
    }
    let cancel = crate::downloader::service::cancel_flag(id);
    let total: usize = folders.iter().map(|d| count_files(d).0).sum();
    let mut done = 0usize;
    let mut last = std::time::Instant::now() - std::time::Duration::from_secs(1);
    let mut on_file = |_: &str, _: &str| {
        done += 1;
        if last.elapsed() > std::time::Duration::from_millis(200) {
            last = std::time::Instant::now();
            crate::downloader::service::progress_value(id, json!({"done": done, "total": total}));
        }
    };
    let mut all = MoveResult::default();
    for d in &folders {
        let r = move_folder_contents(d, &new_dir, &cancel, &mut on_file);
        all.moved += r.moved;
        all.duplicates += r.duplicates;
        all.renamed += r.renamed;
        all.errors.extend(r.errors);
        if cancel.load(Ordering::Relaxed) {
            break;
        }
    }
    Ok(json!({"folders": folders, "total": total, "moved": all.moved, "duplicates": all.duplicates, "renamed": all.renamed,
              "errors": all.errors, "stopped": cancel.load(Ordering::Relaxed)}))
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::Map;

    fn build(base: &str, tree: &Map<String, Value>) {
        for (rel, content) in tree {
            let p = join(&[base, &rel.replace('/', "\\")]);
            match content.as_str() {
                None => fs::create_dir_all(&p).unwrap(),
                Some(t) => {
                    fs::create_dir_all(crate::downloader::py::dirname(&p)).unwrap();
                    fs::write(&p, t).unwrap();
                }
            }
        }
    }

    fn tree_of(base: &str) -> Value {
        if !is_dir(base) {
            return Value::Null;
        }
        let mut out = std::collections::BTreeMap::new();
        fn walk(base: &str, dir: &str, out: &mut std::collections::BTreeMap<String, Value>) {
            let entries: Vec<_> = fs::read_dir(dir).unwrap().flatten().collect();
            if entries.is_empty() && dir != base {
                out.insert(format!("{}/", relpath(dir, base).unwrap().replace('\\', "/")), Value::Null);
            }
            for e in entries {
                let p = join(&[dir, &e.file_name().to_string_lossy()]);
                if e.file_type().unwrap().is_dir() {
                    walk(base, &p, out);
                } else {
                    out.insert(relpath(&p, base).unwrap().replace('\\', "/"), json!(fs::read_to_string(&p).unwrap()));
                }
            }
        }
        walk(base, base, &mut out);
        json!(out)
    }

    #[test]
    fn matches_python() {
        let fx: Value = serde_json::from_str(include_str!("../../tests/fixtures/folder_move.json")).unwrap();
        let d = std::env::temp_dir().join(format!("pawchive_fmove_{}", std::process::id()));
        let _ = fs::remove_dir_all(&d);
        fs::create_dir_all(&d).unwrap();
        let base = normpath(&fs::canonicalize(&d).unwrap().to_string_lossy().replace(r"\\?\", ""));
        let fix = |v: &Value| -> Value { serde_json::from_str(&v.to_string().replace("<B>", &base.replace('\\', "\\\\"))).unwrap() };
        let (old, new) = (join(&[&base, "old"]), join(&[&base, "new"]));
        build(&old, fx["old_tree"].as_object().unwrap());
        build(&new, fx["new_tree"].as_object().unwrap());
        let m = &fx["move"];
        let (n, size) = count_files(&old);
        assert_eq!(json!([n, size]), m["count_before"]);
        let mut moved: Vec<Value> = Vec::new();
        let r = move_folder_contents(&old, &new, &AtomicBool::new(false), &mut |a, b| moved.push(json!([a, b])));
        assert_eq!((r.moved, r.duplicates, r.renamed, r.errors.len()), (m["moved"].as_u64().unwrap() as usize,
                   m["duplicates"].as_u64().unwrap() as usize, m["renamed"].as_u64().unwrap() as usize, 0));
        moved.sort_by_key(|v| v.to_string());
        let mut want: Vec<Value> = fix(&m["files"]).as_array().unwrap().clone();
        want.sort_by_key(|v| v.to_string());
        assert_eq!(moved, want);
        assert_eq!(tree_of(&old), m["old_after"]);
        assert_eq!(tree_of(&new), m["new_after"]);

        for sub in ["dl\\A", "dl\\A\\inner", "other\\A", "elsewhere\\B", "newparent\\target"] {
            fs::create_dir_all(join(&[&base, sub])).unwrap();
        }
        let dl = fix(&fx["download_dir"]).as_str().unwrap().to_string();
        for c in fx["pick"].as_array().unwrap() {
            let c = fix(c);
            let dirs: Vec<String> = c["dirs"].as_array().unwrap().iter().map(|x| x.as_str().unwrap().to_string()).collect();
            assert_eq!(json!(folders_to_move(&dirs, c["new_dir"].as_str().unwrap(), &dl)), c["folders"], "{dirs:?}");
        }
        let _ = fs::remove_dir_all(&d);
    }
}
