//! Pre-indexed representation of a single Towers of Babble unit, plus letter-upgrade math.

use crate::config::{
    self, BIT_ARMOR, BIT_ATTACK_SPEED, BIT_CURSE, BIT_DAMAGE, BIT_DPS, BIT_HARVEST_AMOUNT, BIT_HARVEST_SPEED,
    BIT_RANGE, BIT_TOUGHNESS, fmt_f, harvester as hd, pretty_name, stat_bit, tower as td,
};
use serde_json::Value;

const TOWER_DMG_POS: f64 = td::DAMAGE + 0.01;
const TOWER_DPS_POS: f64 = td::DPS + 0.01;
const TOWER_SPD_POS: f64 = td::ATTACK_SPEED + 0.01;
const TOWER_HP_TAG: f64 = td::HEALTH + 0.1;
const TOWER_HP_POS: f64 = td::HEALTH + 0.01;
const TOWER_ARM_POS: f64 = td::ARMOR + 0.01;
const TOWER_RNG_POS: f64 = td::RANGE + 0.01;
const HARV_HP_TAG: f64 = hd::HEALTH + 0.1;
const HARV_HP_POS: f64 = hd::HEALTH + 0.01;
const HARV_RNG_POS: f64 = hd::HARVEST_RANGE + 0.01;
const HARV_AMT_POS: f64 = hd::HARVEST_AMOUNT + 0.01;
const HARV_INT_TAG: f64 = hd::HARVEST_INTERVAL - 0.01;
const HARV_SPD_POS: f64 = (1.0 / hd::HARVEST_INTERVAL) + 0.01;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Kind {
    Tower,
    Harvester,
    Mod,
}

impl Kind {
    pub fn as_str(self) -> &'static str {
        match self {
            Kind::Tower => "TOWER",
            Kind::Harvester => "HARVESTER",
            Kind::Mod => "MOD",
        }
    }

    pub fn parse(s: &str) -> Option<Kind> {
        match s {
            "TOWER" => Some(Kind::Tower),
            "HARVESTER" => Some(Kind::Harvester),
            "MOD" => Some(Kind::Mod),
            _ => None,
        }
    }

    /// Unify MODIFIER_QUALITY / MODIFIER_ACTION into Mod.
    pub fn normalize(raw: &str) -> Kind {
        let k = if raw.is_empty() { "TOWER".to_string() } else { raw.to_uppercase() };
        if k.starts_with("MODIFIER") || k == "MOD" {
            Kind::Mod
        } else if k == "HARVESTER" {
            Kind::Harvester
        } else {
            Kind::Tower
        }
    }
}

/// Stats that letter upgrades can change; `base` keeps the unchanged copy.
#[derive(Clone, Debug, Default)]
pub struct Stats {
    pub damage: Option<f64>,
    pub range: Option<f64>,
    pub attack_speed: Option<f64>,
    pub attacks_per_second: Option<f64>,
    pub dps: Option<f64>,
    pub health: Option<f64>,
    pub armor: Option<f64>,
    pub harvest_amount: Option<f64>,
    pub harvest_interval: Option<f64>,
    pub harvest_speed: Option<f64>,
    pub harvest_rate: Option<f64>,
    pub harvest_range: Option<f64>,
    pub specials: Vec<(String, f64)>,
    pub deltas: Vec<(String, String, f64)>,
    pub effect_tags: Vec<String>,
    pub pos_mask: u32,
}

#[derive(Clone, Debug)]
pub struct UnitRecord {
    pub word: String,
    pub word_upper: String,
    pub length: usize,
    pub mask: u32,
    pub kind: Kind,
    pub scrabble: i64,
    pub word_value: f64,
    pub difficulty: Option<&'static str>,
    pub is_cursed: bool,
    pub curse_effects: Vec<String>,
    pub harvest_types: Option<i64>,
    pub harvest_resources: Vec<String>,
    pub s: Stats,
    base: Option<Box<Stats>>,
    pub has_letter_upgrade: bool,
}

/// One tone-colored preview item: (value text, label, tone).
pub type Preview = (String, String, &'static str);

/// Active letter upgrades: lowercase letter -> (buff key, tier, value).
pub type ActiveUpgrades = Vec<(char, String, i64, f64)>;

pub fn letter_mask(word: &str) -> u32 {
    let mut mask = 0u32;
    for ch in word.chars() {
        if ch.is_ascii_lowercase() {
            mask |= 1 << (ch as u8 - b'a');
        }
    }
    mask
}

fn num(v: Option<&Value>) -> Option<f64> {
    match v? {
        Value::Number(n) => n.as_f64(),
        Value::String(s) => s.trim().parse::<f64>().ok(),
        Value::Bool(b) => Some(if *b { 1.0 } else { 0.0 }),
        _ => None,
    }
}

fn text(v: Option<&Value>) -> String {
    match v {
        None | Some(Value::Null) => String::new(),
        Some(Value::String(s)) => s.clone(),
        Some(Value::Bool(b)) => (if *b { "True" } else { "False" }).to_string(),
        Some(other) => other.to_string(),
    }
}

fn truthy(v: Option<&Value>) -> bool {
    match v {
        None | Some(Value::Null) => false,
        Some(Value::Bool(b)) => *b,
        Some(Value::Number(n)) => n.as_f64().is_some_and(|x| x != 0.0),
        Some(Value::String(s)) => !s.is_empty(),
        Some(Value::Array(a)) => !a.is_empty(),
        Some(Value::Object(o)) => !o.is_empty(),
    }
}

fn add_tag(tags: &mut Vec<String>, tag: &str) {
    if !tags.iter().any(|t| t == tag) {
        tags.push(tag.to_string());
    }
}

impl UnitRecord {
    /// Build from one JSON unit object. Returns None when the record has no word.
    pub fn from_json(u: &serde_json::Map<String, Value>) -> Option<UnitRecord> {
        let w = text(u.get("word")).trim().to_lowercase();
        if w.is_empty() {
            return None;
        }
        let length = w.chars().count();
        let mask = letter_mask(&w);

        let kind = match u.get("kind") {
            None => Kind::Tower,
            Some(Value::String(s)) => match s.as_str() {
                "TOWER" => Kind::Tower,
                "HARVESTER" => Kind::Harvester,
                "MOD" | "MODIFIER_QUALITY" | "MODIFIER_ACTION" => Kind::Mod,
                other => Kind::normalize(other),
            },
            Some(Value::Null) => Kind::Tower,
            Some(other) => Kind::normalize(&other.to_string()),
        };

        let mut sc = match u.get("scrabble") {
            None => 0,
            Some(v) => num(Some(v)).map(|x| x.trunc() as i64).unwrap_or(0),
        };
        if sc <= 0 {
            sc = config::scrabble_sum(&w);
        }
        let word_value = config::compute_word_value(sc, length);
        let is_cursed = truthy(u.get("isCursed"));
        let difficulty = config::compute_word_difficulty(word_value, kind != Kind::Mod, length, is_cursed);
        let curse_effects: Vec<String> = if is_cursed {
            match u.get("curseEffects") {
                Some(Value::Array(a)) => a.iter().map(|e| text(Some(e))).collect(),
                _ => Vec::new(),
            }
        } else {
            Vec::new()
        };

        let specials: Vec<(String, f64)> = match u.get("specials") {
            Some(Value::Array(a)) => a
                .iter()
                .filter_map(|s| s.as_object())
                .map(|s| (text(s.get("name")), num(s.get("value")).unwrap_or(0.0)))
                .collect(),
            _ => Vec::new(),
        };
        let deltas: Vec<(String, String, f64)> = match u.get("deltas") {
            Some(Value::Array(a)) => a
                .iter()
                .filter_map(|d| d.as_object())
                .map(|d| (text(d.get("stat")), text(d.get("op")), num(d.get("value")).unwrap_or(0.0)))
                .collect(),
            _ => Vec::new(),
        };

        let mut st = Stats::default();
        let mut harvest_types = None;
        let mut harvest_resources: Vec<String> = Vec::new();
        let mut tags: Vec<String> = Vec::new();
        let mut pos_mask = 0u32;
        let mut base_covered = BIT_CURSE;

        if is_cursed {
            add_tag(&mut tags, "curse");
            for e in &curse_effects {
                add_tag(&mut tags, e);
            }
            pos_mask |= BIT_CURSE;
        }

        match kind {
            Kind::Tower => {
                if let Some(damage) = num(u.get("damage")) {
                    st.damage = Some(damage);
                    base_covered |= BIT_DAMAGE;
                    if damage > TOWER_DMG_POS {
                        add_tag(&mut tags, "damage");
                        pos_mask |= BIT_DAMAGE;
                    }
                }
                if let Some(rng) = num(u.get("range")) {
                    st.range = Some(rng);
                    base_covered |= BIT_RANGE;
                    if rng > TOWER_RNG_POS {
                        add_tag(&mut tags, "range");
                        pos_mask |= BIT_RANGE;
                    }
                }
                if let Some(ai) = num(u.get("attackInterval")) {
                    if ai > 0.0 {
                        let spd = 1.0 / ai + 1.0;
                        st.attack_speed = Some(spd);
                        st.attacks_per_second = Some(attacks_per_second(spd));
                        base_covered |= BIT_ATTACK_SPEED;
                        if spd > TOWER_SPD_POS {
                            add_tag(&mut tags, "attack_speed");
                            pos_mask |= BIT_ATTACK_SPEED;
                        }
                    }
                }
                if let Some(hp) = num(u.get("health")) {
                    st.health = Some(hp);
                    base_covered |= BIT_TOUGHNESS;
                    if hp > TOWER_HP_POS {
                        pos_mask |= BIT_TOUGHNESS;
                        if hp > TOWER_HP_TAG {
                            add_tag(&mut tags, "toughness");
                        }
                    }
                }
                let armor = num(u.get("armor")).unwrap_or(0.0);
                st.armor = Some(armor);
                base_covered |= BIT_ARMOR;
                if armor > TOWER_ARM_POS {
                    add_tag(&mut tags, "armor");
                    pos_mask |= BIT_ARMOR;
                }
                if let (Some(d), Some(aps)) = (st.damage, st.attacks_per_second) {
                    let dps = d * aps * (1.1 + 0.007 * first_special(&specials, "crit").unwrap_or(0.0));
                    st.dps = Some(dps);
                    base_covered |= BIT_DPS;
                    if dps > TOWER_DPS_POS {
                        pos_mask |= BIT_DPS;
                    }
                }
            }
            Kind::Harvester => {
                if let Some(hp) = num(u.get("health")) {
                    st.health = Some(hp);
                    base_covered |= BIT_TOUGHNESS;
                    if hp > HARV_HP_POS {
                        pos_mask |= BIT_TOUGHNESS;
                        if hp > HARV_HP_TAG {
                            add_tag(&mut tags, "toughness");
                        }
                    }
                }
                if let Some(armor) = num(u.get("armor")) {
                    st.armor = Some(armor);
                    base_covered |= BIT_ARMOR;
                    if armor > 0.01 {
                        add_tag(&mut tags, "armor");
                        pos_mask |= BIT_ARMOR;
                    }
                }
                if let Some(amt) = num(u.get("harvestAmount")) {
                    st.harvest_amount = Some(amt);
                    base_covered |= BIT_HARVEST_AMOUNT;
                    if amt > HARV_AMT_POS {
                        add_tag(&mut tags, "harvest_amount");
                        pos_mask |= BIT_HARVEST_AMOUNT;
                    }
                }
                if let Some(hi) = num(u.get("harvestInterval")) {
                    st.harvest_interval = Some(hi);
                    if hi > 0.0 {
                        let speed = 1.0 / hi;
                        st.harvest_speed = Some(speed);
                        if let Some(amt) = st.harvest_amount {
                            st.harvest_rate = Some(amt / hi);
                        }
                        base_covered |= BIT_HARVEST_SPEED;
                        if speed > HARV_SPD_POS {
                            pos_mask |= BIT_HARVEST_SPEED;
                        }
                    }
                    if hi < HARV_INT_TAG {
                        add_tag(&mut tags, "harvest_speed");
                    }
                }
                if let Some(t) = num(u.get("harvestTypes")) {
                    harvest_types = Some(t.trunc() as i64);
                }
                if let Some(r) = num(u.get("harvestRange")) {
                    st.harvest_range = Some(r);
                    base_covered |= BIT_RANGE;
                    if r > HARV_RNG_POS {
                        add_tag(&mut tags, "range");
                        pos_mask |= BIT_RANGE;
                    }
                }
                if let Some(Value::Array(a)) = u.get("harvestResources") {
                    harvest_resources = a.iter().map(|r| text(Some(r))).collect();
                    for res in &harvest_resources {
                        add_tag(&mut tags, &format!("res:{res}"));
                    }
                }
            }
            Kind::Mod => {}
        }

        if !deltas.is_empty() || !specials.is_empty() {
            let mut seen = base_covered;
            for (stat, op, value) in &deltas {
                add_tag(&mut tags, stat);
                if let Some(bit) = stat_bit(stat)
                    && seen & bit == 0
                {
                    seen |= bit;
                    let change = if op.to_lowercase() == "mult" { value - 1.0 } else { *value };
                    if change > 0.01 {
                        pos_mask |= bit;
                    }
                }
            }
            for (name, value) in &specials {
                add_tag(&mut tags, name);
                if let Some(bit) = stat_bit(name)
                    && seen & bit == 0
                {
                    seen |= bit;
                    if *value > 0.01 {
                        pos_mask |= bit;
                    }
                }
            }
        }

        st.specials = specials;
        st.deltas = deltas;
        st.effect_tags = tags;
        st.pos_mask = pos_mask;

        Some(UnitRecord {
            word_upper: w.to_uppercase(),
            word: w,
            length,
            mask,
            kind,
            scrabble: sc,
            word_value,
            difficulty,
            is_cursed,
            curse_effects,
            harvest_types,
            harvest_resources,
            s: st,
            base: None,
            has_letter_upgrade: false,
        })
    }

    pub fn reset_letter_upgrades(&mut self) {
        if let Some(base) = self.base.as_ref() {
            self.s = (**base).clone();
        }
        self.has_letter_upgrade = false;
    }

    /// Apply in-game letter upgrade bonuses (including duplicate letters) to this unit's stats.
    pub fn apply_letter_upgrades(&mut self, active: &ActiveUpgrades) {
        if self.base.is_none() {
            self.base = Some(Box::new(self.s.clone()));
        }
        let base = self.base.as_ref().unwrap();
        let mut s = (**base).clone();

        let (mut lb_dmg, mut lb_rng, mut lb_arm, mut lb_hp, mut lb_spd, mut lb_hamt, mut lb_hred) =
            (0.0f64, 0.0f64, 0.0f64, 0.0f64, 0.0f64, 0.0f64, 0.0f64);
        let mut lb_specials: Vec<(String, f64)> = Vec::new();
        for (ch, bkey, _tier, val) in active {
            let cnt = self.word.chars().filter(|c| c == ch).count();
            if cnt == 0 {
                continue;
            }
            let total = val * cnt as f64;
            match bkey.as_str() {
                "damage" => lb_dmg += total,
                "range" => lb_rng += total,
                "armor" => lb_arm += total,
                "hp" => lb_hp += total,
                "attack_speed" => lb_spd += total,
                "harvest_amount" => lb_hamt += total,
                "harvest_reduce" => lb_hred += total,
                other => match lb_specials.iter_mut().find(|(k, _)| k == other) {
                    Some(entry) => entry.1 += total,
                    None => lb_specials.push((other.to_string(), total)),
                },
            }
        }

        let mut tags = s.effect_tags.clone();
        let mut pos_mask = s.pos_mask;

        let merge_specials = |base_specials: &[(String, f64)], tags: &mut Vec<String>, pos_mask: &mut u32| {
            let mut sp: Vec<(String, f64)> = Vec::new();
            for (k, v) in base_specials {
                match sp.iter_mut().find(|(n, _)| n == k) {
                    Some(e) => e.1 = *v,
                    None => sp.push((k.clone(), *v)),
                }
            }
            for (name, val) in &lb_specials {
                let idx = match sp.iter().position(|(n, _)| n == name) {
                    Some(i) => {
                        sp[i].1 += val;
                        i
                    }
                    None => {
                        sp.push((name.clone(), *val));
                        sp.len() - 1
                    }
                };
                add_tag(tags, name);
                if let Some(bit) = stat_bit(name)
                    && sp[idx].1 > 0.01
                {
                    *pos_mask |= bit;
                }
            }
            sp
        };

        match self.kind {
            Kind::Tower => {
                if lb_dmg != 0.0 {
                    let d = s.damage.unwrap_or(td::DAMAGE) + lb_dmg;
                    s.damage = Some(d);
                    if d > TOWER_DMG_POS {
                        add_tag(&mut tags, "damage");
                        pos_mask |= BIT_DAMAGE;
                    }
                }
                if lb_rng != 0.0 {
                    let r = s.range.unwrap_or(td::RANGE) + lb_rng;
                    s.range = Some(r);
                    if r > TOWER_RNG_POS {
                        add_tag(&mut tags, "range");
                        pos_mask |= BIT_RANGE;
                    }
                }
                if lb_spd != 0.0 {
                    let spd = s.attack_speed.unwrap_or(td::ATTACK_SPEED) + lb_spd;
                    s.attack_speed = Some(spd);
                    s.attacks_per_second = Some(attacks_per_second(spd));
                    if spd > TOWER_SPD_POS {
                        add_tag(&mut tags, "attack_speed");
                        pos_mask |= BIT_ATTACK_SPEED;
                    }
                }
                if lb_hp != 0.0 {
                    let hp = s.health.unwrap_or(td::HEALTH) + lb_hp;
                    s.health = Some(hp);
                    if hp > TOWER_HP_POS {
                        pos_mask |= BIT_TOUGHNESS;
                        if hp > TOWER_HP_TAG {
                            add_tag(&mut tags, "toughness");
                        }
                    }
                }
                if lb_arm != 0.0 {
                    let a = s.armor.unwrap_or(td::ARMOR) + lb_arm;
                    s.armor = Some(a);
                    if a > TOWER_ARM_POS {
                        add_tag(&mut tags, "armor");
                        pos_mask |= BIT_ARMOR;
                    }
                }
                if !lb_specials.is_empty() {
                    s.specials = merge_specials(&base.specials, &mut tags, &mut pos_mask);
                }
                if let (Some(d), Some(aps)) = (s.damage, s.attacks_per_second) {
                    let dps = d * aps * (1.1 + 0.007 * first_special(&s.specials, "crit").unwrap_or(0.0));
                    s.dps = Some(dps);
                    if dps > TOWER_DPS_POS {
                        pos_mask |= BIT_DPS;
                    }
                }
            }
            Kind::Harvester => {
                if lb_hp != 0.0 {
                    let hp = s.health.unwrap_or(hd::HEALTH) + lb_hp;
                    s.health = Some(hp);
                    if hp > HARV_HP_POS {
                        pos_mask |= BIT_TOUGHNESS;
                        if hp > HARV_HP_TAG {
                            add_tag(&mut tags, "toughness");
                        }
                    }
                }
                if lb_arm != 0.0 {
                    let a = s.armor.unwrap_or(0.0) + lb_arm;
                    s.armor = Some(a);
                    if a > 0.01 {
                        add_tag(&mut tags, "armor");
                        pos_mask |= BIT_ARMOR;
                    }
                }
                if lb_rng != 0.0 {
                    let r = s.harvest_range.unwrap_or(hd::HARVEST_RANGE) + lb_rng;
                    s.harvest_range = Some(r);
                    if r > HARV_RNG_POS {
                        add_tag(&mut tags, "range");
                        pos_mask |= BIT_RANGE;
                    }
                }
                if lb_hamt != 0.0 {
                    let amt = s.harvest_amount.unwrap_or(hd::HARVEST_AMOUNT) + lb_hamt;
                    s.harvest_amount = Some(amt);
                    if amt > HARV_AMT_POS {
                        add_tag(&mut tags, "harvest_amount");
                        pos_mask |= BIT_HARVEST_AMOUNT;
                    }
                }
                if lb_hred != 0.0 {
                    let base_int = s.harvest_interval.unwrap_or(hd::HARVEST_INTERVAL);
                    let hi = (base_int - lb_hred).max(0.3);
                    s.harvest_interval = Some(hi);
                    let speed = 1.0 / hi;
                    s.harvest_speed = Some(speed);
                    if speed > HARV_SPD_POS {
                        pos_mask |= BIT_HARVEST_SPEED;
                    }
                    if hi < HARV_INT_TAG {
                        add_tag(&mut tags, "harvest_speed");
                    }
                }
                if (lb_hamt != 0.0 || lb_hred != 0.0)
                    && let (Some(amt), Some(hi)) = (s.harvest_amount, s.harvest_interval)
                    && hi > 0.0
                {
                    s.harvest_rate = Some(amt / hi);
                }
                if !lb_specials.is_empty() {
                    s.specials = merge_specials(&base.specials, &mut tags, &mut pos_mask);
                }
            }
            Kind::Mod => {
                let mut add_entries: Vec<(String, &str, f64)> = Vec::new();
                for (stat, val) in [
                    ("damage", lb_dmg),
                    ("range", lb_rng),
                    ("armor", lb_arm),
                    ("toughness", lb_hp),
                    ("attack_speed", lb_spd),
                    ("harvest_amount", lb_hamt),
                ] {
                    if val != 0.0 {
                        add_entries.push((stat.to_string(), "add", val));
                    }
                }
                if lb_hred != 0.0 {
                    add_entries.push(("harvest_reduce".to_string(), "reduce", lb_hred));
                }
                for (name, val) in &lb_specials {
                    add_entries.push((name.clone(), "add", *val));
                }
                if !add_entries.is_empty() {
                    let mut merged: Vec<(String, String, f64)> = base.deltas.clone();
                    for (stat, op, val) in add_entries {
                        let found = merged.iter_mut().find(|row| {
                            let rop = row.1.to_lowercase();
                            row.0 == stat
                                && (rop == "add" || rop == "grant" || rop == "reduce")
                                && ((rop == "reduce") == (op == "reduce"))
                        });
                        match found {
                            Some(row) => row.2 += val,
                            None => merged.push((stat.clone(), op.to_string(), val)),
                        }
                        add_tag(&mut tags, &stat);
                        let bit_key = if stat == "harvest_reduce" { "harvest_speed" } else { stat.as_str() };
                        if let Some(bit) = stat_bit(bit_key)
                            && val > 0.01
                        {
                            pos_mask |= bit;
                        }
                    }
                    s.deltas = merged;
                }
            }
        }

        s.effect_tags = tags;
        s.pos_mask = pos_mask;
        self.s = s;
        self.has_letter_upgrade = true;
    }

    fn special_val(&self, name: &str) -> Option<f64> {
        first_special(&self.s.specials, name)
    }

    pub fn delta_val(&self, stat: &str) -> Option<f64> {
        self.s.deltas.iter().find(|(s, _, _)| s == stat).map(|(_, _, v)| *v)
    }

    fn base_stat_change(&self, key: &str) -> Option<f64> {
        let s = &self.s;
        match self.kind {
            Kind::Tower => match key {
                "damage" => s.damage.map(|v| v - td::DAMAGE),
                "dps" => s.dps.map(|v| v - td::DPS),
                "attack_speed" => s.attack_speed.map(|v| v - td::ATTACK_SPEED),
                "toughness" | "health" => s.health.map(|v| v - td::HEALTH),
                "armor" => s.armor.map(|v| v - td::ARMOR),
                "range" => s.range.map(|v| v - td::RANGE),
                _ => None,
            },
            Kind::Harvester => match key {
                "toughness" | "health" => s.health.map(|v| v - hd::HEALTH),
                "armor" => s.armor,
                "range" => s.harvest_range.map(|v| v - hd::HARVEST_RANGE),
                "harvest_amount" => s.harvest_amount.map(|v| v - hd::HARVEST_AMOUNT),
                "harvest_speed" => s.harvest_speed.map(|v| v - 1.0 / hd::HARVEST_INTERVAL),
                _ => None,
            },
            Kind::Mod => None,
        }
    }

    /// Positive stat improvement for the filter chips, if present.
    pub fn positive_stat_change(&self, key: &str) -> Option<f64> {
        if key == "curse" {
            return if self.is_cursed { Some(1.0) } else { None };
        }
        if let Some(change) = self.base_stat_change(key) {
            return if change > 0.01 { Some(change) } else { None };
        }
        for (stat, op, value) in &self.s.deltas {
            if stat == key || (key == "harvest_speed" && stat == "harvest_reduce") {
                let change = if op.to_lowercase() == "mult" { value - 1.0 } else { *value };
                return if change > 0.01 { Some(change) } else { None };
            }
        }
        self.special_val(key).filter(|v| *v > 0.01)
    }

    /// Numeric value for stat sorting or preview.
    pub fn stat_value(&self, key: &str) -> Option<f64> {
        let s = &self.s;
        match key {
            "damage" => s.damage.or_else(|| self.delta_val("damage")),
            "dps" => s.dps,
            "attack_speed" => s.attack_speed.or_else(|| self.delta_val("attack_speed")),
            "toughness" | "health" => s.health.or_else(|| self.delta_val("toughness")),
            "armor" => match s.armor {
                Some(a) if a > 0.0 || self.kind == Kind::Tower => Some(a),
                _ => self.delta_val("armor"),
            },
            "range" => s.range.or(s.harvest_range).or_else(|| self.delta_val("range")),
            "harvest_amount" => s.harvest_amount.or_else(|| self.delta_val("harvest_amount")),
            "harvest_speed" => s
                .harvest_speed
                .or_else(|| self.delta_val("harvest_speed"))
                .or_else(|| self.delta_val("harvest_reduce")),
            "harvest_rate" => s.harvest_rate,
            "harvest_types" => self.harvest_types.map(|t| t as f64),
            _ => self.special_val(key).or_else(|| self.delta_val(key)),
        }
    }

    /// Up to 3 preview stats as (value text, label, tone).
    pub fn preview_stats(&self, priority: Option<&str>) -> Vec<Preview> {
        let default = self.default_preview();
        if let Some(key) = priority
            && !matches!(key, "points" | "value" | "alphabetical")
            && let Some(val) = self.stat_value(key)
        {
            let item = self.format_priority_stat(key, val);
            let mut out = vec![item.clone()];
            out.extend(default.into_iter().filter(|x| x.1 != item.1));
            out.truncate(3);
            return out;
        }
        default.into_iter().take(3).collect()
    }

    fn format_priority_stat(&self, key: &str, val: f64) -> Preview {
        let is_mod = self.kind == Kind::Mod;
        let prefix = if is_mod { "+" } else { "" };
        let tone3 = |pos: bool, neg: bool| if pos { "pos" } else if neg { "neg" } else { "neutral" };
        match key {
            "damage" => (format!("{prefix}{}", fmt_f(val, 1)), "Damage".into(), tone3(is_mod || val > 5.01, val < 4.99)),
            "dps" => (fmt_f(val, 1), "DPS".into(), tone3(val > TOWER_DPS_POS, val < td::DPS - 0.01)),
            "attack_speed" => {
                if self.kind == Kind::Tower {
                    let delta = val - td::ATTACK_SPEED;
                    let txt = if delta > 0.0 { format!("+{}", fmt_f(delta, 2)) } else { fmt_f(delta, 2) };
                    (txt, "Attack Speed".into(), tone3(delta > 0.01, delta < -0.01))
                } else {
                    (format!("+{}", fmt_f(val, 2)), "Attack Speed".into(), "pos")
                }
            }
            "toughness" | "health" => {
                if is_mod {
                    (format!("+{}", fmt_f(val, 1)), "HP".into(), "pos")
                } else {
                    let dflt = if self.kind == Kind::Tower { 100.0 } else { 120.0 };
                    (fmt_f(val, 0), "HP".into(), tone3(val > dflt + 0.1, val < dflt - 0.1))
                }
            }
            "armor" => (
                format!("{prefix}{}", fmt_f(val, 1)),
                "Armor".into(),
                tone3(is_mod || val > 1.01, self.kind == Kind::Tower && val < 0.99),
            ),
            "range" => {
                if is_mod {
                    (format!("+{}", fmt_f(val, 2)), "Range".into(), "pos")
                } else {
                    let dflt = if self.kind == Kind::Tower { 4.0 } else { 3.0 };
                    (fmt_f(val, 1), "Range".into(), tone3(val > dflt + 0.01, val < dflt - 0.01))
                }
            }
            "harvest_amount" => (
                format!("{prefix}{}", fmt_f(val, 1)),
                "Harvest Amount".into(),
                tone3(is_mod || val > 2.01, val < 1.99),
            ),
            "harvest_speed" => {
                if self.kind == Kind::Harvester {
                    let base = 1.0 / 3.2;
                    (format!("{}/s", fmt_f(val, 2)), "Harvest Speed".into(), tone3(val > base + 0.01, val < base - 0.01))
                } else if self.delta_val("harvest_speed").is_none() && self.delta_val("harvest_reduce").is_some() {
                    (format!("-{}s", fmt_f(val, 2)), "Harvest Interval".into(), "pos")
                } else {
                    (format!("+{}", fmt_f(val, 2)), "Harvest Speed".into(), "pos")
                }
            }
            "harvest_rate" => {
                let base = 2.0 / 3.2;
                (format!("{}/s", fmt_f(val, 2)), "Harvest Rate".into(), tone3(val > base + 0.01, val < base - 0.01))
            }
            "harvest_types" => (fmt_f(val, 0), "Resource Types".into(), if val > 1.0 { "pos" } else { "neutral" }),
            _ => (format!("+{}", fmt_f(val, 2)), pretty_name(key), "pos"),
        }
    }

    fn default_preview(&self) -> Vec<Preview> {
        let s = &self.s;
        let mut items: Vec<Preview> = Vec::new();
        match self.kind {
            Kind::Tower => {
                for (name, val) in &s.specials {
                    items.push((format!("+{}", fmt_f(*val, 2)), pretty_name(name), "pos"));
                }
                let checks: [(Option<f64>, f64, f64, &str); 5] = [
                    (s.damage, td::DAMAGE, 0.01, "Damage"),
                    (s.attack_speed, td::ATTACK_SPEED, 0.01, "Attack Speed"),
                    (s.range, td::RANGE, 0.01, "Range"),
                    (s.health, td::HEALTH, 0.1, "HP"),
                    (s.armor, td::ARMOR, 0.01, "Armor"),
                ];
                for (val, dflt, eps, lbl) in checks {
                    if let Some(v) = val
                        && v > dflt + eps
                    {
                        let txt = match lbl {
                            "Damage" | "Range" | "Armor" => fmt_f(v, 1),
                            "Attack Speed" => format!("+{}", fmt_f(v - td::ATTACK_SPEED, 2)),
                            _ => fmt_f(v, 0),
                        };
                        items.push((txt, lbl.into(), "pos"));
                    }
                }
                for (val, dflt, eps, lbl) in checks {
                    if let Some(v) = val
                        && v < dflt - eps
                    {
                        let txt = match lbl {
                            "Damage" | "Range" => fmt_f(v, 1),
                            "Attack Speed" => fmt_f(v - td::ATTACK_SPEED, 2),
                            "Armor" => "0".to_string(),
                            _ => fmt_f(v, 0),
                        };
                        items.push((txt, lbl.into(), "neg"));
                    }
                }
                items.truncate(3);
                items
            }
            Kind::Harvester => {
                if !self.harvest_resources.is_empty() {
                    let names: Vec<String> = self.harvest_resources.iter().map(|r| config::title_case(r)).collect();
                    let tone = if self.harvest_resources.len() > 1 { "pos" } else { "neutral" };
                    items.push((names.join("/"), String::new(), tone));
                }
                for (name, val) in &s.specials {
                    items.push((format!("+{}", fmt_f(*val, 2)), pretty_name(name), "pos"));
                }
                if let (Some(amt), Some(hi)) = (s.harvest_amount, s.harvest_interval) {
                    let boosted = amt > hd::HARVEST_AMOUNT + 0.01 || hi < hd::HARVEST_INTERVAL - 0.01;
                    let reduced = amt < hd::HARVEST_AMOUNT - 0.01 || hi > hd::HARVEST_INTERVAL + 0.01;
                    if boosted || reduced {
                        items.push((
                            format!("{}/{}s", fmt_f(amt, 1), fmt_f(hi, 2)),
                            "Harvest".into(),
                            if boosted { "pos" } else { "neg" },
                        ));
                    }
                }
                if items.len() < 3
                    && let Some(r) = s.harvest_range
                    && (r - 3.0).abs() > 0.01
                {
                    items.push((fmt_f(r, 1), "Range".into(), if r > 3.0 { "pos" } else { "neg" }));
                }
                if items.len() < 3
                    && let Some(hp) = s.health
                    && (hp - 120.0).abs() > 0.1
                {
                    items.push((fmt_f(hp, 0), "HP".into(), if hp > 120.0 { "pos" } else { "neg" }));
                }
                if items.len() < 3
                    && let Some(a) = s.armor
                    && a > 0.01
                {
                    items.push((fmt_f(a, 1), "Armor".into(), "pos"));
                }
                items.truncate(3);
                items
            }
            Kind::Mod => {
                if s.deltas.is_empty() {
                    return vec![("—".into(), "No effects".into(), "neutral")];
                }
                s.deltas.iter().take(3).map(|(stat, op, val)| (delta_text(op, *val), pretty_name(stat), "pos")).collect()
            }
        }
    }
}

pub fn delta_text(op: &str, val: f64) -> String {
    match op {
        "mult" => format!("×{}", fmt_f(val, 3)),
        "reduce" => format!("-{}s", fmt_f(val, 2)),
        _ => format!("+{}", fmt_f(val, 2)),
    }
}

pub fn first_special(specials: &[(String, f64)], name: &str) -> Option<f64> {
    specials.iter().find(|(n, _)| n == name).map(|(_, v)| *v)
}

fn attacks_per_second(attack_speed: f64) -> f64 {
    (attack_speed.max(0.01).min(f64::INFINITY) / 2.0).powf(0.78)
}

/// Tone of a stat compared with its default.
pub fn cmp_tone(val: Option<f64>, default: f64) -> &'static str {
    match val {
        None => "neutral",
        Some(v) if v > default + 0.01 => "pos",
        Some(v) if v < default - 0.01 => "neg",
        _ => "neutral",
    }
}

/// Lookup of a word's letter counts: `counts[i]` = occurrences of letter `a + i`.
pub fn letter_counts(word: &str) -> [u8; 26] {
    let mut c = [0u8; 26];
    for ch in word.chars() {
        if ch.is_ascii_lowercase() {
            c[(ch as u8 - b'a') as usize] = c[(ch as u8 - b'a') as usize].saturating_add(1);
        }
    }
    c
}
