//! Unit database: loading, blacklist, letter upgrades and the background autoload.

use crate::extractor;
use crate::semantic::SemanticIndex;
use crate::storage;
use crate::unit::{ActiveUpgrades, Kind, UnitRecord};
use crate::upgrades::UpgradeCatalog;
use serde_json::Value;
use std::collections::{HashMap, HashSet};
use std::sync::Arc;

#[derive(Default)]
pub struct Database {
    /// Every parsed record: base units first, then extra (cursed) units. Letter upgrades change them in place.
    pub all: Vec<UnitRecord>,
    base_count: usize,
    /// Indexes into `all` of the searchable units, in order.
    pub units: Vec<usize>,
    pub by_word: HashMap<String, usize>,
    pub revision: u64,
    pub max_len: usize,
    pub blacklist_path: std::path::PathBuf,
    pub blacklisted: HashSet<String>,
    pub blacklist_size: Option<u64>,
    pub blacklist_loaded: bool,
    blacklist_checked: bool,
    pub source_path: String,
    pub source_size: Option<u64>,
    pub extra_source_path: String,
    pub extra_size: Option<u64>,
    pub semantic: Option<Arc<SemanticIndex>>,
    pub semantic_path: String,
    pub semantic_size: Option<u64>,
    pub upgrades: Option<UpgradeCatalog>,
    pub upgrades_path: String,
    pub upgrades_size: Option<u64>,
    pub active_upgrades: ActiveUpgrades,
    pub linked_game_folder: String,
    pub last_synced_dictionary_words: Option<HashSet<String>>,
}

pub fn parse_records(data: &Value) -> Vec<UnitRecord> {
    let raw = match data {
        Value::Object(o) => o.get("units"),
        other => Some(other),
    };
    let Some(Value::Array(units)) = raw else { return Vec::new() };
    units.iter().filter_map(|u| u.as_object().filter(|o| o.contains_key("word")).and_then(UnitRecord::from_json)).collect()
}

fn units_list(data: &Value) -> Result<&Vec<Value>, String> {
    match data {
        Value::Object(o) => o.get("units"),
        other => Some(other),
    }
    .and_then(Value::as_array)
    .ok_or_else(|| "JSON must contain a list of units.".to_string())
}

impl Database {
    pub fn new() -> Database {
        Database { blacklist_path: storage::blacklist_path(), max_len: 15, ..Default::default() }
    }

    pub fn base_records(&self) -> &[UnitRecord] {
        &self.all[..self.base_count]
    }

    pub fn extra_records(&self) -> &[UnitRecord] {
        &self.all[self.base_count..]
    }

    pub fn has_cursed_extra(&self) -> bool {
        self.extra_records().iter().any(|r| r.is_cursed)
    }

    pub fn ensure_blacklist_loaded(&mut self) {
        if self.blacklist_checked {
            return;
        }
        self.blacklist_checked = true;
        if self.blacklist_path.is_file() {
            match std::fs::read(&self.blacklist_path).map_err(|e| e.to_string()).and_then(|b| {
                String::from_utf8(b).map_err(|e| e.to_string())
            }) {
                Ok(text) => {
                    self.blacklisted = storage::parse_word_list(&text);
                    self.blacklist_size = Some(text.len() as u64);
                    self.blacklist_loaded = true;
                }
                Err(e) => eprintln!("Could not load blacklist.txt: {e}"),
            }
        } else if let Some(b) = storage::embedded_file("blacklist.txt")
            && let Ok(text) = String::from_utf8(b)
        {
            self.blacklisted = storage::parse_word_list(&text);
            self.blacklist_size = Some(text.len() as u64);
            self.blacklist_loaded = true;
        }
    }

    fn set_records(&mut self, base: Option<Vec<UnitRecord>>, extra: Option<Vec<UnitRecord>>) {
        let old_base = self.base_count;
        let mut all = std::mem::take(&mut self.all);
        let old_extra = all.split_off(old_base);
        let base = base.unwrap_or(all);
        let extra = extra.unwrap_or(old_extra);
        self.base_count = base.len();
        self.all = base;
        self.all.extend(extra);
    }

    pub fn load_data(&mut self, data: &Value, label: &str, size: Option<u64>, refresh: bool) -> usize {
        self.ensure_blacklist_loaded();
        self.set_records(Some(parse_records(data)), None);
        self.source_path = label.to_string();
        self.source_size = size;
        if refresh {
            self.refresh_records();
            return self.units.len();
        }
        self.base_count
    }

    pub fn load_extra_data(&mut self, data: &Value, label: &str, size: Option<u64>, refresh: bool) -> usize {
        self.ensure_blacklist_loaded();
        self.set_records(None, Some(parse_records(data)));
        self.extra_source_path = label.to_string();
        self.extra_size = size;
        if !refresh {
            return self.all.len() - self.base_count;
        }
        self.refresh_records();
        self.units.iter().filter(|i| **i >= self.base_count).count()
    }

    pub fn clear_extra(&mut self) {
        self.set_records(None, Some(Vec::new()));
        self.extra_source_path.clear();
        self.extra_size = None;
    }

    pub fn load_blacklist_data(&mut self, contents: &str, size: Option<u64>, refresh: bool) -> usize {
        self.blacklist_checked = true;
        self.blacklisted = storage::parse_word_list(contents);
        self.blacklist_size = Some(size.unwrap_or(contents.len() as u64));
        self.blacklist_loaded = true;
        if refresh {
            self.refresh_records();
        }
        self.units.len()
    }

    pub fn load_semantic_data(&mut self, data: &Value, label: &str, size: Option<u64>) -> Result<Arc<SemanticIndex>, String> {
        let idx = SemanticIndex::from_json(data, label, size)?;
        self.semantic = Some(Arc::clone(&idx));
        self.semantic_path = label.to_string();
        self.semantic_size = size;
        Ok(idx)
    }

    pub fn load_upgrades_data(&mut self, data: &Value, label: &str, size: Option<u64>) -> Result<(), String> {
        let cat = UpgradeCatalog::from_json(data, label, size)?;
        self.upgrades = Some(cat);
        self.upgrades_path = label.to_string();
        self.upgrades_size = size;
        Ok(())
    }

    /// Apply active letter upgrades to every matching unit and bump the revision.
    pub fn apply_letter_upgrades(&mut self, active: ActiveUpgrades) {
        let clean: ActiveUpgrades = active
            .into_iter()
            .filter(|(ch, _, _, v)| ch.is_ascii_lowercase() && *v > 0.0)
            .collect();
        let mask = clean.iter().fold(0u32, |m, (ch, ..)| m | (1 << (*ch as u8 - b'a')));
        self.active_upgrades = clean;
        for &i in &self.units {
            let rec = &mut self.all[i];
            if mask != 0 && rec.mask & mask != 0 {
                rec.apply_letter_upgrades(&self.active_upgrades);
            } else if rec.has_letter_upgrade {
                rec.reset_letter_upgrades();
            }
        }
        self.revision += 1;
    }

    pub fn semantic_bonuses(&self, rec: &UnitRecord) -> (Vec<(String, i64)>, bool) {
        let Some(idx) = &self.semantic else { return (Vec::new(), true) };
        if !idx.loaded() {
            return (Vec::new(), true);
        }
        if rec.kind == Kind::Mod {
            return idx.bonuses_for_mod(&rec.word, &self.blacklisted);
        }
        (idx.bonuses_for_host(&rec.word, &self.blacklisted), true)
    }

    /// Extract and load everything from the game install folder. Returns the linked root.
    pub fn load_from_game_folder(&mut self, raw: &str) -> Result<String, String> {
        let ex = extractor::extract_game_files(raw)?;
        self.linked_game_folder = ex.game_root.display().to_string();
        match &ex.blacklist_text {
            Some(text) => {
                self.blacklist_path = ex.blacklist_path.clone();
                self.load_blacklist_data(text, ex.blacklist_size, false);
            }
            None => {
                self.blacklist_checked = true;
                self.blacklisted.clear();
                self.blacklist_size = None;
                self.blacklist_loaded = false;
            }
        }
        self.load_data(&ex.units_data, &ex.units_path.display().to_string(), Some(ex.units_size), false);
        match &ex.cursed_data {
            Some(c) if c.get("units").and_then(Value::as_array).is_some_and(|a| !a.is_empty()) => {
                self.load_extra_data(c, &ex.cursed_path.display().to_string(), ex.cursed_size, false);
            }
            _ => self.clear_extra(),
        }
        match ex.semantic_index {
            Some(s) if s.loaded() => {
                self.semantic_path = s.source_path.clone();
                self.semantic_size = s.source_size_bytes;
                self.semantic = Some(s);
            }
            _ => {
                self.semantic = None;
                self.semantic_path.clear();
                self.semantic_size = None;
            }
        }
        match ex.upgrade_catalog {
            Some(c) => {
                self.upgrades_path = c.source_path.clone();
                self.upgrades_size = c.source_size_bytes;
                self.upgrades = Some(c);
            }
            None => {
                self.upgrades = None;
                self.upgrades_path.clear();
                self.upgrades_size = None;
            }
        }
        self.last_synced_dictionary_words = ex.dictionary_words;
        self.refresh_records();
        Ok(self.linked_game_folder.clone())
    }

    pub fn refresh_records(&mut self) {
        self.ensure_blacklist_loaded();
        let mut units: Vec<usize> = Vec::new();
        let mut by_word: HashMap<String, usize> = HashMap::new();
        let mut max_len = 2;
        // Extra records (cursed towers) take precedence over matching base units.
        let mut extra_order: Vec<usize> = Vec::new();
        let mut extra_words: HashSet<&str> = HashSet::new();
        for i in self.base_count..self.all.len() {
            let w = self.all[i].word.as_str();
            if extra_words.contains(w) || self.blacklisted.contains(w) {
                continue;
            }
            extra_words.insert(w);
            extra_order.push(i);
        }
        for i in 0..self.base_count {
            let r = &self.all[i];
            if self.blacklisted.contains(&r.word) || extra_words.contains(r.word.as_str()) || by_word.contains_key(&r.word) {
                continue;
            }
            units.push(i);
            by_word.insert(r.word.clone(), i);
            max_len = max_len.max(r.length);
        }
        for i in extra_order {
            let r = &self.all[i];
            units.push(i);
            by_word.insert(r.word.clone(), i);
            max_len = max_len.max(r.length);
        }
        let mask = self.active_upgrades.iter().fold(0u32, |m, (ch, ..)| m | (1 << (*ch as u8 - b'a')));
        for &i in &units {
            let rec = &mut self.all[i];
            if mask != 0 && rec.mask & mask != 0 {
                rec.apply_letter_upgrades(&self.active_upgrades);
            } else if rec.has_letter_upgrade {
                rec.reset_letter_upgrades();
            }
        }
        self.units = units;
        self.by_word = by_word;
        self.max_len = max_len;
        self.revision += 1;
    }

    pub fn unit(&self, word: &str) -> Option<&UnitRecord> {
        self.by_word.get(word).map(|i| &self.all[*i])
    }
}

fn parse_json(bytes: &[u8]) -> Result<Value, String> {
    let text = std::str::from_utf8(bytes).map_err(|e| e.to_string())?;
    serde_json::from_str(text).map_err(|e| e.to_string())
}

/// Load the linked game folder, else game_data files (on disk, then built in).
/// Returns (database, description of what loaded).
pub fn autoload(use_linked_game_folder: bool, active: &ActiveUpgrades) -> (Database, Option<String>) {
    if use_linked_game_folder {
        let saved = storage::read_saved_game_folder();
        if !saved.is_empty() {
            let mut db = Database::new();
            db.active_upgrades = active.clone();
            match db.load_from_game_folder(&saved) {
                Ok(root) => return (db, Some(format!("game folder ({root})"))),
                Err(e) => eprintln!("Could not load from linked game folder '{saved}': {e}"),
            }
        }
    }
    let mut db = Database::new();
    db.active_upgrades = active.clone();
    db.ensure_blacklist_loaded();
    let mut loaded: Vec<String> = Vec::new();

    let mut units_candidates = storage::data_file_candidates("units.json");
    units_candidates.extend(storage::data_file_candidates("units_2.json"));
    for (bytes, label) in units_candidates {
        let result = parse_json(&bytes).and_then(|data| {
            units_list(&data)?;
            if db.load_data(&data, &label, Some(bytes.len() as u64), false) == 0 {
                return Err("No word records were found.".to_string());
            }
            Ok(())
        });
        match result {
            Ok(()) => {
                loaded.push(label);
                break;
            }
            Err(e) => eprintln!("Could not load {label}: {e}"),
        }
    }

    for (bytes, label) in storage::data_file_candidates("cursed_words.json") {
        let result = parse_json(&bytes).and_then(|data| {
            units_list(&data)?;
            let n = db.load_extra_data(&data, &label, Some(bytes.len() as u64), false);
            if n == 0 || !db.has_cursed_extra() {
                db.clear_extra();
                return Err("No cursed towers were found.".to_string());
            }
            Ok(())
        });
        match result {
            Ok(()) => {
                loaded.push(label);
                break;
            }
            Err(e) => eprintln!("Could not load {label}: {e}"),
        }
    }

    for (bytes, label) in storage::data_file_candidates("semantic.json") {
        match parse_json(&bytes).and_then(|d| db.load_semantic_data(&d, &label, Some(bytes.len() as u64)).map(|_| ())) {
            Ok(()) => {
                loaded.push(label);
                break;
            }
            Err(e) => eprintln!("Could not load {label}: {e}"),
        }
    }

    for (bytes, label) in storage::data_file_candidates("upgrades.json") {
        match parse_json(&bytes).and_then(|d| db.load_upgrades_data(&d, &label, Some(bytes.len() as u64))) {
            Ok(()) => {
                loaded.push(label);
                break;
            }
            Err(e) => eprintln!("Could not load {label}: {e}"),
        }
    }

    if !loaded.is_empty() {
        db.refresh_records();
    }
    let desc = if loaded.is_empty() { None } else { Some(loaded.join(" + ")) };
    (db, desc)
}
