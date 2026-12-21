//! JSON API used by the web page: search, word details, favorites, quests, upgrades and files.

use crate::app::{App, CleverResult, User};
use crate::config::{
    self, clean_rack, difficulty_color, fmt_f, fmt_num, format_crit_summary, format_file_size, harvester as hd,
    html_escape, pretty_name, resource_colors, stat_bit, tower as td, STAT_FILTERS,
};
use crate::db::Database;
use crate::quests::{
    self, active_word_quests, boost_text, boosts_for, quest_kind, test_word, QuestCtx, QuestKind, QuestSlot, SLOT_COLORS,
    SLOT_NAMES, SLOT_TAGS,
};
use crate::search::{self, SearchParams};
use crate::solver;
use crate::storage;
use crate::unit::{cmp_tone, delta_text, Kind, UnitRecord};
use crate::upgrades::{default_tier, format_buff_value};
use serde::Deserialize;
use serde_json::{json, Map, Value};
use std::collections::{HashMap, HashSet};
use std::sync::Arc;
use std::sync::atomic::Ordering;

pub const PAGE_SIZE: usize = 200;

fn kind_meta(rec: &UnitRecord) -> &'static config::KindMeta {
    if rec.is_cursed {
        return &config::KIND_CURSED;
    }
    match rec.kind {
        Kind::Tower => &config::KIND_TOWER,
        Kind::Harvester => &config::KIND_HARVESTER,
        Kind::Mod => &config::KIND_MOD,
    }
}

fn plural(n: usize, one: &str, many: &str) -> String {
    format!("{} {}", quests::thousands(n as i64), if n == 1 { one } else { many })
}

#[derive(Deserialize, Default, Clone)]
#[serde(default)]
pub struct SearchRequest {
    pub letters: String,
    pub contains: String,
    pub in_order: bool,
    pub exact: bool,
    pub starts: String,
    pub ends: String,
    pub min_len: Option<usize>,
    pub max_len: Option<usize>,
    pub effects: Vec<String>,
    pub effect_any: bool,
    pub kinds: Vec<String>,
    pub two_letter: bool,
    pub clever: bool,
    pub favorites_only: bool,
    pub used_only: bool,
    pub hide_used: bool,
    pub sort_by: String,
    pub sort_mode: String,
    pub descending: bool,
    pub group: bool,
    pub stats: Vec<String>,
    pub limit: Option<usize>,
    pub group_limits: HashMap<String, usize>,
}

impl SearchRequest {
    /// Cache key without the paging fields.
    fn key(&self) -> String {
        let mut c = self.clone();
        c.limit = None;
        c.group_limits.clear();
        let mut kinds = c.kinds.clone();
        kinds.sort();
        let mut stats = c.stats.clone();
        stats.sort();
        format!(
            "{:?}|{:?}|{}|{}|{:?}|{:?}|{:?}|{:?}|{:?}|{:?}|{}|{:?}|{}|{}|{}|{}|{:?}",
            c.letters, c.contains, c.in_order, c.exact, c.starts, c.ends, c.min_len, c.max_len, c.effects,
            c.effect_any, c.two_letter, kinds, c.favorites_only, c.used_only, c.hide_used, c.clever, stats
        )
    }
}

struct Ctx<'a> {
    db: &'a Database,
    user: &'a User,
    active: Vec<(usize, &'static QuestKind)>,
    qctx: QuestCtx<'a>,
}

impl Ctx<'_> {
    fn quest_hits(&self, rec: &UnitRecord) -> Vec<usize> {
        self.active
            .iter()
            .filter(|(i, d)| test_word(d, *i, rec, &self.user.quests[*i], &self.qctx))
            .map(|(i, _)| *i)
            .collect()
    }

    fn title_html(&self, rec: &UnitRecord, color: &str) -> String {
        let active = &self.db.active_upgrades;
        if active.is_empty() || !rec.word.chars().any(|c| active.iter().any(|a| a.0 == c)) {
            return format!("<span style=\"color:{color};\">{}</span>", html_escape(&rec.word_upper));
        }
        let cat = self.db.upgrades.as_ref();
        let mut parts = String::new();
        for ch in rec.word_upper.chars() {
            let lower = ch.to_ascii_lowercase();
            let Some((_, bkey, tier, val)) = active.iter().find(|a| a.0 == lower) else {
                parts.push_str(&html_escape(&ch.to_string()));
                continue;
            };
            let tinfo = cat.map(|c| c.tier_info(*tier)).unwrap_or_else(|| default_tier(*tier));
            let val_str = if cat.is_some() { format_buff_value(bkey, *val) } else { format!("+{}", fmt_f(*val, 2)) };
            let blbl = cat.map(|c| c.buff_label(bkey)).unwrap_or_else(|| pretty_name(bkey));
            let tip = html_escape(&format!("{ch}: {} {blbl} ({val_str})", tinfo.name));
            parts.push_str(&format!(
                "<span class=\"babble-word-upgraded-ch\" style=\"background:{};border-color:{};\" title=\"{tip}\">{}</span>",
                tinfo.color,
                tinfo.border,
                html_escape(&ch.to_string())
            ));
        }
        format!("<span style=\"color:{color};\">{parts}</span>")
    }

    fn card(&self, rec: &UnitRecord, active_stat: Option<&str>, with_preview: bool) -> Value {
        let meta = kind_meta(rec);
        let flags: Vec<Value> = self
            .active
            .iter()
            .filter(|(i, d)| test_word(d, *i, rec, &self.user.quests[*i], &self.qctx))
            .map(|(i, d)| {
                let q = &self.user.quests[*i];
                let text = format!("{} {}", SLOT_TAGS[*i], d.flag(rec, q)).trim().to_string();
                json!({"text": text, "title": d.title(q), "bg": SLOT_COLORS[*i].0})
            })
            .collect();
        let boost = {
            let items = boosts_for(rec.kind, &self.user.boosts);
            if items.is_empty() {
                Value::Null
            } else {
                let text: Vec<String> = items.iter().map(|(k, v)| boost_text(k, *v)).collect();
                json!({"text": text.join(" · "), "noun": if rec.kind == Kind::Tower { "tower" } else { "harvester" }})
            }
        };
        let preview: Vec<Value> = if with_preview {
            rec.preview_stats(active_stat).into_iter().map(|(v, l, t)| json!([v, l, t])).collect()
        } else {
            Vec::new()
        };
        json!({
            "w": rec.word,
            "kind": rec.kind.as_str(),
            "cursed": rec.is_cursed,
            "color": meta.color,
            "display": meta.display,
            "title": self.title_html(rec, meta.color),
            "fav": self.user.favorites.contains(&rec.word),
            "used": self.user.has_used_words() && self.user.used.contains(&rec.word),
            "flags": flags,
            "preview": preview,
            "boost": boost,
            "value": fmt_f(rec.word_value, 1),
            "len": rec.length,
        })
    }
}

fn kinds_of(names: &[String]) -> HashSet<Kind> {
    names.iter().filter_map(|k| Kind::parse(k)).collect()
}

fn mystery_view(app: &App, user: &User, base_words: &HashSet<&str>) -> Value {
    let defs = app.mystery();
    let mut out = Map::new();
    for (i, q) in user.quests.iter().enumerate() {
        if q.kind != "DefinitionWord" {
            continue;
        }
        let v = if !q.pick.is_empty() {
            json!({"pick": {"w": q.pick, "d": defs.defs.get(&q.pick).cloned().unwrap_or_default()}})
        } else if defs.defs.is_empty() {
            json!({"missing": true})
        } else if q.def_query.trim().is_empty() {
            json!({})
        } else {
            let res = user.mystery_results.get(&i).cloned().unwrap_or_default();
            if res.is_empty() {
                json!({"none": true})
            } else {
                let partial = res[0].2 < 1.0;
                let shown: Vec<Value> = res
                    .iter()
                    .take(8)
                    .map(|(w, d, _)| {
                        let short = if d.chars().count() <= 110 { d.clone() } else { format!("{}…", d.chars().take(107).collect::<String>()) };
                        json!({"w": w, "d": short, "makeable": base_words.contains(w.as_str())})
                    })
                    .collect();
                let mut head = if partial { "No exact match; showing the closest".to_string() } else { plural(res.len(), "match", "matches") };
                if res.len() > shown.len() {
                    head.push_str(&format!(" (showing {})", shown.len()));
                }
                head.push_str(". Click one to lock it in.");
                json!({"head": head, "items": shown})
            }
        };
        out.insert(i.to_string(), v);
    }
    Value::Object(out)
}

/// Groups with per-group visible limits: (id, title, total, visible items).
fn paged_groups<T: Clone>(groups: Vec<(String, String, Vec<T>)>, limits: &HashMap<String, usize>) -> Vec<(String, String, usize, Vec<T>)> {
    let gc = groups.len().max(1);
    groups
        .into_iter()
        .map(|(id, title, items)| {
            let total = items.len();
            let vis = limits.get(&id).copied().unwrap_or((PAGE_SIZE / gc).max(1)).min(total);
            (id, title, total, items[..vis].to_vec())
        })
        .collect()
}

pub fn search(app: &App, req: &SearchRequest) -> Value {
    if app.loading.load(Ordering::SeqCst) {
        return json!({"loading": true});
    }
    let user = app.user.lock().unwrap();
    let db = app.db.read().unwrap();
    let all = &db.all;
    let letters = req.letters.as_str();
    let has_rack = !clean_rack(letters).is_empty();
    let ctx = Ctx {
        db: &db,
        user: &user,
        active: active_word_quests(&user.quests),
        qctx: QuestCtx { rack_len: App::rack_len(letters), mystery_hits: &user.mystery_hits, mystery: app.mystery() },
    };
    let empty_counts: Map<String, Value> = STAT_FILTERS.iter().map(|s| (s.0.to_string(), json!(0))).collect();

    if db.units.is_empty() {
        return json!({
            "count_text": if req.clever { "0 combinations found" } else { "0 words loaded" },
            "stat_counts": empty_counts, "quest_counts": [null, null, null], "banner": null,
            "mystery": mystery_view(app, &user, &HashSet::new()), "kind": "empty",
            "empty": ["No matching words found.", "Type letters above and click FIND WORDS, or adjust your filters."],
        });
    }
    if req.clever && !has_rack {
        return json!({
            "count_text": "0 combinations found", "stat_counts": empty_counts, "quest_counts": [null, null, null],
            "banner": null, "mystery": mystery_view(app, &user, &HashSet::new()), "kind": "empty",
            "empty": ["No combinations found.", "Enter available letters and click FIND WORDS."],
        });
    }

    let base_sort_by: &str = if matches!(req.sort_mode.as_str(), "alphabetical" | "length" | "dps") {
        &req.sort_mode
    } else if req.sort_by == "combined_stats" || req.sort_by.is_empty() {
        "points"
    } else {
        &req.sort_by
    };
    let kinds = if req.effects.is_empty() { kinds_of(&req.kinds) } else { [Kind::Harvester].into() };
    let params = SearchParams {
        available_letters: letters,
        starts_with: &req.starts,
        ends_with: &req.ends,
        contains: &req.contains,
        in_order: req.in_order,
        exact_amount: req.exact,
        kind_filters: Some(kinds),
        min_length: req.min_len,
        max_length: req.max_len,
        effect_filters: req.effects.iter().filter(|e| !e.is_empty()).cloned().collect(),
        effect_any: req.effect_any,
        favorites_only: req.favorites_only,
        favorites: Some(&user.favorites),
        used_only: req.used_only,
        hide_used: req.hide_used,
        used_words: Some(&user.used),
        include_two_letter_words: req.two_letter,
    };
    let mut base = search::search_units(all, &db.units, &params);

    // Quests: words per active quest; QUEST WORDS ONLY keeps just those words.
    let mut quest_counts: Vec<Value> = vec![Value::Null; 3];
    for (i, _) in &ctx.active {
        quest_counts[*i] = json!(0);
    }
    let mut hit_n: HashMap<usize, usize> = HashMap::new();
    if !ctx.active.is_empty() {
        let mut counts = [0usize; 3];
        for &i in &base {
            let hits = ctx.quest_hits(&all[i]);
            if !hits.is_empty() {
                hit_n.insert(i, hits.len());
                for s in hits {
                    counts[s] += 1;
                }
            }
        }
        for (i, _) in &ctx.active {
            quest_counts[*i] = json!(counts[*i]);
        }
    }
    let base_words: HashSet<&str> = base.iter().map(|i| all[*i].word.as_str()).collect();
    let mystery = mystery_view(app, &user, &base_words);
    let quest_filtered = !ctx.active.is_empty() && user.quest_only;
    if quest_filtered {
        base.retain(|i| hit_n.contains_key(i));
    }
    let counts = search::stat_counts(all, &base);
    let stat_counts: Map<String, Value> = STAT_FILTERS.iter().enumerate().map(|(i, s)| (s.0.to_string(), json!(counts[i]))).collect();

    let selected: Vec<&str> = STAT_FILTERS.iter().map(|s| s.0).filter(|k| req.stats.iter().any(|s| s == k)).collect();
    let mut matches: Vec<usize>;
    if !selected.is_empty() {
        let req_mask = selected.iter().filter_map(|k| stat_bit(k)).fold(0, |m, b| m | b);
        matches = base.iter().copied().filter(|i| all[*i].s.pos_mask & req_mask == req_mask).collect();
        if !req.clever {
            if selected.len() > 1 && req.sort_by == "combined_stats" && req.sort_mode == "value" {
                sort_combined(all, &mut matches, &base, &selected, req.descending, req.group);
            } else {
                search::sort_results(all, &mut matches, base_sort_by, req.descending, req.group);
            }
        }
    } else if req.clever {
        matches = base.clone();
    } else {
        matches = base.clone();
        search::sort_results(all, &mut matches, base_sort_by, req.descending, req.group);
    }
    if quest_filtered && ctx.active.len() > 1 && !req.group && !req.clever {
        matches.sort_by_key(|i| std::cmp::Reverse(hit_n.get(i).copied().unwrap_or(0)));
    }

    let banner = if has_rack {
        let quests: Vec<Value> = ctx
            .active
            .iter()
            .filter_map(|(i, d)| {
                let q = &user.quests[*i];
                let n = matches.iter().filter(|m| test_word(d, *i, &all[**m], q, &ctx.qctx)).count();
                (n > 0).then(|| {
                    json!({"tag": SLOT_TAGS[*i], "bg": SLOT_COLORS[*i].0, "fg": SLOT_COLORS[*i].1,
                           "text": plural(n, "word", "words"), "title": format!("{}: {}", SLOT_NAMES[*i], d.title(q))})
                })
            })
            .collect();
        let fav = matches.iter().filter(|i| user.favorites.contains(&all[**i].word)).count();
        let cursed = matches.iter().filter(|i| all[**i].is_cursed).count();
        json!({
            "fav": if fav > 0 { Value::from(format!("♥ {} found", plural(fav, "favorite", "favorites"))) } else { Value::Null },
            "fav_n": fav,
            "cursed": if cursed > 0 { Value::from(format!("☠ {}", plural(cursed, "cursed word", "cursed words"))) } else { Value::Null },
            "quests": quests,
        })
    } else {
        Value::Null
    };

    let mut out = json!({
        "stat_counts": stat_counts, "quest_counts": quest_counts, "banner": banner, "mystery": mystery,
    });

    if req.clever {
        let key = format!("{}|{}|{}|{}", db.revision, user.generation, req.key(), if quest_filtered { "q" } else { "" });
        let cached = app.clever_cache.lock().unwrap().iter().find(|(k, _)| *k == key).map(|(_, v)| Arc::clone(v));
        let result = match cached {
            Some(r) => r,
            None => {
                let (combos, truncated) = solver::find_exact_word_combinations(all, &matches, letters, req.two_letter);
                let r = Arc::new(CleverResult { combos, truncated });
                let mut cache = app.clever_cache.lock().unwrap();
                cache.push_front((key, Arc::clone(&r)));
                cache.truncate(6);
                r
            }
        };
        let n = result.combos.len();
        let noun = if n == 1 { "combination" } else { "combinations" };
        out["count_text"] = json!(if result.truncated {
            format!("{}+ {noun} found (limit reached)", quests::thousands(n as i64))
        } else {
            format!("{} {noun} found", quests::thousands(n as i64))
        });
        if n == 0 {
            out["kind"] = json!("empty");
            out["empty"] = json!(["No combinations found.", "No combination uses every available letter."]);
            return out;
        }
        let mut by_wc: Vec<(usize, Vec<&Vec<usize>>)> = Vec::new();
        for c in &result.combos {
            match by_wc.iter_mut().find(|(wc, _)| *wc == c.len()) {
                Some(g) => g.1.push(c),
                None => by_wc.push((c.len(), vec![c])),
            }
        }
        by_wc.sort_by_key(|g| g.0);
        let groups: Vec<(String, String, Vec<&Vec<usize>>)> = by_wc
            .into_iter()
            .map(|(wc, items)| (format!("c{wc}"), format!("{wc} {} PER COMBINATION", if wc == 1 { "WORD" } else { "WORDS" }), items))
            .collect();
        let paged = paged_groups(groups, &req.group_limits);
        out["kind"] = json!("clever");
        out["truncated_note"] = if result.truncated {
            json!(format!(
                "Showing the first {} combinations (shortest word counts first). Add more filters to narrow results.",
                quests::thousands(n as i64)
            ))
        } else {
            Value::Null
        };
        out["noun"] = json!("combinations");
        out["groups"] = Value::Array(
            paged
                .into_iter()
                .map(|(id, title, total, items)| {
                    let items: Vec<Value> = items
                        .iter()
                        .map(|c| {
                            let value: f64 = c.iter().map(|i| all[*i].word_value).sum();
                            json!({"value": fmt_f(value, 1), "words": c.iter().map(|i| ctx.card(&all[*i], None, false)).collect::<Vec<_>>()})
                        })
                        .collect();
                    json!({"id": id, "title": title, "total": total, "items": items})
                })
                .collect(),
        );
        return out;
    }

    let n = matches.len();
    out["count_text"] = json!(format!("{} found", plural(n, "word", "words")));
    if n == 0 {
        out["kind"] = json!("empty");
        out["empty"] = json!(["No matching words found.", "Type letters above and click FIND WORDS, or adjust your filters."]);
        return out;
    }
    let active_stat: Option<&str> = if req.sort_mode == "dps" {
        Some("dps")
    } else if req.sort_mode == "value" && !matches!(req.sort_by.as_str(), "points" | "combined_stats" | "") {
        Some(req.sort_by.as_str())
    } else {
        None
    };
    let exact = clean_rack(letters);
    let valid = if !exact.is_empty() && !exact.contains('?') && !exact.contains('*') {
        matches.iter().copied().find(|i| all[*i].word == exact)
    } else {
        None
    };
    out["valid"] = match valid {
        Some(i) => json!({"text": format!("{} is a valid word", all[i].word_upper), "card": ctx.card(&all[i], active_stat, true)}),
        None => Value::Null,
    };
    let rest: Vec<usize> = matches.iter().copied().filter(|i| Some(*i) != valid).collect();
    out["noun"] = json!("words");
    if req.group {
        let mut groups: Vec<(usize, Vec<usize>)> = Vec::new();
        for i in rest {
            let len = all[i].length;
            match groups.iter_mut().find(|g| g.0 == len) {
                Some(g) => g.1.push(i),
                None => groups.push((len, vec![i])),
            }
        }
        let groups: Vec<(String, String, Vec<usize>)> =
            groups.into_iter().map(|(len, items)| (format!("l{len}"), format!("{len} LETTER WORDS"), items)).collect();
        out["kind"] = json!("groups");
        out["groups"] = Value::Array(
            paged_groups(groups, &req.group_limits)
                .into_iter()
                .map(|(id, title, total, items)| {
                    json!({"id": id, "title": title, "total": total,
                           "items": items.iter().map(|i| ctx.card(&all[*i], active_stat, true)).collect::<Vec<_>>()})
                })
                .collect(),
        );
    } else {
        let limit = req.limit.unwrap_or(PAGE_SIZE);
        let shown = limit.saturating_sub(valid.is_some() as usize).min(rest.len());
        out["kind"] = json!("flat");
        out["total"] = json!(n);
        out["items"] = Value::Array(rest[..shown].iter().map(|i| ctx.card(&all[*i], active_stat, true)).collect());
    }
    out
}

fn sort_combined(all: &[UnitRecord], results: &mut [usize], base: &[usize], keys: &[&str], descending: bool, group: bool) {
    let mut inv: Vec<(&str, f64)> = Vec::new();
    for k in keys {
        let mv = if *k == "curse" {
            if base.iter().any(|i| all[*i].s.pos_mask & config::BIT_CURSE != 0) { 1.0 } else { 0.0 }
        } else {
            let bit = stat_bit(k).unwrap_or(0);
            base.iter()
                .filter(|i| all[**i].s.pos_mask & bit != 0)
                .filter_map(|i| all[*i].positive_stat_change(k))
                .fold(0.0f64, f64::max)
        };
        if mv > 0.0 {
            inv.push((k, 1.0 / mv));
        }
    }
    let score = |i: usize| -> f64 { inv.iter().filter_map(|(k, s)| all[i].positive_stat_change(k).map(|v| v * s)).sum() };
    let scores: HashMap<usize, f64> = results.iter().map(|i| (*i, score(*i))).collect();
    let sign = if descending { -1.0 } else { 1.0 };
    results.sort_by(|a, b| {
        let (ra, rb) = (&all[*a], &all[*b]);
        let len = if !group {
            std::cmp::Ordering::Equal
        } else if descending {
            rb.length.cmp(&ra.length)
        } else {
            ra.length.cmp(&rb.length)
        };
        let sa = sign * scores[a];
        let sb = sign * scores[b];
        len.then(sa.partial_cmp(&sb).unwrap_or(std::cmp::Ordering::Equal))
            .then(rb.word_value.partial_cmp(&ra.word_value).unwrap_or(std::cmp::Ordering::Equal))
            .then_with(|| ra.word.cmp(&rb.word))
    });
}

/// Expanded card details plus semantic bonuses for one word.
pub fn word_details(app: &App, word: &str) -> Value {
    let user = app.user.lock().unwrap();
    let db = app.db.read().unwrap();
    let Some(rec) = db.unit(word) else { return json!({"error": "Unknown word."}) };
    let ctx = Ctx {
        db: &db,
        user: &user,
        active: active_word_quests(&user.quests),
        qctx: QuestCtx { rack_len: 0, mystery_hits: &user.mystery_hits, mystery: app.mystery() },
    };
    let s = &rec.s;
    let specials: Vec<Value> = s
        .specials
        .iter()
        .map(|(n, v)| json!({"v": format!("+{}", fmt_f(*v, 2)), "name": pretty_name(n), "crit": if n == "crit" && rec.kind == Kind::Tower { Value::from(format_crit_summary(*v)) } else { Value::Null }}))
        .collect();
    let difficulty = rec.difficulty.map(|d| json!({"label": d, "color": difficulty_color(d)}));
    let grid = |items: Vec<(&str, String, &str)>| -> Vec<Value> { items.into_iter().map(|(l, v, t)| json!([l, v, t])).collect() };
    let mut out = json!({
        "w": rec.word, "kind": rec.kind.as_str(), "cursed": rec.is_cursed,
        "card": ctx.card(rec, None, false), "specials": specials, "difficulty": difficulty,
    });
    match rec.kind {
        Kind::Tower => {
            out["curse_effects"] = json!(rec.curse_effects.iter().map(|e| pretty_name(e)).collect::<Vec<_>>());
            out["grid_title"] = json!("TOWER STATS");
            out["grid"] = json!(grid(vec![
                ("Damage", fmt_num(s.damage, 2), cmp_tone(s.damage, td::DAMAGE)),
                ("DPS", fmt_num(s.dps, 2), cmp_tone(s.dps, td::DPS)),
                (
                    "Attack Speed",
                    format!("{} ({}/sec)", fmt_num(s.attack_speed, 2), fmt_num(s.attacks_per_second, 2)),
                    cmp_tone(s.attack_speed, td::ATTACK_SPEED)
                ),
                ("Range", fmt_num(s.range, 2), cmp_tone(s.range, td::RANGE)),
                ("HP", fmt_num(s.health, 1), cmp_tone(s.health, td::HEALTH)),
                ("Armor", fmt_num(s.armor, 2), cmp_tone(s.armor, td::ARMOR)),
            ]));
        }
        Kind::Harvester => {
            out["resources"] = json!(rec
                .harvest_resources
                .iter()
                .map(|r| {
                    let (letter, fg, bg) = resource_colors(r);
                    json!({"letter": letter, "fg": fg, "bg": bg, "name": format!("Resource {}", config::title_case(r))})
                })
                .collect::<Vec<_>>());
            let arm = s.armor.unwrap_or(0.0);
            let types = rec.harvest_types.unwrap_or(0);
            out["grid_title"] = json!("HARVESTER STATS");
            out["grid"] = json!(grid(vec![
                ("Harvest Amount", fmt_num(s.harvest_amount, 2), cmp_tone(s.harvest_amount, hd::HARVEST_AMOUNT)),
                (
                    "Harvest Speed",
                    format!("{}/s ({}s)", fmt_num(s.harvest_speed, 2), fmt_num(s.harvest_interval, 3)),
                    cmp_tone(s.harvest_speed, 1.0 / 3.2)
                ),
                ("Harvest Rate", format!("{}/s", fmt_num(s.harvest_rate, 2)), cmp_tone(s.harvest_rate, 2.0 / 3.2)),
                ("Range", fmt_num(s.harvest_range, 2), cmp_tone(s.harvest_range, hd::HARVEST_RANGE)),
                ("Resource Types", types.to_string(), if types > 1 { "pos" } else { "neutral" }),
                ("HP", fmt_num(s.health, 1), cmp_tone(s.health, hd::HEALTH)),
                ("Armor", fmt_f(arm, 2), if arm > 0.01 { "pos" } else { "neutral" }),
            ]));
        }
        Kind::Mod => {
            out["deltas"] = json!(s
                .deltas
                .iter()
                .map(|(stat, op, val)| {
                    let op_lbl = if op.is_empty() { Value::Null } else if op.to_lowercase() == "grant" { json!("add") } else { json!(op) };
                    json!({"v": delta_text(op, *val), "name": pretty_name(stat), "op": op_lbl,
                           "crit": if stat == "crit" { Value::from(format_crit_summary(*val)) } else { Value::Null }})
                })
                .collect::<Vec<_>>());
        }
    }
    // Letter upgrades applied to this word.
    if rec.has_letter_upgrade && !db.active_upgrades.is_empty() {
        let cat = db.upgrades.as_ref();
        let mut seen = HashSet::new();
        let mut chips = Vec::new();
        for ch in rec.word.chars() {
            if !seen.insert(ch) {
                continue;
            }
            let Some((_, bkey, tier, val)) = db.active_upgrades.iter().find(|a| a.0 == ch) else { continue };
            let cnt = rec.word.chars().filter(|c| *c == ch).count();
            let total = val * cnt as f64;
            let tinfo = cat.map(|c| c.tier_info(*tier)).unwrap_or_else(|| default_tier(*tier));
            let val_str = if cat.is_some() { format_buff_value(bkey, total) } else { format!("+{}", fmt_f(total, 2)) };
            let blbl = cat.map(|c| c.buff_label(bkey)).unwrap_or_else(|| pretty_name(bkey));
            let cnt_txt = if cnt > 1 { format!(" ×{cnt}") } else { String::new() };
            chips.push(json!({"text": format!("{}{cnt_txt}: {val_str} {blbl}", ch.to_ascii_uppercase()), "bg": tinfo.color, "border": tinfo.border}));
        }
        if !chips.is_empty() {
            out["upgrades"] = json!(chips);
        }
    }
    // Semantic bonuses.
    if db.semantic.as_ref().is_some_and(|s| s.loaded()) {
        let (matches, ready) = db.semantic_bonuses(rec);
        let is_mod = rec.kind == Kind::Mod;
        let items: Vec<Value> = matches
            .iter()
            .map(|(w, pct)| {
                let color = match db.unit(w) {
                    Some(p) => kind_meta(p).color,
                    None if is_mod => config::KIND_TOWER.color,
                    None => config::KIND_MOD.color,
                };
                json!([w.to_uppercase(), pct, color, w])
            })
            .collect();
        out["semantic"] = json!({"ready": ready, "items": items});
    }
    out
}

pub fn file_status(app: &App) -> Value {
    let user = app.user.lock().unwrap();
    let db = app.db.read().unwrap();
    let st = |ok: bool, size: Option<u64>| match (ok, size) {
        (true, Some(s)) => json!({"text": format_file_size(s), "ok": true}),
        _ => json!({"text": "File not loaded", "ok": false}),
    };
    json!({
        "units": st(!db.source_path.is_empty() && !db.base_records().is_empty(), db.source_size),
        "cursed": st(!db.extra_source_path.is_empty() && db.has_cursed_extra(), db.extra_size),
        "blacklist": st(db.blacklist_loaded, db.blacklist_size),
        "semantic": st(db.semantic.as_ref().is_some_and(|s| s.loaded()), db.semantic_size),
        "upgrades": st(db.upgrades.is_some(), db.upgrades_size),
        "user_data": st(user.loaded, user.size),
    })
}

fn quest_slots_view(user: &User) -> Value {
    Value::Array(
        user.quests
            .iter()
            .enumerate()
            .map(|(i, q)| {
                let d = quest_kind(&q.kind);
                let mut v = q.to_json();
                if let Some(d) = d {
                    v["title"] = json!(d.title(q));
                    v["label"] = json!(d.label);
                    v["desc"] = json!(d.desc);
                    v["board"] = json!(d.board());
                    v["pool"] = json!(d.pool);
                }
                v["slot"] = json!(i);
                v
            })
            .collect(),
    )
}

fn upgrades_view(app: &App) -> Value {
    let sel = app.selections.lock().unwrap().clone();
    let db = app.db.read().unwrap();
    let selections: Map<String, Value> = sel.iter().map(|(c, k, t)| (c.to_string(), json!([k, t]))).collect();
    let Some(cat) = &db.upgrades else { return json!({"loaded": false, "selections": selections}) };
    let tiers: Map<String, Value> = (1..=3).map(|t| (t.to_string(), json!(cat.tier_info(t)))).collect();
    let mut letters = Map::new();
    for ch in 'A'..='Z' {
        let mut buffs = Map::new();
        for b in &cat.buff_types {
            let avail = cat.available_tiers(ch, &b.key);
            let tiers: Vec<Value> = avail
                .iter()
                .map(|t| match cat.value(ch, &b.key, *t) {
                    Some(v) => json!([t, v, format_buff_value(&b.key, v)]),
                    None => json!([t, null, null]),
                })
                .collect();
            buffs.insert(b.key.clone(), Value::Array(tiers));
        }
        letters.insert(ch.to_string(), json!({"pts": cat.letter_scrabble(ch), "buffs": buffs}));
    }
    json!({"loaded": true, "selections": selections, "tiers": tiers, "buff_types": cat.buff_types, "letters": letters})
}

pub fn state(app: &App) -> Value {
    let loading = app.loading.load(Ordering::SeqCst);
    let files = file_status(app);
    let ups = upgrades_view(app);
    let user = app.user.lock().unwrap();
    let db = app.db.read().unwrap();
    json!({
        "loading": loading,
        "has_units": !db.units.is_empty(),
        "max_len": db.max_len,
        "files": files,
        "linked": !db.linked_game_folder.is_empty(),
        "game_folder": user.game_folder,
        "dictionary_url": user.dictionary_url,
        "desktop": app.desktop,
        "used_available": user.has_used_words(),
        "fav_total": user.favorites.len(),
        "quests": quest_slots_view(&user),
        "boosts": user.boosts.iter().map(|b| json!({"key": b.key, "value": b.value, "text": boost_text(&b.key, b.value)})).collect::<Vec<_>>(),
        "quest_only": user.quest_only,
        "quest_collapsed": user.quest_collapsed,
        "upgrades": ups,
    })
}

/// Static tables the page needs once.
pub fn meta() -> Value {
    let kinds = |slot: usize| -> Vec<Value> { quests::kind_options(slot).into_iter().map(|(k, l)| json!([k, l])).collect() };
    json!({
        "stat_filters": STAT_FILTERS.iter().map(|s| json!({"key": s.0, "label": s.1, "bg": s.2, "fg": s.3})).collect::<Vec<_>>(),
        "kind_options": [kinds(0), kinds(1), kinds(2)],
        "goal_words": quests::QUEST_GOAL_WORDS,
        "slot_names": SLOT_NAMES, "slot_tags": SLOT_TAGS,
        "slot_colors": SLOT_COLORS.iter().map(|(a, b)| json!([a, b])).collect::<Vec<_>>(),
        "global_buffs": quests::GLOBAL_BUFFS.iter().map(|b| json!({"key": b.0, "value": b.2, "label": format!("{} ({})", boost_text(b.0, b.2), quests::scope_text(b.3))})).collect::<Vec<_>>(),
        "quest_table_major": quests::quest_table_html(true),
        "quest_table_minor": quests::quest_table_html(false),
        "default_tiers": (1..=3).map(default_tier).collect::<Vec<_>>(),
        "default_dictionary_url": config::DEFAULT_DICTIONARY_URL,
    })
}

// ---- Mutations ----

pub fn toggle_favorite(app: &App, word: &str) -> Value {
    let w = word.trim().to_lowercase();
    if w.is_empty() {
        return json!({"error": "No word."});
    }
    let mut u = app.user.lock().unwrap();
    let is_fav = if u.favorites.remove(&w) {
        false
    } else {
        u.favorites.insert(w.clone());
        true
    };
    match u.save() {
        Ok(()) => json!({"fav": is_fav}),
        Err(e) => {
            u.loaded = false;
            json!({"fav": is_fav, "error": format!("Could not save user data: {e}")})
        }
    }
}

pub fn use_word(app: &App, word: &str) -> Value {
    let w = word.trim().to_lowercase();
    let mut u = app.user.lock().unwrap();
    if !w.is_empty() {
        u.used.insert(w);
        if let Err(e) = u.save() {
            return json!({"used_available": u.has_used_words(), "error": format!("Could not save used word to user data: {e}")});
        }
    }
    json!({"used_available": u.has_used_words()})
}

pub fn set_dictionary(app: &App, raw: &str) -> Value {
    let url = config::normalize_dictionary_url(Some(raw));
    let mut u = app.user.lock().unwrap();
    u.dictionary_url = url.clone();
    match u.save() {
        Ok(()) => json!({"url": url}),
        Err(e) => json!({"url": url, "error": format!("Could not save dictionary link: {e}")}),
    }
}

#[derive(Deserialize)]
pub struct QuestUpdate {
    pub quests: Vec<Value>,
    #[serde(default)]
    pub boosts: Value,
    #[serde(default)]
    pub quest_only: bool,
    #[serde(default)]
    pub collapsed: bool,
}

pub fn set_quests(app: &App, upd: QuestUpdate) -> Value {
    let defs = app.mystery();
    let mut u = app.user.lock().unwrap();
    let mut quests: Vec<QuestSlot> = upd.quests.iter().take(3).enumerate().map(|(i, q)| QuestSlot::from_json(q, i)).collect();
    quests.resize(3, QuestSlot::default());
    u.quests = quests;
    u.boosts = quests::normalize_boosts(Some(&upd.boosts));
    u.quest_only = upd.quest_only;
    u.quest_collapsed = upd.collapsed;
    u.update_mystery(defs);
    let err = u.save().err();
    drop(u);
    let mut st = state(app);
    if let Some(e) = err {
        st["error"] = json!(format!("Could not save quests: {e}"));
    }
    st
}

pub fn set_upgrades(app: &App, sel: &Map<String, Value>) -> Value {
    let mut next: Vec<(char, String, i64)> = Vec::new();
    for (raw, v) in sel {
        let Some(ch) = raw.trim().chars().next().map(|c| c.to_ascii_uppercase()) else { continue };
        if !ch.is_ascii_uppercase() || next.iter().any(|x| x.0 == ch) {
            continue;
        }
        if let Some((k, t)) = parse_sel(v) {
            next.push((ch, k, t));
        }
    }
    *app.selections.lock().unwrap() = next;
    app.apply_selections();
    state(app)
}

fn parse_sel(v: &Value) -> Option<(String, i64)> {
    let a = v.as_array()?;
    Some((a.first()?.as_str()?.to_string(), a.get(1)?.as_i64()?))
}

fn linked_message(app: &App) -> String {
    let db = app.db.read().unwrap();
    let u = app.user.lock().unwrap();
    let cursed = db.extra_records().iter().filter(|r| r.is_cursed).count();
    let synced = if db.last_synced_dictionary_words.is_some() {
        format!(", {} dictionary words synced", quests::thousands(u.used.len() as i64))
    } else {
        String::new()
    };
    format!(
        "Linked game folder: {} units, {} cursed towers, {} blacklisted{synced}",
        quests::thousands(db.units.len() as i64),
        quests::thousands(cursed as i64),
        quests::thousands(db.blacklisted.len() as i64)
    )
}

pub fn link_game_folder(app: &App, raw: &str) -> Value {
    let candidate = crate::extractor::clean_folder_path(raw);
    if candidate.is_empty() {
        return json!({"warning": "Enter or browse to the Towers of Babble folder first."});
    }
    let mut new_db = Database::new();
    new_db.active_upgrades = app.active_upgrades();
    let root = match new_db.load_from_game_folder(&candidate) {
        Ok(r) => r,
        Err(e) => return json!({"error": format!("Could not link game folder: {e}")}),
    };
    let synced = new_db.last_synced_dictionary_words.clone();
    *app.db.write().unwrap() = new_db;
    app.clever_cache.lock().unwrap().clear();
    let err = {
        let mut u = app.user.lock().unwrap();
        u.game_folder = root;
        if let Some(words) = synced {
            u.used = words;
        }
        u.save().err()
    };
    app.apply_selections();
    let mut out = json!({"message": linked_message(app)});
    if let Some(e) = err {
        out["error"] = json!(format!("Could not save linked game folder: {e}"));
    }
    out
}

pub fn unlink_game_folder(app: &App) -> Value {
    let err = {
        let mut u = app.user.lock().unwrap();
        u.game_folder.clear();
        u.save().err()
    };
    app.reload(false);
    app.apply_selections();
    let mut out = json!({"message": "Unlinked game folder (using local game_data folder)"});
    if let Some(e) = err {
        out["error"] = json!(format!("Could not clear linked game folder: {e}"));
    }
    out
}

fn parse_upload_json(raw: &[u8]) -> Result<Value, String> {
    let text = std::str::from_utf8(raw).map_err(|e| e.to_string())?;
    serde_json::from_str(text).map_err(|e| e.to_string())
}

pub fn upload(app: &App, key: &str, name: &str, raw: &[u8]) -> Value {
    let size = Some(raw.len() as u64);
    let result: Result<String, String> = (|| match key {
        "units" => {
            let data = parse_upload_json(raw)?;
            storage::validate_units_json(&data, false)?;
            let mut db = app.db.write().unwrap();
            let count = db.load_data(&data, name, size, true);
            if db.base_records().is_empty() {
                return Err("No word records were found.".into());
            }
            Ok(format!("Loaded {} units from {name}", quests::thousands(count as i64)))
        }
        "cursed" => {
            let text = std::str::from_utf8(raw).map_err(|e| e.to_string())?;
            let data = if name.to_lowercase().ends_with(".txt") {
                crate::extractor::build_cursed_units_from_text(text, None)
            } else {
                serde_json::from_str(text).map_err(|e| e.to_string())?
            };
            storage::validate_units_json(&data, true)?;
            let mut db = app.db.write().unwrap();
            let count = db.load_extra_data(&data, name, size, true);
            Ok(format!("Loaded {} cursed words from {name}", quests::thousands(count as i64)))
        }
        "blacklist" => {
            let text = std::str::from_utf8(raw).map_err(|e| e.to_string())?;
            let mut db = app.db.write().unwrap();
            let count = db.load_blacklist_data(text, size, true);
            Ok(format!(
                "Loaded blacklist with {} entries; {} units remain",
                quests::thousands(db.blacklisted.len() as i64),
                quests::thousands(count as i64)
            ))
        }
        "semantic" => {
            let data = parse_upload_json(raw)?;
            let mut db = app.db.write().unwrap();
            let idx = db.load_semantic_data(&data, name, size)?;
            Ok(format!(
                "Loaded semantic data ({} hosts, {} curated entries) from {name}",
                quests::thousands(idx.host_words.len() as i64),
                quests::thousands(idx.pairs_by_host.len() as i64)
            ))
        }
        "upgrades" => {
            let data = parse_upload_json(raw)?;
            let mut db = app.db.write().unwrap();
            db.load_upgrades_data(&data, name, size)?;
            let cat = db.upgrades.as_ref().unwrap();
            Ok(format!(
                "Loaded letter upgrades ({} letters, {} upgrade types) from {name}",
                cat.letters.len(),
                cat.buff_types.len()
            ))
        }
        "user_data" => {
            let data = storage::normalize_user_data(parse_upload_json(raw)?)?;
            let folder = {
                let mut u = app.user.lock().unwrap();
                u.data = data;
                u.sync_from_data();
                u.size = size;
                u.loaded = true;
                u.update_mystery(app.mystery());
                u.game_folder.clone()
            };
            if !folder.is_empty() {
                let mut new_db = Database::new();
                new_db.active_upgrades = app.active_upgrades();
                if new_db.load_from_game_folder(&folder).is_ok() {
                    let synced = new_db.last_synced_dictionary_words.clone();
                    *app.db.write().unwrap() = new_db;
                    if let Some(words) = synced {
                        app.user.lock().unwrap().used = words;
                    }
                }
            }
            let u = app.user.lock().unwrap();
            Ok(format!(
                "Loaded user data with {} favorites and {} used words from {name}",
                quests::thousands(u.favorites.len() as i64),
                quests::thousands(u.used.len() as i64)
            ))
        }
        _ => Err("Unknown file type.".into()),
    })();
    app.clever_cache.lock().unwrap().clear();
    match result {
        Ok(msg) => {
            app.apply_selections();
            json!({"message": msg})
        }
        Err(e) => {
            let label = match key {
                "units" => "units JSON",
                "cursed" => "cursed words",
                "blacklist" => "blacklist",
                "semantic" => "semantic JSON",
                "upgrades" => "upgrades JSON",
                "user_data" => "user data JSON",
                _ => "file",
            };
            json!({"error": format!("Could not load {label}: {e}"), "failed": key})
        }
    }
}
