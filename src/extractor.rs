//! Direct extraction of units, blacklist, cursed towers, semantic bonuses, letter upgrades
//! and the player's dictionary from the Towers of Babble install folder.

use crate::config::scrabble_sum;
use crate::semantic::{self, SemanticConstants, SemanticIndex};
use crate::storage;
use crate::upgrades::{self, UpgradeCatalog};
use serde_json::{json, Value};
use std::collections::{HashMap, HashSet};
use std::path::{Path, PathBuf};
use std::sync::Arc;

const DEFAULT_CURSE_EFFECTS: &[&str] =
    &["base_range", "base_health", "no_healing", "one_mod_slot", "no_nearby_buildings", "no_nearby_resources"];

pub fn clean_folder_path(raw: &str) -> String {
    raw.trim().trim_matches('"').trim_matches('\'').trim().to_string()
}

/// `canonicalize` without the `\\?\` prefix Windows adds.
pub fn resolve(p: &Path) -> PathBuf {
    let c = std::fs::canonicalize(p).unwrap_or_else(|_| p.to_path_buf());
    let s = c.to_string_lossy();
    if let Some(rest) = s.strip_prefix(r"\\?\")
        && !rest.starts_with("UNC\\")
    {
        return PathBuf::from(rest);
    }
    c
}

fn name_is(p: &Path, name: &str) -> bool {
    p.file_name().is_some_and(|n| n.to_string_lossy().eq_ignore_ascii_case(name))
}

/// Resolve a user path to (game root, TowersOfBabble_Data).
/// Accepts the game root, `TowersOfBabble_Data` or `StreamingAssets`.
pub fn resolve_game_data_dir(raw: &str) -> Option<(PathBuf, PathBuf)> {
    let cleaned = clean_folder_path(raw);
    if cleaned.is_empty() {
        return None;
    }
    let mut p = PathBuf::from(&cleaned);
    if !p.exists() {
        return None;
    }
    if p.is_file() {
        p = p.parent()?.to_path_buf();
    }
    let data_dir = p.join("TowersOfBabble_Data");
    if data_dir.join("StreamingAssets").join("units.json").is_file() {
        return Some((resolve(&p), resolve(&data_dir)));
    }
    if p.join("StreamingAssets").join("units.json").is_file() {
        let root = if name_is(&p, "towersofbabble_data") { p.parent().map(Path::to_path_buf).unwrap_or(p.clone()) } else { p.clone() };
        return Some((resolve(&root), resolve(&p)));
    }
    if name_is(&p, "streamingassets") && p.join("units.json").is_file() {
        let data_dir = p.parent()?.to_path_buf();
        let root = if name_is(&data_dir, "towersofbabble_data") {
            data_dir.parent().map(Path::to_path_buf).unwrap_or(data_dir.clone())
        } else {
            data_dir.clone()
        };
        return Some((resolve(&root), resolve(&data_dir)));
    }
    None
}

/// PascalCase -> snake_case ("HarvestAmount" -> "harvest_amount", "DPSBonus" -> "dps_bonus").
pub fn pascal_to_snake(name: &str) -> String {
    let c: Vec<char> = name.chars().collect();
    // (.)([A-Z][a-z]+) -> \1_\2
    let mut s1: Vec<char> = Vec::new();
    let mut i = 0;
    while i < c.len() {
        if c.get(i + 1).is_some_and(|x| x.is_ascii_uppercase()) && c.get(i + 2).is_some_and(|x| x.is_ascii_lowercase()) {
            let mut j = i + 2;
            while j < c.len() && c[j].is_ascii_lowercase() {
                j += 1;
            }
            s1.push(c[i]);
            s1.push('_');
            s1.extend_from_slice(&c[i + 1..j]);
            i = j;
        } else {
            s1.push(c[i]);
            i += 1;
        }
    }
    // ([a-z0-9])([A-Z]) -> \1_\2
    let mut out = String::new();
    let mut i = 0;
    while i < s1.len() {
        if (s1[i].is_ascii_lowercase() || s1[i].is_ascii_digit()) && s1.get(i + 1).is_some_and(|x| x.is_ascii_uppercase()) {
            out.push(s1[i]);
            out.push('_');
            out.push(s1[i + 1]);
            i += 2;
        } else {
            out.push(s1[i]);
            i += 1;
        }
    }
    out.to_lowercase()
}

fn u16_at(d: &[u8], o: usize) -> Option<u32> {
    Some(u16::from_le_bytes(d.get(o..o + 2)?.try_into().ok()?) as u32)
}

fn u32_at(d: &[u8], o: usize) -> Option<u32> {
    Some(u32::from_le_bytes(d.get(o..o + 4)?.try_into().ok()?))
}

/// Read literal const/enum fields of `target_types` straight from a .NET assembly's metadata.
pub fn read_dotnet_constants(dll: &Path, target_types: &[&str]) -> HashMap<String, HashMap<String, Value>> {
    let Ok(data) = std::fs::read(dll) else { return HashMap::new() };
    read_dotnet_constants_bytes(&data, target_types).unwrap_or_default()
}

fn read_dotnet_constants_bytes(data: &[u8], target_types: &[&str]) -> Option<HashMap<String, HashMap<String, Value>>> {
    let pe = u32_at(data, 0x3C)? as usize;
    if data.get(pe..pe + 4)? != b"PE\0\0" {
        return None;
    }
    let num_sections = u16_at(data, pe + 6)? as usize;
    let opt_size = u16_at(data, pe + 20)? as usize;
    let opt = pe + 24;
    let magic = u16_at(data, opt)?;
    let dd = opt + if magic == 0x10B { 96 } else { 112 };
    let cli_rva = u32_at(data, dd + 14 * 8)? as usize;
    if cli_rva == 0 {
        return None;
    }
    let sec_off = opt + opt_size;
    let mut sections = Vec::new();
    for i in 0..num_sections {
        let b = sec_off + i * 40 + 8;
        let (vsize, vaddr, rsize, roff) = (u32_at(data, b)?, u32_at(data, b + 4)?, u32_at(data, b + 8)?, u32_at(data, b + 12)?);
        sections.push((vaddr as usize, vsize.max(rsize) as usize, roff as usize));
    }
    let rva_to_off = |rva: usize| -> Option<usize> {
        sections.iter().find(|(va, sz, _)| *va <= rva && rva < va + sz).map(|(va, _, ro)| ro + (rva - va))
    };
    let md = rva_to_off(u32_at(data, rva_to_off(cli_rva)? + 8)? as usize)?;
    let ver_len = u32_at(data, md + 12)? as usize;
    let streams_off = md + 16 + ver_len + 2;
    let num_streams = u16_at(data, streams_off)? as usize;
    let mut pos = streams_off + 2;
    let mut streams: HashMap<String, usize> = HashMap::new();
    for _ in 0..num_streams {
        let s_off = u32_at(data, pos)? as usize;
        pos += 8;
        let end = pos + data.get(pos..)?.iter().position(|b| *b == 0)?;
        streams.insert(String::from_utf8_lossy(&data[pos..end]).into_owned(), md + s_off);
        pos = (end + 4) & !3;
    }
    let (str_base, blob_base, tilde) = (*streams.get("#Strings")?, *streams.get("#Blob")?, *streams.get("#~")?);
    let read_str = |idx: usize| -> Option<String> {
        let start = str_base + idx;
        let end = start + data.get(start..)?.iter().position(|b| *b == 0)?;
        Some(String::from_utf8_lossy(&data[start..end]).into_owned())
    };
    let read_blob = |idx: usize| -> Option<&[u8]> {
        let p = blob_base + idx;
        let b0 = *data.get(p)? as usize;
        if b0 & 0x80 == 0 {
            return data.get(p + 1..p + 1 + b0);
        }
        if b0 & 0xC0 == 0x80 {
            let ln = ((b0 & 0x3F) << 8) | *data.get(p + 1)? as usize;
            return data.get(p + 2..p + 2 + ln);
        }
        let ln = ((b0 & 0x1F) << 24)
            | ((*data.get(p + 1)? as usize) << 16)
            | ((*data.get(p + 2)? as usize) << 8)
            | *data.get(p + 3)? as usize;
        data.get(p + 4..p + 4 + ln)
    };
    let heap_sizes = *data.get(tilde + 6)?;
    let str_sz = if heap_sizes & 1 != 0 { 4 } else { 2 };
    let guid_sz = if heap_sizes & 2 != 0 { 4 } else { 2 };
    let blob_sz = if heap_sizes & 4 != 0 { 4 } else { 2 };
    let valid = u64::from_le_bytes(data.get(tilde + 8..tilde + 16)?.try_into().ok()?);
    let mut p = tilde + 24;
    let mut rows: HashMap<usize, usize> = HashMap::new();
    for tid in 0..64 {
        if valid & (1u64 << tid) != 0 {
            rows.insert(tid, u32_at(data, p)? as usize);
            p += 4;
        }
    }
    let row = |t: usize| rows.get(&t).copied().unwrap_or(0);
    let idx_sz = |t: usize| if row(t) >= 0x10000 { 4 } else { 2 };
    let coded_sz = |tids: &[usize], bits: u32| {
        if tids.iter().map(|t| row(*t)).max().unwrap_or(0) >= (1usize << (16 - bits)) { 4 } else { 2 }
    };
    let row_sizes: [usize; 12] = [
        2 + str_sz + guid_sz * 3,
        coded_sz(&[0, 0x1A, 0x23, 1], 2) + str_sz * 2,
        4 + str_sz * 2 + coded_sz(&[2, 1, 0x1B], 2) + idx_sz(4) + idx_sz(6),
        idx_sz(4),
        2 + str_sz + blob_sz,
        idx_sz(6),
        4 + 2 + 2 + str_sz + blob_sz + idx_sz(8),
        idx_sz(8),
        2 + 2 + str_sz,
        idx_sz(2) + coded_sz(&[2, 1, 0x1B], 2),
        coded_sz(&[2, 1, 0x1A, 6, 0x1B], 3) + str_sz + blob_sz,
        2 + coded_sz(&[4, 8, 0x17], 2) + blob_sz,
    ];
    let mut table_off: HashMap<usize, usize> = HashMap::new();
    for (tid, size) in row_sizes.iter().enumerate() {
        if let Some(n) = rows.get(&tid) {
            table_off.insert(tid, p);
            p += n * size;
        }
    }
    let read_int = |off: usize, sz: usize| if sz == 4 { u32_at(data, off).map(|x| x as usize) } else { u16_at(data, off).map(|x| x as usize) };

    let (td_off, td_rsz, td_n) = (*table_off.get(&2)?, row_sizes[2], row(2));
    let td_fld_off = 4 + str_sz * 2 + coded_sz(&[2, 1, 0x1B], 2);
    let td_fld_sz = idx_sz(4);
    let mut field_to_type: HashMap<usize, String> = HashMap::new();
    for rid in 1..=td_n {
        let ro = td_off + (rid - 1) * td_rsz;
        let name = read_str(read_int(ro + 4, str_sz)?)?;
        let ns_idx = read_int(ro + 4 + str_sz, str_sz)?;
        let full = if ns_idx != 0 { format!("{}.{name}", read_str(ns_idx)?) } else { name };
        if target_types.contains(&full.as_str()) {
            let f_start = read_int(ro + td_fld_off, td_fld_sz)?;
            let f_end = if rid < td_n { read_int(ro + td_rsz + td_fld_off, td_fld_sz)? } else { row(4) + 1 };
            for frid in f_start..f_end {
                field_to_type.insert(frid, full.clone());
            }
        }
    }
    let (f_off, f_rsz) = (*table_off.get(&4)?, row_sizes[4]);
    let mut field_names: HashMap<usize, String> = HashMap::new();
    for frid in field_to_type.keys() {
        field_names.insert(*frid, read_str(read_int(f_off + (frid - 1) * f_rsz + 2, str_sz)?)?);
    }
    let mut out: HashMap<String, HashMap<String, Value>> =
        target_types.iter().map(|t| (t.to_string(), HashMap::new())).collect();
    let Some(&c_off) = table_off.get(&11) else { return Some(out) };
    let c_rsz = row_sizes[11];
    let c_par_sz = coded_sz(&[4, 8, 0x17], 2);
    for rid in 1..=row(11) {
        let ro = c_off + (rid - 1) * c_rsz;
        let parent = read_int(ro + 2, c_par_sz)?;
        if parent & 3 != 0 {
            continue;
        }
        let frid = parent >> 2;
        let Some(ty) = field_to_type.get(&frid) else { continue };
        let ctype = *data.get(ro)?;
        let blob = read_blob(read_int(ro + 2 + c_par_sz, blob_sz)?)?;
        let val = match ctype {
            0x0C => json!(f32::from_le_bytes(blob.get(..4)?.try_into().ok()?) as f64),
            0x0D => json!(f64::from_le_bytes(blob.get(..8)?.try_into().ok()?)),
            0x08 => json!(i32::from_le_bytes(blob.get(..4)?.try_into().ok()?)),
            0x0E => {
                let units: Vec<u16> = blob.chunks_exact(2).map(|c| u16::from_le_bytes([c[0], c[1]])).collect();
                json!(String::from_utf16(&units).ok()?)
            }
            _ => continue,
        };
        out.get_mut(ty)?.insert(field_names.get(&frid)?.clone(), val);
    }
    Some(out)
}

/// Full cursed tower records from cursed_words.txt and the game's DLL constants.
pub fn build_cursed_units_from_text(text: &str, dll: Option<&Path>) -> Value {
    let mut consts: HashMap<&str, Value> = [
        ("ScrabbleLengthCoef", json!(1.05)),
        ("LengthExp", json!(1.0)),
        ("AnchorWord", json!("sus")),
        ("AnchorValue", json!(35.0)),
        ("CurseExp", json!(0.66)),
        ("CurseBonusScale", json!(1.3)),
    ]
    .into();
    let mut effects: Vec<String> = DEFAULT_CURSE_EFFECTS.iter().map(|s| s.to_string()).collect();
    if let Some(dll) = dll {
        let ex = read_dotnet_constants(dll, &["SticksAndStones.Data.CursedWords", "SticksAndStones.Data.CurseEffect"]);
        if let Some(cw) = ex.get("SticksAndStones.Data.CursedWords") {
            for (k, v) in consts.iter_mut() {
                if let Some(x) = cw.get(*k) {
                    *v = x.clone();
                }
            }
        }
        if let Some(en) = ex.get("SticksAndStones.Data.CurseEffect")
            && !en.is_empty()
        {
            let mut items: Vec<(&String, f64)> = en.iter().map(|(k, v)| (k, v.as_f64().unwrap_or(0.0))).collect();
            items.sort_by(|a, b| a.1.partial_cmp(&b.1).unwrap_or(std::cmp::Ordering::Equal));
            let ordered: Vec<String> = items
                .into_iter()
                .filter(|(n, _)| n.to_lowercase() != "unrolled")
                .map(|(n, _)| match n.as_str() {
                    "BaseRange1" => "base_range".to_string(),
                    "BaseHp1" => "base_health".to_string(),
                    "NoHealing" => "no_healing".to_string(),
                    "OneModSlot" => "one_mod_slot".to_string(),
                    "NoNearbyBuildings" => "no_nearby_buildings".to_string(),
                    "NoNearbyResources" => "no_nearby_resources".to_string(),
                    other => pascal_to_snake(other),
                })
                .collect();
            if !ordered.is_empty() {
                effects = ordered;
            }
        }
    }
    let f = |k: &str| upgrades::as_num(&consts[k]).unwrap_or(0.0);
    let coef = f("ScrabbleLengthCoef");
    let length_exp = f("LengthExp");
    let anchor_word = match &consts["AnchorWord"] {
        Value::String(s) if !s.trim().is_empty() => s.trim().to_lowercase(),
        _ => "sus".to_string(),
    };
    let anchor_value = f("AnchorValue");
    let curse_exp = f("CurseExp");
    let bonus_scale = f("CurseBonusScale");
    let budget_of = |w: &str| coef * scrabble_sum(w) as f64 * (w.chars().count().max(1) as f64).powf(length_exp);
    let anchor_budget = match budget_of(&anchor_word) {
        b if b != 0.0 => b,
        _ => 1.0,
    };
    let base_curse = anchor_value * bonus_scale;
    let mut units = Vec::new();
    let mut seen = HashSet::new();
    for raw in text.lines() {
        let line = raw.trim();
        if line.is_empty() || line.starts_with('#') {
            continue;
        }
        let word = line.to_lowercase();
        if !seen.insert(word.clone()) {
            continue;
        }
        let bud = budget_of(&word);
        let raw_curse = base_curse * (bud / anchor_budget).max(0.01).powf(curse_exp);
        let curse_val = ((raw_curse / 5.0).round_ties_even() as i64 * 5).max(5);
        units.push(json!({
            "word": word,
            "kind": "TOWER",
            "budget": (bud * 10000.0).round_ties_even() / 10000.0,
            "scrabble": scrabble_sum(&word),
            "damage": 5, "range": 4, "attackInterval": 1, "health": 100, "armor": 1,
            "targeting": "nearest",
            "specials": [{"name": "curse", "value": curse_val}],
            "isCursed": true,
            "curseEffects": effects,
        }));
    }
    json!({ "units": units })
}

/// Candidate Unity persistentDataPath folders for Towers of Babble.
pub fn resolve_game_save_dirs(game_data_dir: Option<&Path>) -> Vec<PathBuf> {
    let (mut company, mut product) = ("EHG".to_string(), "TowersOfBabble".to_string());
    if let Some(dir) = game_data_dir
        && let Ok(text) = std::fs::read(dir.join("app.info"))
    {
        let text = String::from_utf8_lossy(&text);
        let lines: Vec<&str> = text.lines().map(str::trim).filter(|l| !l.is_empty()).collect();
        if lines.len() >= 2 {
            company = lines[0].to_string();
            product = lines[1].to_string();
        }
    }
    let home = storage::home_dir();
    let base = if cfg!(windows) {
        home.join("AppData").join("LocalLow")
    } else if cfg!(target_os = "macos") {
        home.join("Library").join("Application Support")
    } else {
        home.join(".config").join("unity3d")
    };
    let mut out = vec![base.join(&company).join(&product)];
    let legacy = base.join("DefaultCompany").join("sticks-and-stones-unity");
    if !out.contains(&legacy) {
        out.push(legacy);
    }
    out
}

/// The player's discovered words (known_words.txt + save.json's sns_unlocked_v1), or None.
pub fn read_game_dictionary_words(game_data_dir: Option<&Path>) -> Option<HashSet<String>> {
    for dir in resolve_game_save_dirs(game_data_dir) {
        let known = dir.join("known_words.txt");
        let save = dir.join("save.json");
        let (has_known, has_save) = (known.is_file(), save.is_file());
        if !has_known && !has_save {
            continue;
        }
        let mut words = HashSet::new();
        let mut readable = false;
        if has_known && let Ok(b) = std::fs::read(&known) {
            for line in String::from_utf8_lossy(&b).lines() {
                let w = line.trim().to_lowercase();
                if !w.is_empty() {
                    words.insert(w);
                }
            }
            readable = true;
        }
        if has_save
            && let Ok(b) = std::fs::read(&save)
            && let Ok(blob) = serde_json::from_str::<Value>(&String::from_utf8_lossy(&b))
            && let Value::Object(o) = &blob
        {
            if let (Some(Value::Array(keys)), Some(Value::Array(values))) = (o.get("keys"), o.get("values")) {
                for (k, v) in keys.iter().zip(values) {
                    if k.as_str() == Some("sns_unlocked_v1")
                        && let Some(v) = v.as_str()
                    {
                        for part in v.split(',') {
                            let w = part.trim().to_lowercase();
                            if !w.is_empty() {
                                words.insert(w);
                            }
                        }
                        break;
                    }
                }
            }
            readable = true;
        }
        if readable {
            return Some(words);
        }
    }
    None
}

pub struct Extracted {
    pub game_root: PathBuf,
    pub units_data: Value,
    pub units_path: PathBuf,
    pub units_size: u64,
    pub blacklist_text: Option<String>,
    pub blacklist_path: PathBuf,
    pub blacklist_size: Option<u64>,
    pub cursed_data: Option<Value>,
    pub cursed_path: PathBuf,
    pub cursed_size: Option<u64>,
    pub semantic_index: Option<Arc<SemanticIndex>>,
    pub upgrade_catalog: Option<UpgradeCatalog>,
    pub dictionary_words: Option<HashSet<String>>,
}

pub fn extract_game_files(raw: &str) -> Result<Extracted, String> {
    let (game_root, data_dir) = resolve_game_data_dir(raw)
        .ok_or_else(|| "Could not find TowersOfBabble_Data\\StreamingAssets\\units.json in that folder.".to_string())?;
    let streaming = data_dir.join("StreamingAssets");
    let dll = data_dir.join("Managed").join("Assembly-CSharp.dll");
    let dll = dll.is_file().then_some(dll);

    let units_path = streaming.join("units.json");
    let units_bytes = std::fs::read(&units_path).map_err(|e| format!("{}: {e}", units_path.display()))?;
    let units_data: Value = serde_json::from_slice(&units_bytes).map_err(|e| format!("units.json: {e}"))?;
    let raw_units = match &units_data {
        Value::Object(o) => o.get("units").cloned().unwrap_or(Value::Null),
        other => other.clone(),
    };
    let Value::Array(raw_units) = raw_units else { return Err("Game units.json contains no unit records.".into()) };
    if raw_units.is_empty() {
        return Err("Game units.json contains no unit records.".into());
    }

    let blacklist_path = streaming.join("blacklist.txt");
    let (blacklist_text, blacklist_size) = match std::fs::read(&blacklist_path) {
        Ok(b) => (Some(String::from_utf8(b.clone()).map_err(|e| format!("blacklist.txt: {e}"))?), Some(b.len() as u64)),
        Err(_) => (None, None),
    };

    let cursed_path = streaming.join("cursed_words.txt");
    let (cursed_data, cursed_size) = match std::fs::read(&cursed_path) {
        Ok(b) => {
            let text = String::from_utf8(b.clone()).map_err(|e| format!("cursed_words.txt: {e}"))?;
            (Some(build_cursed_units_from_text(&text, dll.as_deref())), Some(b.len() as u64))
        }
        Err(_) => (None, None),
    };

    let mut semantic_index = None;
    let resources = data_dir.join("resources.assets");
    if resources.is_file() {
        let mut kinds: HashMap<String, String> = HashMap::new();
        for u in &raw_units {
            if let Some(w) = u.get("word").and_then(Value::as_str) {
                let w = w.trim().to_lowercase();
                if !w.is_empty() {
                    let k = match u.get("kind") {
                        None => "TOWER".to_string(),
                        Some(Value::String(s)) => s.to_uppercase(),
                        Some(other) => other.to_string().to_uppercase(),
                    };
                    kinds.insert(w, k);
                }
            }
        }
        if let Some(Value::Array(cu)) = cursed_data.as_ref().and_then(|c| c.get("units")) {
            for u in cu {
                if let Some(w) = u.get("word").and_then(Value::as_str) {
                    kinds.insert(w.trim().to_lowercase(), "TOWER".into());
                }
            }
        }
        let mut consts = SemanticConstants::default();
        if let Some(dll) = &dll {
            let ex = read_dotnet_constants(dll, &["SticksAndStones.Sim.SemanticBuffs"]);
            if let Some(c) = ex.get("SticksAndStones.Sim.SemanticBuffs") {
                let g = |k: &str, d: f64| c.get(k).and_then(upgrades::as_num).unwrap_or(d);
                consts = SemanticConstants {
                    top_n: g("TopN", 150.0),
                    full_n: g("FullN", 50.0),
                    per_mod_max: g("PerModMax", 0.5),
                    min_fraction: g("MinFraction", 0.6),
                };
            }
        }
        let cached = || storage::cached_semantic_documents();
        match semantic::from_game_assets(&resources, &kinds, &consts, &cached) {
            Ok(idx) => semantic_index = idx,
            Err(e) => eprintln!("Could not extract semantic data from {}: {e}", resources.display()),
        }
    }

    let dictionary_words = read_game_dictionary_words(Some(&data_dir));

    let balance_path = streaming.join("balance.json");
    let gc = dll.as_ref().and_then(|d| {
        read_dotnet_constants(d, &["SticksAndStones.Game.GameController"]).remove("SticksAndStones.Game.GameController")
    });
    let gc = gc.filter(|m| !m.is_empty());
    let mut upgrade_catalog = None;
    if balance_path.is_file() || gc.is_some() {
        let mut bal = None;
        let mut size = None;
        let mut src = "extracted".to_string();
        if let Ok(b) = std::fs::read(&balance_path) {
            match serde_json::from_slice::<Value>(&b) {
                Ok(v) => {
                    bal = Some(v);
                    size = Some(b.len() as u64);
                    src = balance_path.display().to_string();
                }
                Err(e) => eprintln!("Could not extract letter upgrades from {}: {e}", balance_path.display()),
            }
        }
        let data = upgrades::build_upgrades_data(bal.as_ref(), gc.as_ref());
        match UpgradeCatalog::from_json(&data, &src, size) {
            Ok(c) => upgrade_catalog = Some(c),
            Err(e) => eprintln!("Could not build letter upgrades: {e}"),
        }
    }

    Ok(Extracted {
        game_root,
        units_size: units_bytes.len() as u64,
        units_data,
        units_path,
        blacklist_text,
        blacklist_path,
        blacklist_size,
        cursed_data,
        cursed_path,
        cursed_size,
        semantic_index,
        upgrade_catalog,
        dictionary_words,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn snake() {
        assert_eq!(pascal_to_snake("NoNearbyBuildings"), "no_nearby_buildings");
        assert_eq!(pascal_to_snake("BaseHp1"), "base_hp1");
        assert_eq!(pascal_to_snake("HTTPServer"), "http_server");
        assert_eq!(pascal_to_snake("aBcDe"), "a_bc_de");
    }

    #[test]
    fn cursed_from_text() {
        let v = build_cursed_units_from_text("# comment\nSus\nsus\nzzz\n", None);
        let units = v["units"].as_array().unwrap();
        assert_eq!(units.len(), 2);
        assert_eq!(units[0]["word"], "sus");
        assert_eq!(units[0]["specials"][0]["value"], 45);
    }
}
