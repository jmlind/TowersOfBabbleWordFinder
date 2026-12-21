//! App folders, user_data.json persistence, embedded game data and file validators.

use crate::config::{normalize_dictionary_url, DEFAULT_DICTIONARY_URL};
use serde_json::{json, Map, Value};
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

fn dir_is_writable(dir: &Path) -> bool {
    let probe = dir.join(format!(".write_test_{}", std::process::id()));
    match std::fs::File::create(&probe) {
        Ok(_) => {
            let _ = std::fs::remove_file(&probe);
            true
        }
        Err(_) => false,
    }
}

pub fn user_data_path() -> PathBuf {
    let app = app_directory();
    if dir_is_writable(&app) { app.join("user_data.json") } else { home_dir().join("user_data.json") }
}

pub fn legacy_favorites_path() -> PathBuf {
    let c = app_directory().join("favorites.txt");
    if c.is_file() { c } else { home_dir().join("favorites.txt") }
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

fn sorted_words(raw: &[Value]) -> Vec<String> {
    let set: HashSet<String> = raw
        .iter()
        .filter_map(Value::as_str)
        .map(|w| w.trim().to_lowercase())
        .filter(|w| !w.is_empty())
        .collect();
    let mut v: Vec<String> = set.into_iter().collect();
    v.sort();
    v
}

pub fn default_user_data() -> Map<String, Value> {
    let v = json!({
        "version": 1,
        "favorites": [],
        "used_words": [],
        "dictionary_url": DEFAULT_DICTIONARY_URL,
        "game_folder": "",
    });
    v.as_object().cloned().unwrap()
}

pub fn normalize_user_data(data: Value) -> Result<Map<String, Value>, String> {
    let Value::Object(mut obj) = data else { return Err("User data must be a JSON object.".into()) };
    let Some(favorites) = obj.get("favorites") else {
        return Err("User data must include a 'favorites' list.".into());
    };
    let Value::Array(favs) = favorites else { return Err("'favorites' must be a list of words.".into()) };
    if favs.iter().any(|w| !w.is_string()) {
        return Err("'favorites' must be a list of words.".into());
    }
    let favs = sorted_words(favs);
    let used = match obj.get("used_words") {
        None => Vec::new(),
        Some(Value::Array(u)) if u.iter().all(Value::is_string) => sorted_words(u),
        Some(_) => return Err("'used_words' must be a list of words.".into()),
    };
    if !obj.contains_key("version") {
        obj.insert("version".into(), json!(1));
    }
    obj.insert("favorites".into(), json!(favs));
    obj.insert("used_words".into(), json!(used));
    let url = obj.get("dictionary_url").map(|v| v.as_str().map(str::to_string));
    let url = match url {
        None => DEFAULT_DICTIONARY_URL.to_string(),
        Some(s) => normalize_dictionary_url(s.as_deref()),
    };
    obj.insert("dictionary_url".into(), json!(url));
    let folder = match obj.get("game_folder") {
        Some(Value::String(s)) => crate::extractor::clean_folder_path(s),
        _ => String::new(),
    };
    obj.insert("game_folder".into(), json!(folder));
    Ok(obj)
}

pub fn load_user_data(path: &Path) -> Result<Map<String, Value>, String> {
    let bytes = std::fs::read(path).map_err(|e| e.to_string())?;
    let text = String::from_utf8(bytes).map_err(|e| e.to_string())?;
    let v: Value = serde_json::from_str(&text).map_err(|e| e.to_string())?;
    normalize_user_data(v)
}

pub fn save_user_data(path: &Path, data: &Map<String, Value>) -> Result<u64, String> {
    let mut text = serde_json::to_string_pretty(data).map_err(|e| e.to_string())?;
    text.push('\n');
    std::fs::write(path, text.as_bytes()).map_err(|e| e.to_string())?;
    Ok(text.len() as u64)
}

pub fn read_saved_game_folder() -> String {
    let p = user_data_path();
    if !p.is_file() {
        return String::new();
    }
    load_user_data(&p)
        .ok()
        .and_then(|d| d.get("game_folder").and_then(Value::as_str).map(str::to_string))
        .unwrap_or_default()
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
