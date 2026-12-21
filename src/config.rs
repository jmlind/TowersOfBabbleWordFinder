//! Theme constants, stat metadata and pure formatting helpers.

pub struct KindMeta {
    pub display: &'static str,
    pub color: &'static str,
}

pub const KIND_TOWER: KindMeta = KindMeta { display: "tower", color: "#FF5604" };
pub const KIND_MOD: KindMeta = KindMeta { display: "mod", color: "#e858a8" };
pub const KIND_HARVESTER: KindMeta = KindMeta { display: "harvester", color: "#1E7D32" };
pub const KIND_CURSED: KindMeta = KindMeta { display: "cursed", color: "#6e13be" };

/// (letter, text color, background) per harvester resource.
pub fn resource_colors(res: &str) -> (&'static str, &'static str, &'static str) {
    match res {
        "ore" => ("O", "#303030", "#AAAAAA"),
        "crystal" => ("C", "#1565C0", "#BBDEFB"),
        "wood" => ("W", "#2E7D32", "#C8E6C9"),
        _ => ("?", "#111111", "#CCCCCC"),
    }
}

pub mod tower {
    pub const DAMAGE: f64 = 5.0;
    pub const RANGE: f64 = 4.0;
    pub const ATTACK_SPEED: f64 = 2.0;
    pub const HEALTH: f64 = 100.0;
    pub const ARMOR: f64 = 1.0;
    pub const DPS: f64 = 5.5;
}

pub mod harvester {
    pub const HEALTH: f64 = 120.0;
    pub const HARVEST_AMOUNT: f64 = 2.0;
    pub const HARVEST_INTERVAL: f64 = 3.2;
    pub const HARVEST_RANGE: f64 = 3.0;
}

/// (key, chip label, active background, active text color). The index is the stat's filter bit.
pub const STAT_FILTERS: &[(&str, &str, &str, &str)] = &[
    ("toughness", "HEALTH", "#2A732E", "#FFFFFF"),
    ("armor", "ARMOR", "#835C4F", "#FFFFFF"),
    ("damage", "DAMAGE", "#C22727", "#FFFFFF"),
    ("attack_speed", "ATTACK SPEED", "#9C2ACC", "#FFFFFF"),
    ("range", "RANGE", "#1564BE", "#FFFFFF"),
    ("multishot", "MULTISHOT", "#A44B07", "#FFFFFF"),
    ("splash", "SPLASH", "#155FD2", "#FFFFFF"),
    ("chain", "CHAIN", "#7D6100", "#FFFFFF"),
    ("pierce", "PIERCE", "#C21862", "#FFFFFF"),
    ("crit", "CRIT", "#AC4500", "#FFFFFF"),
    ("poison", "POISON", "#237429", "#FFFFFF"),
    ("slow", "SLOW", "#1564BE", "#FFFFFF"),
    ("stun", "STUN", "#676900", "#FFFFFF"),
    ("knockback", "KNOCKBACK", "#BF1871", "#FFFFFF"),
    ("armor_shred", "SHRED", "#A84800", "#FFFFFF"),
    ("dmg_buff_aura", "DAMAGE AURA", "#C51F1F", "#FFFFFF"),
    ("firerate_buff_aura", "ATTACK SPEED AURA", "#962AD7", "#FFFFFF"),
    ("armor_buff_aura", "ARMOR AURA", "#835C50", "#FFFFFF"),
    ("heal_aura", "HEAL AURA", "#2C732F", "#FFFFFF"),
    ("slow_aura", "SLOW AURA", "#155FD2", "#FFFFFF"),
    ("burn_aura", "BURN AURA", "#C22727", "#FFFFFF"),
    ("harvest_amount", "HARVEST AMOUNT", "#457024", "#FFFFFF"),
    ("harvest_speed", "HARVEST SPEED", "#4E6E2F", "#FFFFFF"),
    ("multi_harvest", "MULTI HARVEST", "#2A732E", "#FFFFFF"),
    ("harvest_aura", "HARVEST AURA", "#237429", "#FFFFFF"),
    ("curse", "CURSE", "#962AD7", "#FFFFFF"),
    ("dps", "DPS", "#B71C1C", "#FFFFFF"),
];

pub fn stat_bit(key: &str) -> Option<u32> {
    STAT_FILTERS.iter().position(|s| s.0 == key).map(|i| 1u32 << i)
}

pub const BIT_TOUGHNESS: u32 = 1 << 0;
pub const BIT_ARMOR: u32 = 1 << 1;
pub const BIT_DAMAGE: u32 = 1 << 2;
pub const BIT_ATTACK_SPEED: u32 = 1 << 3;
pub const BIT_RANGE: u32 = 1 << 4;
pub const BIT_HARVEST_AMOUNT: u32 = 1 << 21;
pub const BIT_HARVEST_SPEED: u32 = 1 << 22;
pub const BIT_CURSE: u32 = 1 << 25;
pub const BIT_DPS: u32 = 1 << 26;

pub fn display_name(key: &str) -> Option<&'static str> {
    Some(match key {
        "curse" => "Curse",
        "damage" => "Damage",
        "dps" => "DPS",
        "dmg_buff_aura" => "Damage Aura",
        "attack_speed" => "Attack Speed",
        "firerate_buff_aura" => "Atk Spd Aura",
        "toughness" | "health" => "HP",
        "heal_aura" => "Heal Aura",
        "armor" => "Armor",
        "armor_buff_aura" => "Armor Aura",
        "crit" => "Crit",
        "range" => "Range",
        "burn" => "Burn",
        "burn_aura" => "Burn Aura",
        "poison" => "Poison",
        "slow" => "Slow",
        "slow_aura" => "Slow Aura",
        "knockback" => "Knockback",
        "stun" => "Stun",
        "multishot" => "Multi Shot",
        "pierce" => "Pierce",
        "armor_shred" => "Shred",
        "splash" => "Splash",
        "chain" => "Chain",
        "res:ore" => "Resource Ore",
        "res:crystal" => "Resource Crystal",
        "res:wood" => "Resource Wood",
        "harvest_amount" => "Harvest Amount",
        "harvest_speed" => "Harvest Speed",
        "harvest_reduce" => "Harvest Interval",
        "harvest_rate" => "Harvest Rate",
        "harvest_types" => "Resource Types",
        "multi_harvest" => "Multi Harvest",
        "harvest_aura" => "Harvest Aura",
        "base_range" => "This tower has base range 1.",
        "base_health" => "This tower has base health 1.",
        "no_healing" => "This tower cannot benefit from any healing.",
        "one_mod_slot" => "This tower can hold only 1 modifier.",
        "no_nearby_buildings" => "Cannot be placed within range of friendly buildings.",
        "no_nearby_resources" => "Cannot be placed within range of resource nodes.",
        _ => return None,
    })
}

/// Title case for ASCII-ish text: upper-case the first letter of each letter run.
pub fn title_case(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    let mut prev_alpha = false;
    for ch in s.chars() {
        if ch.is_alphabetic() {
            if prev_alpha {
                out.extend(ch.to_lowercase());
            } else {
                out.extend(ch.to_uppercase());
            }
            prev_alpha = true;
        } else {
            out.push(ch);
            prev_alpha = false;
        }
    }
    out
}

pub fn pretty_name(key: &str) -> String {
    match display_name(key) {
        Some(name) => name.to_string(),
        None => title_case(&key.replace('_', " ")),
    }
}

pub const SCRABBLE_POINTS: [i64; 26] = [
    1, 3, 3, 2, 1, 4, 2, 4, 1, 8, 5, 1, 3, 1, 1, 3, 10, 1, 1, 1, 1, 4, 4, 8, 4, 10,
];

pub fn scrabble_of(ch: char) -> i64 {
    if ch.is_ascii_lowercase() { SCRABBLE_POINTS[(ch as u8 - b'a') as usize] } else { 0 }
}

pub fn scrabble_sum(word: &str) -> i64 {
    word.chars().map(scrabble_of).sum()
}

pub const DEFAULT_DICTIONARY_URL: &str = "https://onelook.com/?w=";
pub const WORD_VALUE_LENGTH_WEIGHT: f64 = 1.5;

/// Exact thresholds from SticksAndStones.Meta.LevelMods.DifficultyOf & PlayerRank.TierName.
const DIFFICULTY_THRESHOLDS: &[(f64, &str)] = &[
    (13.0, "Normal"),
    (17.0, "Intermediate"),
    (21.0, "Advanced"),
    (26.0, "Hard"),
    (31.0, "Very Hard"),
    (36.0, "Nightmare"),
    (42.0, "Abyssal"),
];

pub fn difficulty_color(label: &str) -> &'static str {
    match label {
        "Normal" => "#2E7D32",
        "Intermediate" => "#1565C0",
        "Advanced" => "#00838F",
        "Hard" => "#E65100",
        "Very Hard" => "#C62828",
        "Nightmare" => "#8E24AA",
        "Abyssal" => "#4A148C",
        "Void" => "#1A1A1A",
        _ => "#111111",
    }
}

/// Exact in-game Word Value formula: Scrabble(word) + 1.5 * len(word).
pub fn compute_word_value(scrabble: i64, length: usize) -> f64 {
    scrabble as f64 + WORD_VALUE_LENGTH_WEIGHT * length as f64
}

pub fn compute_word_difficulty(word_value: f64, is_unit: bool, length: usize, is_cursed: bool) -> Option<&'static str> {
    if is_cursed || length < 3 || !is_unit {
        return None;
    }
    for (cutoff, label) in DIFFICULTY_THRESHOLDS {
        if word_value < *cutoff {
            return Some(label);
        }
    }
    Some("Void")
}

/// Round half to even, like the original data tools.
pub fn py_round(v: f64) -> f64 {
    v.round_ties_even()
}

/// Number text without trailing zeros, "—" for a missing value.
pub fn fmt_num(val: Option<f64>, decimals: usize) -> String {
    match val {
        None => "—".to_string(),
        Some(v) => fmt_f(v, decimals),
    }
}

pub fn fmt_f(v: f64, decimals: usize) -> String {
    if (v - py_round(v)).abs() < 1e-6 {
        return format!("{}", py_round(v) as i64);
    }
    let s = format!("{v:.decimals$}");
    if s.contains('.') {
        s.trim_end_matches('0').trim_end_matches('.').to_string()
    } else {
        s
    }
}

pub fn crit_chance_from_stat(stat: f64) -> f64 {
    0.1 + 0.4 * (stat / 1000.0).clamp(0.0, 1.0)
}

pub fn crit_multiplier_from_stat(stat: f64) -> f64 {
    let chance = crit_chance_from_stat(stat);
    1.0 + (0.1 + 7.0 * stat / 1000.0) / chance
}

pub fn format_crit_summary(stat: f64) -> String {
    format!(
        "{}% x{}",
        fmt_f(crit_chance_from_stat(stat) * 100.0, 0),
        fmt_f(crit_multiplier_from_stat(stat), 1)
    )
}

pub fn normalize_dictionary_url(raw: Option<&str>) -> String {
    let Some(raw) = raw else { return DEFAULT_DICTIONARY_URL.to_string() };
    let cleaned: String = raw.trim().chars().filter(|c| *c != '"' && *c != '\'').collect();
    if cleaned.is_empty() {
        return DEFAULT_DICTIONARY_URL.to_string();
    }
    let lower = cleaned.to_lowercase();
    if lower.starts_with("http://") || lower.starts_with("https://") {
        return cleaned;
    }
    if cleaned.contains("://") || lower.starts_with("javascript:") {
        return DEFAULT_DICTIONARY_URL.to_string();
    }
    format!("https://{cleaned}")
}

pub fn format_file_size(size_bytes: u64) -> String {
    let mut size = size_bytes as f64;
    for unit in ["B", "KB", "MB", "GB"] {
        if size < 1024.0 || unit == "GB" {
            return if unit == "B" { format!("{} {unit}", py_round(size) as i64) } else { format!("{size:.1} {unit}") };
        }
        size /= 1024.0;
    }
    format!("{size:.1} GB")
}

/// Letters (a-z) plus the wildcards `?` and `*`, lowercased.
pub fn clean_rack(s: &str) -> String {
    s.chars()
        .filter_map(|c| {
            let l = c.to_ascii_lowercase();
            if l.is_ascii_lowercase() || c == '?' || c == '*' { Some(l) } else { None }
        })
        .collect()
}

pub fn html_escape(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    for c in s.chars() {
        match c {
            '&' => out.push_str("&amp;"),
            '<' => out.push_str("&lt;"),
            '>' => out.push_str("&gt;"),
            '"' => out.push_str("&quot;"),
            '\'' => out.push_str("&#x27;"),
            _ => out.push(c),
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn fmt_matches_python() {
        assert_eq!(fmt_f(5.0, 2), "5");
        assert_eq!(fmt_f(2.675, 2), "2.67");
        assert_eq!(fmt_f(0.125, 2), "0.12");
        assert_eq!(fmt_f(5.5, 1), "5.5");
        assert_eq!(fmt_f(-0.5, 2), "-0.5");
        assert_eq!(fmt_num(None, 2), "—");
    }

    #[test]
    fn titles() {
        assert_eq!(pretty_name("some_new_stat"), "Some New Stat");
        assert_eq!(pretty_name("toughness"), "HP");
        assert_eq!(title_case("ore"), "Ore");
    }

    #[test]
    fn dictionary_urls() {
        assert_eq!(normalize_dictionary_url(Some("")), DEFAULT_DICTIONARY_URL);
        assert_eq!(normalize_dictionary_url(Some("en.wiktionary.org/wiki/")), "https://en.wiktionary.org/wiki/");
        assert_eq!(normalize_dictionary_url(Some("javascript:alert(1)")), DEFAULT_DICTIONARY_URL);
        assert_eq!(normalize_dictionary_url(Some("ftp://x")), DEFAULT_DICTIONARY_URL);
    }

    #[test]
    fn file_sizes() {
        assert_eq!(format_file_size(512), "512 B");
        assert_eq!(format_file_size(2048), "2.0 KB");
    }
}
