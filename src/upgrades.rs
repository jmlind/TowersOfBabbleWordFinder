//! Letter upgrade definitions from game files or a standalone upgrades.json.

use crate::config::{fmt_f, pretty_name, SCRABBLE_POINTS};
use serde::Serialize;
use serde_json::{json, Map, Value};
use std::collections::HashMap;

#[derive(Clone, Debug, Serialize)]
pub struct TierInfo {
    pub name: String,
    pub mult: f64,
    pub color: String,
    pub border: String,
    pub text: String,
}

pub fn default_tier(tier: i64) -> TierInfo {
    let (name, mult, color, border) = match tier {
        2 => ("Gold", 1.6, "#F2C24D", "#B8860B"),
        3 => ("Diamond", 2.65, "#8CD9FF", "#2B8CC4"),
        _ => ("Silver", 1.0, "#C7CFD9", "#8F9AA8"),
    };
    TierInfo { name: name.into(), mult, color: color.into(), border: border.into(), text: "#111111".into() }
}

/// BuffType -> (letter key, balance cost key, crystal letter type scale, is harvest).
const BUFF_SPECS: &[(&str, &str, f64, bool)] = &[
    ("damage", "damage", 1.35, false),
    ("range", "range", 1.0, false),
    ("armor", "armor", 1.0, false),
    ("hp", "toughness", 1.0, false),
    ("attack_speed", "attack_speed", 1.0, false),
    ("crit", "crit", 1.0, false),
    ("multishot", "multishot", 1.0, false),
    ("splash", "splash", 1.0, false),
    ("chain", "chain", 1.35, false),
    ("pierce", "pierce", 1.0, false),
    ("poison", "poison", 0.9, false),
    ("slow", "slow", 1.0, false),
    ("stun", "stun", 1.0, false),
    ("knockback", "knockback", 1.0, false),
    ("dmg_buff_aura", "dmg_buff_aura", 0.8, false),
    ("firerate_buff_aura", "firerate_buff_aura", 0.8, false),
    ("armor_buff_aura", "armor_buff_aura", 0.8, false),
    ("heal_aura", "heal_aura", 0.8, false),
    ("slow_aura", "slow_aura", 1.0, false),
    ("burn_aura", "burn_aura", 1.0, false),
    ("harvest_amount", "harvest_amount", 0.7, true),
    ("harvest_reduce", "harvest_speed", 1.0, true),
    ("harvest_aura", "harvest_aura", 1.08, true),
    ("multi_harvest", "multi_harvest", 1.35, true),
];

const DEFAULT_BALANCE_COSTS: &[(&str, f64)] = &[
    ("damage", 2.0),
    ("range", 6.0),
    ("attack_speed", 22.0),
    ("toughness", 0.167),
    ("armor", 3.0),
    ("splash", 12.0),
    ("slow", 0.4),
    ("stun", 0.6),
    ("poison", 1.3),
    ("chain", 10.0),
    ("pierce", 10.0),
    ("crit", 0.25),
    ("multishot", 13.0),
    ("knockback", 3.0),
    ("heal_aura", 5.0),
    ("dmg_buff_aura", 6.0),
    ("firerate_buff_aura", 6.0),
    ("armor_buff_aura", 5.0),
    ("slow_aura", 5.0),
    ("burn_aura", 5.0),
    ("harvest_amount", 30.0),
    ("harvest_speed", 50.0),
    ("multi_harvest", 36.0),
    ("harvest_aura", 6.0),
];

/// Exact GameController.CrystalScale(char letter).
fn crystal_scale(scrabble: i64, pivot: f64) -> f64 {
    let mult = match scrabble {
        1 => 1.6,
        2..=4 => 1.15,
        5 => 1.0,
        _ => 0.65,
    };
    (scrabble as f64 * mult) / if pivot != 0.0 { pivot } else { 3.0 }
}

pub fn buff_display_label(key: &str) -> String {
    match key {
        "hp" => "HP".into(),
        "harvest_reduce" => "Harvest Speed".into(),
        _ => pretty_name(key),
    }
}

fn round4(v: f64) -> f64 {
    (v * 10000.0).round_ties_even() / 10000.0
}

/// Full per-letter, per-upgrade, per-tier table from balance.json and DLL constants.
pub fn build_upgrades_data(balance: Option<&Value>, gc: Option<&HashMap<String, Value>>) -> Value {
    let mut costs: HashMap<String, f64> = DEFAULT_BALANCE_COSTS.iter().map(|(k, v)| (k.to_string(), *v)).collect();
    let mut bpb: HashMap<String, f64> = [("harvest_amount".to_string(), 0.25), ("harvest_speed".to_string(), 0.05)].into();
    if let Some(Value::Object(b)) = balance {
        for (field, target) in [("cost", &mut costs), ("buffPerBudget", &mut bpb)] {
            if let Some(Value::Array(entries)) = b.get(field) {
                for e in entries {
                    if let Some(stat) = e.get("stat").filter(|s| truthy_str(s))
                        && let Some(v) = e.get("value").and_then(as_num)
                    {
                        target.insert(value_text(stat), v);
                    }
                }
            }
        }
    }
    let mut consts: HashMap<&str, f64> = [
        ("CrystalBudgetBase", 13.0),
        ("SilverBudgetMult", 1.5),
        ("GoldMult", 1.6),
        ("DiamondMult", 2.65),
        ("ScoreScalePivot", 3.0),
    ]
    .into();
    if let Some(gc) = gc {
        for (k, v) in consts.iter_mut() {
            if let Some(x) = gc.get(*k).and_then(as_num) {
                *v = x;
            }
        }
    }
    let base_budget = consts["CrystalBudgetBase"] * consts["SilverBudgetMult"];
    let gold = consts["GoldMult"];
    let diamond = consts["DiamondMult"];
    let pivot = if consts["ScoreScalePivot"] != 0.0 { consts["ScoreScalePivot"] } else { 3.0 };

    let tier_json = |t: i64, mult: f64| {
        let d = default_tier(t);
        json!({"name": d.name, "mult": mult, "color": d.color, "border": d.border, "text": d.text})
    };
    let tiers = json!({"1": tier_json(1, 1.0), "2": tier_json(2, round4(gold)), "3": tier_json(3, round4(diamond))});
    let buff_types: Vec<Value> = BUFF_SPECS
        .iter()
        .map(|(key, _, _, harvest)| {
            json!({"key": key, "label": buff_display_label(key), "tiers": if *harvest { vec![2] } else { vec![1, 2, 3] }, "is_harvest": harvest})
        })
        .collect();
    let mut letters = Map::new();
    for (i, sv) in SCRABBLE_POINTS.iter().enumerate() {
        let ch = (b'A' + i as u8) as char;
        let scale = crystal_scale(*sv, pivot);
        let mut upg = Map::new();
        for (key, cost_key, type_scale, harvest) in BUFF_SPECS {
            let per_budget = match bpb.get(*cost_key) {
                Some(v) => *v,
                None => {
                    let c = costs.get(*cost_key).copied().unwrap_or(1.0);
                    if c > 0.0 { 1.0 / c } else { 1.0 }
                }
            };
            let tiers: &[i64] = if *harvest { &[2] } else { &[1, 2, 3] };
            let mut tv = Map::new();
            for &t in tiers {
                let tm = if t >= 3 { diamond } else if t == 2 { gold } else { 1.0 };
                let raw = base_budget * scale * per_budget * type_scale * tm;
                tv.insert(t.to_string(), json!(((raw * 4.0).round_ties_even() / 4.0).max(0.25)));
            }
            upg.insert(key.to_string(), Value::Object(tv));
        }
        letters.insert(ch.to_string(), json!({"scrabble": sv, "upgrades": upg}));
    }
    json!({"version": 1, "tiers": tiers, "buff_types": buff_types, "letters": letters})
}

fn truthy_str(v: &Value) -> bool {
    !matches!(v, Value::Null | Value::Bool(false)) && v.as_str() != Some("")
}

fn value_text(v: &Value) -> String {
    match v {
        Value::String(s) => s.clone(),
        other => other.to_string(),
    }
}

pub fn as_num(v: &Value) -> Option<f64> {
    match v {
        Value::Number(n) => n.as_f64(),
        Value::String(s) => s.trim().parse().ok(),
        Value::Bool(b) => Some(if *b { 1.0 } else { 0.0 }),
        _ => None,
    }
}

#[derive(Clone, Debug, Serialize)]
pub struct BuffType {
    pub key: String,
    pub label: String,
    pub tiers: Vec<i64>,
    pub is_harvest: bool,
}

#[derive(Clone, Debug)]
pub struct UpgradeCatalog {
    pub tiers: HashMap<i64, TierInfo>,
    pub buff_types: Vec<BuffType>,
    /// Upper-case letter -> (scrabble, buff key -> [(tier, value)] sorted by tier).
    pub letters: HashMap<char, (i64, HashMap<String, Vec<(i64, f64)>>)>,
    pub source_path: String,
    pub source_size_bytes: Option<u64>,
}

impl UpgradeCatalog {
    pub fn from_json(data: &Value, source_path: &str, size: Option<u64>) -> Result<UpgradeCatalog, String> {
        let letters_raw = data
            .get("letters")
            .and_then(Value::as_object)
            .filter(|m| !m.is_empty())
            .ok_or("Upgrades JSON is missing 'letters' data.")?;
        let mut tiers = HashMap::new();
        for tid in 1..=3i64 {
            let d = default_tier(tid);
            let e = data.get("tiers").and_then(|t| t.get(tid.to_string())).filter(|e| e.is_object());
            let s = |k: &str, dv: &str| e.and_then(|e| e.get(k)).map(value_text).unwrap_or_else(|| dv.to_string());
            tiers.insert(
                tid,
                TierInfo {
                    name: s("name", &d.name),
                    mult: e.and_then(|e| e.get("mult")).and_then(as_num).unwrap_or(d.mult),
                    color: s("color", &d.color),
                    border: s("border", &d.border),
                    text: s("text", &d.text),
                },
            );
        }
        let mut buff_types = Vec::new();
        if let Some(Value::Array(items)) = data.get("buff_types") {
            for item in items {
                let Some(key) = item.get("key").filter(|k| truthy_str(k)).map(value_text) else { continue };
                let mut t: Vec<i64> = match item.get("tiers") {
                    Some(Value::Array(a)) if !a.is_empty() => a.iter().filter_map(as_num).map(|x| x as i64).collect(),
                    _ => vec![1, 2, 3],
                };
                t.sort_unstable();
                let label = item
                    .get("label")
                    .filter(|l| truthy_str(l))
                    .map(value_text)
                    .unwrap_or_else(|| buff_display_label(&key));
                let is_harvest = item.get("is_harvest").and_then(Value::as_bool).unwrap_or(false);
                buff_types.push(BuffType { key, label, tiers: t, is_harvest });
            }
        }
        if buff_types.is_empty() {
            return Err("Upgrades JSON contains no buff types.".into());
        }
        let mut letters = HashMap::new();
        for (raw_ch, info) in letters_raw {
            let trimmed = raw_ch.trim();
            if trimmed.chars().count() != 1 || !info.is_object() {
                continue;
            }
            let ch = trimmed.chars().next().unwrap().to_ascii_uppercase();
            let mut upgs: HashMap<String, Vec<(i64, f64)>> = HashMap::new();
            if let Some(Value::Object(u)) = info.get("upgrades") {
                for (bkey, tmap) in u {
                    if let Value::Object(tm) = tmap {
                        let mut v: Vec<(i64, f64)> = tm
                            .iter()
                            .filter_map(|(tk, tv)| Some((tk.trim().parse::<i64>().ok()?, as_num(tv)?)))
                            .collect();
                        v.sort_by_key(|x| x.0);
                        upgs.insert(bkey.clone(), v);
                    }
                }
            }
            let default_sc = if ch.is_ascii_uppercase() { SCRABBLE_POINTS[(ch as u8 - b'A') as usize] } else { 1 };
            let sc = info.get("scrabble").and_then(as_num).map(|x| x as i64).unwrap_or(default_sc);
            letters.insert(ch, (sc, upgs));
        }
        if letters.is_empty() {
            return Err("Upgrades JSON contains no letter entries.".into());
        }
        Ok(UpgradeCatalog { tiers, buff_types, letters, source_path: source_path.into(), source_size_bytes: size })
    }

    pub fn available_tiers(&self, letter: char, buff: &str) -> Vec<i64> {
        if let Some(tm) = self.letters.get(&letter.to_ascii_uppercase()).and_then(|l| l.1.get(buff))
            && !tm.is_empty()
        {
            return tm.iter().map(|x| x.0).collect();
        }
        match self.buff_types.iter().find(|b| b.key == buff) {
            Some(b) => b.tiers.clone(),
            None => vec![1, 2, 3],
        }
    }

    pub fn value(&self, letter: char, buff: &str, tier: i64) -> Option<f64> {
        let tm = self.letters.get(&letter.to_ascii_uppercase())?.1.get(buff)?;
        tm.iter().find(|x| x.0 == tier).map(|x| x.1)
    }

    pub fn tier_info(&self, tier: i64) -> TierInfo {
        self.tiers.get(&tier).cloned().unwrap_or_else(|| default_tier(1))
    }

    pub fn buff_label(&self, key: &str) -> String {
        match self.buff_types.iter().find(|b| b.key == key) {
            Some(b) => b.label.clone(),
            None => buff_display_label(key),
        }
    }

    pub fn letter_scrabble(&self, letter: char) -> i64 {
        let up = letter.to_ascii_uppercase();
        self.letters
            .get(&up)
            .map(|l| l.0)
            .unwrap_or(if up.is_ascii_uppercase() { SCRABBLE_POINTS[(up as u8 - b'A') as usize] } else { 1 })
    }
}

pub fn format_buff_value(key: &str, value: f64) -> String {
    let txt = fmt_f(value, 2);
    if key == "harvest_reduce" { format!("-{txt}s") } else { format!("+{txt}") }
}
