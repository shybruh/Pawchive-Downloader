//! The bridge's simple settings, kept here: pages, characters, dates, sizes, file type and the
//! file-handling switches, file names, the delay between files, what happens on completion, the
//! Telegram notices. Each is served as an `appBridge` property the window reads and sets; the saved
//! ones go to settings.json (settings.rs) at once; the app is told every new value
//! ("setting_changed"), its own copy reading them for its downloads. Their start values follow the
//! bridge's (bool(saved), str(saved)…), and setting one behaves as the bridge's setter did (pages at
//! least 1, the delay rounded to two places, Python's equality). A port of those setters, checked
//! against them by tools/golden_window_settings.py.

use crate::host::native::Events;
use serde_json::{json, Map, Value};
use std::sync::{Mutex, OnceLock};

#[derive(Clone, Copy, PartialEq)]
pub enum Kind {
    Int,
    Str,
    Bool,
    Float,
}

/// (property, kind, saved as, start value when not saved / not in the file)
pub const DEFS: &[(&str, Kind, Option<&str>, &str)] = &[
    ("pageStart", Kind::Int, None, "1"),
    ("pageEnd", Kind::Int, None, "999999"),
    ("filterCharacters", Kind::Str, None, "\"\""),
    ("dateAfter", Kind::Str, None, "\"\""),
    ("dateBefore", Kind::Str, None, "\"\""),
    ("minFileSize", Kind::Str, Some("min_file_size"), "\"\""),
    ("maxFileSize", Kind::Str, Some("max_file_size"), "\"\""),
    ("filterType", Kind::Str, None, "\"all\""),
    ("skipArchives", Kind::Bool, None, "false"),
    ("downloadThumbnailsOnly", Kind::Bool, Some("download_thumbnails_only"), "false"),
    ("fallbackToThumbnails", Kind::Bool, Some("fallback_to_thumbnails"), "false"),
    ("redownloadSmallFiles", Kind::Bool, Some("redownload_small_files"), "false"),
    ("skipPostCovers", Kind::Bool, Some("skip_post_covers"), "false"),
    ("datePrefix", Kind::Bool, Some("date_prefix"), "true"),
    ("fileIndexPrefix", Kind::Bool, Some("file_index_prefix"), "false"),
    ("autoDeleteFailed", Kind::Bool, Some("auto_delete_failed"), "false"),
    ("filenameStyle", Kind::Str, Some("filename_style"), "\"post_title\""),
    ("filenameTemplate", Kind::Str, Some("filename_template"), "\"{title} - {orig_name}\""),
    ("downloadDelay", Kind::Float, Some("download_delay"), "2.0"),
    ("savePostMetadata", Kind::Bool, Some("save_post_metadata"), "true"),
    ("downloadEmbeds", Kind::Bool, Some("download_embeds"), "true"),
    ("openFolderOnComplete", Kind::Bool, Some("open_folder_on_complete"), "false"),
    ("playCompletionSound", Kind::Bool, Some("play_completion_sound"), "false"),
    ("telegramSafetyAcknowledged", Kind::Bool, Some("telegram_safety_acknowledged"), "false"),
    ("telegramLiabilityAcknowledged", Kind::Bool, Some("telegram_liability_acknowledged"), "false"),
];

fn def(prop: &str) -> Option<&'static (&'static str, Kind, Option<&'static str>, &'static str)> {
    DEFS.iter().find(|d| d.0 == prop)
}

/// The settings.json keys kept here (the app's whole-file saves leave them as they are here)
pub fn saved_keys() -> impl Iterator<Item = (&'static str, &'static str)> {
    DEFS.iter().filter_map(|d| d.2.map(|k| (d.0, k)))
}

// ── Python's ways with values ──────────────────────────────────────────────────────────────────

/// str(v)
pub fn py_str(v: &Value) -> String {
    match v {
        Value::Null => "None".into(),
        Value::Bool(b) => if *b { "True" } else { "False" }.into(),
        Value::String(s) => s.clone(),
        Value::Number(n) => match n.as_i64() {
            Some(i) => i.to_string(),
            None => crate::settings::py_float(n.as_f64().unwrap_or(0.0)),
        },
        Value::Array(a) => format!("[{}]", a.iter().map(py_repr).collect::<Vec<_>>().join(", ")),
        Value::Object(o) => format!("{{{}}}", o.iter().map(|(k, x)| format!("'{k}': {}", py_repr(x))).collect::<Vec<_>>().join(", ")),
    }
}

fn py_repr(v: &Value) -> String {
    match v {
        Value::String(s) => format!("'{s}'"),
        o => py_str(o),
    }
}

/// bool(v)
pub fn py_bool(v: &Value) -> bool {
    match v {
        Value::Null => false,
        Value::Bool(b) => *b,
        Value::Number(n) => n.as_f64().unwrap_or(0.0) != 0.0,
        Value::String(s) => !s.is_empty(),
        Value::Array(a) => !a.is_empty(),
        Value::Object(o) => !o.is_empty(),
    }
}

/// float(v); None where Python raises
pub fn py_float_of(v: &Value) -> Option<f64> {
    match v {
        Value::Bool(b) => Some(*b as i64 as f64),
        Value::Number(n) => n.as_f64(),
        Value::String(s) => s.trim().parse::<f64>().ok(),
        _ => None,
    }
}

fn num(v: &Value) -> Option<f64> {
    match v {
        Value::Bool(b) => Some(*b as i64 as f64),
        Value::Number(n) => n.as_f64(),
        _ => None,
    }
}

/// a == b as Python compares them (True == 1 == 1.0)
pub fn py_eq(a: &Value, b: &Value) -> bool {
    match (num(a), num(b)) {
        (Some(x), Some(y)) => x == y,
        _ => a == b,
    }
}

/// round(x, 2): the nearest, ties to even, on the float's exact value
pub fn py_round2(x: f64) -> f64 {
    // (the exact decimal expansion decides: "{:.2}" rounds the exact binary value half to even)
    format!("{x:.2}").parse().unwrap_or(x)
}

/// What a setting holds after it's set to `v` (the bridge's setter), or None when unchanged
pub fn apply(kind: Kind, prop: &str, current: &Value, v: &Value) -> Option<Value> {
    let v = match (kind, prop) {
        (Kind::Float, _) => json!(py_round2(py_float_of(v)?)),
        (_, "autoDeleteFailed") => json!(py_bool(v)),
        _ => v.clone(),
    };
    if py_eq(current, &v) {
        return None;
    }
    if kind == Kind::Int {
        // max(1, val), the value kept as it came
        if num(&v).is_some_and(|x| x < 1.0) {
            return Some(json!(1));
        }
    }
    Some(v)
}

/// The start value, from the saved settings as the bridge reads them
pub fn start_value(kind: Kind, prop: &str, saved: Option<&Value>, default: &str) -> Value {
    let d: Value = serde_json::from_str(default).unwrap_or(Value::Null);
    let Some(v) = saved else { return d };
    match (kind, prop) {
        (_, "datePrefix" | "filenameStyle" | "filenameTemplate") => v.clone(), // (taken as saved)
        (Kind::Bool, _) => json!(py_bool(v)),
        (Kind::Str, _) => json!(py_str(v)),
        (Kind::Float, _) => py_float_of(v).map(|f| json!(f)).unwrap_or(d),
        _ => v.clone(),
    }
}

// ── The app's ───────────────────────────────────────────────────────────────────────────────────

fn values() -> &'static Mutex<Option<Map<String, Value>>> {
    static V: OnceLock<Mutex<Option<Map<String, Value>>>> = OnceLock::new();
    V.get_or_init(Default::default)
}

fn events() -> &'static OnceLock<Events> {
    static E: OnceLock<Events> = OnceLock::new();
    &E
}

pub fn set_events(e: Events) {
    let _ = events().set(e);
}

/// From the settings as loaded (settings.rs): served from now on
pub fn init(saved: &Map<String, Value>) {
    let m: Map<String, Value> = DEFS.iter()
        .map(|(p, k, key, d)| (p.to_string(), start_value(*k, p, key.and_then(|key| saved.get(key)), d)))
        .collect();
    *values().lock().unwrap() = Some(m);
    if let Some(e) = events().get() {
        e.props("appBridge", Value::Object(values().lock().unwrap().clone().unwrap_or_default()));
    }
}

/// Served here (once the settings were loaded here; before that the app answers)
pub fn ready() -> bool {
    values().lock().unwrap().is_some()
}

pub fn get(prop: &str) -> Option<Value> {
    values().lock().unwrap().as_ref()?.get(prop).cloned()
}

/// The window sets one: kept, saved, the window and the app told
pub fn set(prop: &str, v: &Value) -> Result<Value, String> {
    let (_, kind, key, _) = def(prop).ok_or_else(|| format!("{prop} isn't one of these settings"))?;
    let new = {
        let mut g = values().lock().unwrap();
        let m = g.as_mut().ok_or("the settings aren't loaded yet")?;
        let cur = m.get(prop).cloned().unwrap_or(Value::Null);
        match apply(*kind, prop, &cur, v) {
            None => return Ok(Value::Null),
            Some(n) => {
                m.insert(prop.to_string(), n.clone());
                n
            }
        }
    };
    if let Some(k) = key {
        crate::settings::set_key(k, new.clone());
    }
    if let Some(e) = events().get() {
        e.props("appBridge", json!({ *prop: new }));
    }
    crate::downloader::service::note_app("setting_changed", json!([prop, new]));
    Ok(Value::Null)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn matches_python() {
        let fx: Value = serde_json::from_str(include_str!("../../tests/fixtures/window_settings.json")).unwrap();
        for (prop, s) in fx["settings"].as_object().unwrap() {
            let (_, kind, key, _) = def(prop).unwrap_or_else(|| panic!("{prop}"));
            let mut cur = s["start"].clone();
            for st in s["steps"].as_array().unwrap() {
                let got = apply(*kind, prop, &cur, &st["set"]);
                assert_eq!(got.is_some(), st["announced"].as_bool().unwrap(), "{prop} set {}", st["set"]);
                // (the saved ones are saved whenever they change; the session ones never)
                assert_eq!(got.is_some() && key.is_some(), st["saved"].as_bool().unwrap(), "{prop} saved after {}", st["set"]);
                if let Some(n) = got {
                    cur = n;
                }
                // (Python keeps 3 as 3.0 for the delay: compared as numbers there)
                assert!(cur == st["holds"] || (num(&cur).is_some() && num(&cur) == num(&st["holds"]) && cur.is_number() == st["holds"].is_number() && cur.is_boolean() == st["holds"].is_boolean()),
                        "{prop} set {}: holds {cur}, Python {}", st["set"], st["holds"]);
            }
        }
        for c in fx["conversions"].as_array().unwrap() {
            let v = &c["value"];
            assert_eq!(py_str(v), c["str"].as_str().unwrap(), "str({v})");
            assert_eq!(py_bool(v), c["bool"].as_bool().unwrap(), "bool({v})");
            assert_eq!(py_float_of(v), c["float"].as_f64(), "float({v})");
        }
    }
}
