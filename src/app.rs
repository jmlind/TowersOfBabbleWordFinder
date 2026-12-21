//! Shared program state: the unit database, user data, letter upgrades and quests.

use crate::config::{clean_rack, normalize_dictionary_url, DEFAULT_DICTIONARY_URL};
use crate::db::{self, Database};
use crate::extractor::clean_folder_path;
use crate::quests::{normalize_boosts, Boost, MysteryDefs, QuestSlot};
use crate::storage;
use crate::unit::ActiveUpgrades;
use serde_json::{json, Map, Value};
use std::collections::{HashMap, HashSet, VecDeque};
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, OnceLock, RwLock};

pub struct User {
    pub data: Map<String, Value>,
    pub path: PathBuf,
    pub size: Option<u64>,
    pub loaded: bool,
    pub favorites: HashSet<String>,
    pub used: HashSet<String>,
    pub dictionary_url: String,
    pub game_folder: String,
    pub quests: Vec<QuestSlot>,
    pub boosts: Vec<Boost>,
    pub quest_only: bool,
    pub quest_collapsed: bool,
    pub mystery_hits: HashMap<usize, HashSet<String>>,
    pub mystery_results: HashMap<usize, Vec<(String, String, f64)>>,
    /// Bumped whenever favorites, used words or quests change (cache key for Clever Mode).
    pub generation: u64,
}

impl User {
    pub fn load() -> User {
        let path = storage::user_data_path();
        let mut data = storage::default_user_data();
        let mut size = None;
        let mut loaded = false;
        if path.is_file() {
            match storage::load_user_data(&path) {
                Ok(d) => {
                    data = d;
                    size = std::fs::metadata(&path).ok().map(|m| m.len());
                    loaded = true;
                }
                Err(e) => eprintln!("Could not load {}: {e}", path.display()),
            }
        } else {
            let legacy = storage::legacy_favorites_path();
            if let Ok(text) = std::fs::read_to_string(&legacy) {
                let mut favs: Vec<String> = storage::parse_word_list(&text).into_iter().collect();
                favs.sort();
                data.insert("favorites".into(), json!(favs));
                match storage::save_user_data(&path, &data) {
                    Ok(n) => {
                        size = Some(n);
                        loaded = true;
                    }
                    Err(e) => eprintln!("Could not migrate {}: {e}", legacy.display()),
                }
            }
        }
        let mut u = User {
            data,
            path,
            size,
            loaded,
            favorites: HashSet::new(),
            used: HashSet::new(),
            dictionary_url: DEFAULT_DICTIONARY_URL.into(),
            game_folder: String::new(),
            quests: vec![QuestSlot::default(), QuestSlot::default(), QuestSlot::default()],
            boosts: Vec::new(),
            quest_only: false,
            quest_collapsed: false,
            mystery_hits: HashMap::new(),
            mystery_results: HashMap::new(),
            generation: 0,
        };
        u.sync_from_data();
        u
    }

    /// Refresh the typed fields from `data` (after loading or uploading user data).
    pub fn sync_from_data(&mut self) {
        let words = |k: &str| -> HashSet<String> {
            self.data
                .get(k)
                .and_then(Value::as_array)
                .map(|a| a.iter().filter_map(Value::as_str).map(str::to_string).collect())
                .unwrap_or_default()
        };
        self.favorites = words("favorites");
        self.used = words("used_words");
        self.dictionary_url = normalize_dictionary_url(self.data.get("dictionary_url").and_then(Value::as_str));
        self.game_folder = clean_folder_path(self.data.get("game_folder").and_then(Value::as_str).unwrap_or(""));
        let raw = self.data.get("quests").and_then(Value::as_array).filter(|a| a.len() == 3).cloned();
        self.quests = match raw {
            Some(a) => a.iter().enumerate().map(|(i, q)| QuestSlot::from_json(q, i)).collect(),
            None => vec![QuestSlot::default(), QuestSlot::default(), QuestSlot::default()],
        };
        self.boosts = normalize_boosts(self.data.get("quest_boosts"));
        let prefs = self.data.get("quest_prefs").and_then(Value::as_object);
        self.quest_only = prefs.and_then(|p| p.get("quest_only")).and_then(Value::as_bool).unwrap_or(false);
        self.quest_collapsed = prefs.and_then(|p| p.get("collapsed")).and_then(Value::as_bool).unwrap_or(false);
        self.generation += 1;
    }

    pub fn has_used_words(&self) -> bool {
        self.loaded && !self.used.is_empty()
    }

    fn store_quest_state(&mut self) {
        self.data.insert("quests".into(), Value::Array(self.quests.iter().map(QuestSlot::to_json).collect()));
        self.data.insert("quest_boosts".into(), serde_json::to_value(&self.boosts).unwrap_or(json!([])));
        self.data.insert("quest_prefs".into(), json!({"quest_only": self.quest_only, "collapsed": self.quest_collapsed}));
    }

    pub fn save(&mut self) -> Result<(), String> {
        self.store_quest_state();
        let mut favs: Vec<&String> = self.favorites.iter().collect();
        favs.sort();
        self.data.insert("favorites".into(), json!(favs));
        let mut used: Vec<&String> = self.used.iter().collect();
        used.sort();
        self.data.insert("used_words".into(), json!(used));
        self.data.insert("dictionary_url".into(), json!(self.dictionary_url));
        self.data.insert("game_folder".into(), json!(self.game_folder));
        self.generation += 1;
        match storage::save_user_data(&self.path, &self.data) {
            Ok(n) => {
                self.size = Some(n);
                self.loaded = true;
                Ok(())
            }
            Err(e) => Err(e),
        }
    }

    pub fn update_mystery(&mut self, defs: &MysteryDefs) {
        self.mystery_hits.clear();
        self.mystery_results.clear();
        for (i, q) in self.quests.iter().enumerate() {
            let query = q.def_query.trim();
            if q.kind != "DefinitionWord" || query.is_empty() {
                continue;
            }
            let res = defs.search(query, &q.def_len);
            self.mystery_hits.insert(i, res.iter().map(|r| r.0.clone()).collect());
            self.mystery_results.insert(i, res);
        }
    }
}

pub struct CleverResult {
    pub combos: Vec<Vec<usize>>,
    pub truncated: bool,
}

pub struct App {
    pub db: RwLock<Database>,
    pub loading: AtomicBool,
    pub user: Mutex<User>,
    /// Letter upgrade picks: (upper-case letter, buff key, tier), in the order they were chosen.
    pub selections: Mutex<Vec<(char, String, i64)>>,
    pub clever_cache: Mutex<VecDeque<(String, Arc<CleverResult>)>>,
    pub desktop: bool,
    mystery: OnceLock<MysteryDefs>,
}

impl App {
    pub fn new(desktop: bool) -> Arc<App> {
        let app = Arc::new(App {
            db: RwLock::new(Database::new()),
            loading: AtomicBool::new(true),
            user: Mutex::new(User::load()),
            selections: Mutex::new(Vec::new()),
            clever_cache: Mutex::new(VecDeque::new()),
            desktop,
            mystery: OnceLock::new(),
        });
        let defs = app.mystery();
        app.user.lock().unwrap().update_mystery(defs);
        app
    }

    pub fn mystery(&self) -> &MysteryDefs {
        self.mystery.get_or_init(|| {
            for (bytes, label) in storage::data_file_candidates("mystery_defs.json") {
                match serde_json::from_slice::<Value>(&bytes) {
                    Ok(v) if v.is_object() => return MysteryDefs::from_json(&v),
                    Ok(_) => {}
                    Err(e) => eprintln!("Could not load {label}: {e}"),
                }
            }
            MysteryDefs::default()
        })
    }

    pub fn active_upgrades(&self) -> ActiveUpgrades {
        self.db.read().unwrap().active_upgrades.clone()
    }

    /// Load the database in the background (linked game folder first, then game_data).
    pub fn start_autoload(self: &Arc<Self>) {
        let me = Arc::clone(self);
        std::thread::spawn(move || {
            let started = std::time::Instant::now();
            me.reload(true);
            let n = me.db.read().unwrap().units.len();
            eprintln!("Loaded {n} units in {:.1}s", started.elapsed().as_secs_f64());
            me.loading.store(false, Ordering::SeqCst);
        });
    }

    /// Replace the database with a fresh autoload; syncs used words from the game dictionary.
    pub fn reload(&self, use_linked: bool) -> Option<String> {
        let active = self.active_upgrades();
        let (new_db, desc) = db::autoload(use_linked, &active);
        match &desc {
            Some(d) => eprintln!("Loaded data from {d}"),
            None => eprintln!("No units.json found automatically — use the options menu to load files."),
        }
        let synced = new_db.last_synced_dictionary_words.clone();
        let linked = new_db.linked_game_folder.clone();
        *self.db.write().unwrap() = new_db;
        self.clever_cache.lock().unwrap().clear();
        if let Some(words) = synced {
            let mut u = self.user.lock().unwrap();
            u.used = words;
            if !linked.is_empty() {
                u.game_folder = linked;
            }
            if let Err(e) = u.save() {
                eprintln!("Could not sync used words to {}: {e}", u.path.display());
            }
        }
        desc
    }

    /// Validate the letter upgrade picks against the catalog and apply them to the database.
    pub fn apply_selections(&self) {
        let mut sel = self.selections.lock().unwrap();
        let mut db = self.db.write().unwrap();
        let mut active: ActiveUpgrades = Vec::new();
        match &db.upgrades {
            None => sel.clear(),
            Some(cat) => {
                let mut valid = Vec::new();
                for (ch, key, tier) in sel.iter() {
                    let avail = cat.available_tiers(*ch, key);
                    let Some(first) = avail.first() else { continue };
                    let use_tier = if avail.contains(tier) { *tier } else { *first };
                    if let Some(v) = cat.value(*ch, key, use_tier) {
                        valid.push((*ch, key.clone(), use_tier));
                        if v > 0.0 {
                            active.push((ch.to_ascii_lowercase(), key.clone(), use_tier, v));
                        }
                    }
                }
                *sel = valid;
            }
        }
        db.apply_letter_upgrades(active);
        self.clever_cache.lock().unwrap().clear();
    }

    pub fn rack_len(letters: &str) -> usize {
        clean_rack(letters).chars().count()
    }
}
