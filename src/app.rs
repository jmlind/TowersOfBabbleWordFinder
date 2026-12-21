//! Shared server state: the unit database, letter upgrades and the Clever Mode cache.
//! Favorites, used words and quests belong to each browser and arrive with every request.

use crate::config::clean_rack;
use crate::db::{self, Database};
use crate::quests::{normalize_boosts, Boost, MysteryDefs, QuestSlot};
use crate::storage;
use crate::unit::ActiveUpgrades;
use serde::Deserialize;
use serde_json::Value;
use std::collections::{HashMap, HashSet, VecDeque};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, OnceLock, RwLock};

/// One browser's saved data, as sent with a request.
#[derive(Deserialize, Default, Clone, Debug)]
#[serde(default)]
pub struct UserReq {
    pub favorites: Vec<String>,
    pub used: Vec<String>,
    pub quests: Vec<Value>,
    pub boosts: Value,
    pub quest_only: bool,
}

/// A browser's data, checked and ready for searching.
pub struct User {
    pub favorites: HashSet<String>,
    /// The browser's used words plus the words synced from the game dictionary.
    pub used: HashSet<String>,
    pub quests: Vec<QuestSlot>,
    pub boosts: Vec<Boost>,
    pub quest_only: bool,
    pub mystery_hits: HashMap<usize, HashSet<String>>,
    pub mystery_results: HashMap<usize, Vec<(String, String, f64)>>,
}

fn word_set(words: &[String]) -> HashSet<String> {
    words.iter().map(|w| w.trim().to_lowercase()).filter(|w| !w.is_empty()).collect()
}

impl User {
    pub fn from_req(req: &UserReq, synced: Option<&HashSet<String>>, defs: &MysteryDefs) -> User {
        let mut quests: Vec<QuestSlot> = req.quests.iter().take(3).enumerate().map(|(i, q)| QuestSlot::from_json(q, i)).collect();
        quests.resize(3, QuestSlot::default());
        let mut used = word_set(&req.used);
        if let Some(words) = synced {
            used.extend(words.iter().cloned());
        }
        let mut u = User {
            favorites: word_set(&req.favorites),
            used,
            quests,
            boosts: normalize_boosts(Some(&req.boosts)),
            quest_only: req.quest_only,
            mystery_hits: HashMap::new(),
            mystery_results: HashMap::new(),
        };
        for (i, q) in u.quests.iter().enumerate() {
            let query = q.def_query.trim();
            if q.kind != "DefinitionWord" || query.is_empty() {
                continue;
            }
            let res = defs.search(query, &q.def_len);
            u.mystery_hits.insert(i, res.iter().map(|r| r.0.clone()).collect());
            u.mystery_results.insert(i, res);
        }
        u
    }

    pub fn has_used_words(&self) -> bool {
        !self.used.is_empty()
    }
}

pub struct CleverResult {
    pub combos: Vec<Vec<usize>>,
    pub truncated: bool,
}

pub struct App {
    pub db: RwLock<Database>,
    pub loading: AtomicBool,
    /// Game install folder to read data from (empty: use game_data).
    pub game_folder: String,
    /// Letter upgrade picks: (upper-case letter, buff key, tier).
    pub selections: Mutex<Vec<(char, String, i64)>>,
    pub clever_cache: Mutex<VecDeque<(u64, Arc<CleverResult>)>>,
    mystery: OnceLock<MysteryDefs>,
}

impl App {
    pub fn new(game_folder: String) -> Arc<App> {
        Arc::new(App {
            db: RwLock::new(Database::new()),
            loading: AtomicBool::new(true),
            game_folder,
            selections: Mutex::new(Vec::new()),
            clever_cache: Mutex::new(VecDeque::new()),
            mystery: OnceLock::new(),
        })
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

    /// Load the database in the background (game folder first, then game_data).
    pub fn start_autoload(self: &Arc<Self>) {
        let me = Arc::clone(self);
        std::thread::spawn(move || {
            let started = std::time::Instant::now();
            me.reload();
            me.mystery();
            let n = me.db.read().unwrap().units.len();
            eprintln!("Loaded {n} units in {:.1}s", started.elapsed().as_secs_f64());
            me.loading.store(false, Ordering::SeqCst);
        });
    }

    /// Replace the database with a fresh autoload.
    pub fn reload(&self) -> Option<String> {
        let active = self.active_upgrades();
        let (new_db, desc) = db::autoload(&self.game_folder, &active);
        match &desc {
            Some(d) => eprintln!("Loaded data from {d}"),
            None => eprintln!("No units.json found automatically — use the options menu to load files."),
        }
        *self.db.write().unwrap() = new_db;
        self.clever_cache.lock().unwrap().clear();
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
