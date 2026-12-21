//! App folders, embedded game data and file validators.

use serde_json::Value;
use std::collections::HashSet;
use std::io::Read;
use std::path::{Path, PathBuf};

pub const DATA_DIR_NAME: &str = "game_data";

mod embedded {
    include!(concat!(env!("OUT_DIR"), "/embedded.rs"));
}

/// Decompressed copy of a file built into the executable, if any.
pub fn embedded_file(name: &str) -> Option<Vec<u8>> {
    let (_, packed) = embedded::EMBEDDED.iter().find(|(n, _)| *n == name)?;
    let mut out = Vec::new();
    flate2::read::DeflateDecoder::new(*packed).read_to_end(&mut out).ok()?;
    Some(out)
}

pub fn app_directory() -> PathBuf {
    std::env::current_exe()
        .ok()
        .and_then(|p| p.parent().map(Path::to_path_buf))
        .unwrap_or_else(|| PathBuf::from("."))
}

pub fn home_dir() -> PathBuf {
    std::env::var_os(if cfg!(windows) { "USERPROFILE" } else { "HOME" })
        .map(PathBuf::from)
        .unwrap_or_else(|| PathBuf::from("."))
}

/// `<app>/game_data`, `<cwd>/game_data`, then the app folder and cwd themselves.
pub fn data_search_roots() -> Vec<PathBuf> {
    let app = app_directory();
    let cwd = std::env::current_dir().unwrap_or_else(|_| PathBuf::from("."));
    let mut out: Vec<PathBuf> = Vec::new();
    for p in [app.join(DATA_DIR_NAME), cwd.join(DATA_DIR_NAME), app, cwd] {
        if !out.contains(&p) {
            out.push(p);
        }
    }
    out
}

/// Every candidate of `name`: files on disk first, then the built-in copy.
pub fn data_file_candidates(name: &str) -> Vec<(Vec<u8>, String)> {
    let mut out = Vec::new();
    for root in data_search_roots() {
        let p = root.join(name);
        if p.is_file()
            && let Ok(b) = std::fs::read(&p)
        {
            out.push((b, p.display().to_string()));
        }
    }
    if let Some(b) = embedded_file(name) {
        out.push((b, format!("{name} (built in)")));
    }
    out
}

/// semantic.json documents whose thresholds can be reused for extracted game vectors.
pub fn cached_semantic_documents() -> Vec<(PathBuf, Value)> {
    data_file_candidates("semantic.json")
        .into_iter()
        .filter_map(|(b, label)| Some((PathBuf::from(label), serde_json::from_slice(&b).ok()?)))
        .collect()
}

pub fn blacklist_path() -> PathBuf {
    for root in data_search_roots() {
        let c = root.join("blacklist.txt");
        if c.is_file() {
            return c;
        }
    }
    app_directory().join(DATA_DIR_NAME).join("blacklist.txt")
}

pub fn parse_word_list(contents: &str) -> HashSet<String> {
    contents.lines().map(|l| l.trim().to_lowercase()).filter(|l| !l.is_empty()).collect()
}

/// Number of units in a units JSON; errors when it holds no words (or no cursed towers).
pub fn validate_units_json(data: &Value, require_cursed: bool) -> Result<usize, String> {
    let raw = match data {
        Value::Object(o) => o.get("units"),
        other => Some(other),
    };
    let Some(Value::Array(units)) = raw else { return Err("JSON must contain a list of units.".into()) };
    let mut count = 0;
    let mut has_cursed = false;
    for u in units {
        let Value::Object(u) = u else { continue };
        let word = match u.get("word") {
            Some(Value::String(s)) => s.clone(),
            None | Some(Value::Null) => String::new(),
            Some(other) => other.to_string(),
        };
        if word.trim().is_empty() {
            continue;
        }
        count += 1;
        if require_cursed && u.get("isCursed").is_some_and(|v| v.as_bool().unwrap_or(!v.is_null())) {
            has_cursed = true;
        }
    }
    if count == 0 {
        return Err("No word records were found.".into());
    }
    if require_cursed && !has_cursed {
        return Err("No cursed towers were found.".into());
    }
    Ok(count)
}
