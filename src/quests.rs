//! Level quests: rules mirror the game's Quests class (SticksAndStones.Sim.Quests).
//!
//! Each level has one major quest and two minor quests. Word quests can be checked
//! against a word, so the finder flags matching words; board quests are reminders.

use crate::config::{fmt_f, html_escape};
use crate::unit::{Kind, UnitRecord};
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use std::collections::{HashMap, HashSet};

pub const QUEST_HIGH_SCORE: i64 = 14;

pub const QUEST_GOAL_WORDS: [&str; 24] = [
    "elephant", "sandwich", "computer", "mountain", "treasure", "dinosaur", "umbrella", "hospital", "building",
    "children", "birthday", "keyboard", "painting", "vacation", "daughter", "shoulder", "magazine", "princess",
    "tomorrow", "football", "sunshine", "airplane", "notebook", "lighting",
];

pub const SLOT_NAMES: [&str; 3] = ["MAJOR QUEST", "MINOR QUEST 1", "MINOR QUEST 2"];
pub const SLOT_TAGS: [&str; 3] = ["MAJOR", "Q1", "Q2"];
/// (flag background, text color) per slot.
pub const SLOT_COLORS: [(&str, &str); 3] = [("#FF8E12", "#C25E00"), ("#1565C0", "#1565C0"), ("#2E7D32", "#2E7D32")];

#[derive(Clone, Debug, Default, Serialize, Deserialize, PartialEq)]
#[serde(default)]
pub struct QuestSlot {
    pub kind: String,
    pub letter: String,
    pub goal: String,
    pub def_query: String,
    pub def_len: String,
    pub pick: String,
    pub done: bool,
    pub reward: String,
}

impl QuestSlot {
    pub fn from_json(raw: &Value, slot: usize) -> QuestSlot {
        let Some(o) = raw.as_object() else { return QuestSlot::default() };
        let s = |k: &str| o.get(k).and_then(Value::as_str).unwrap_or("").to_string();
        let mut q = QuestSlot {
            kind: s("kind"),
            letter: s("letter"),
            goal: s("goal"),
            def_query: s("def_query"),
            def_len: s("def_len"),
            pick: s("pick"),
            done: o.get("done").is_some_and(truthy),
            reward: s("reward"),
        };
        let ok = quest_kind(&q.kind).is_some_and(|d| d.major == (slot == 0));
        if !ok {
            q.kind.clear();
        }
        q
    }

    pub fn to_json(&self) -> Value {
        json!({
            "kind": self.kind, "letter": self.letter, "goal": self.goal, "def_query": self.def_query,
            "def_len": self.def_len, "pick": self.pick, "done": self.done, "reward": self.reward,
        })
    }
}

fn truthy(v: &Value) -> bool {
    match v {
        Value::Null => false,
        Value::Bool(b) => *b,
        Value::Number(n) => n.as_f64().is_some_and(|x| x != 0.0),
        Value::String(s) => !s.is_empty(),
        Value::Array(a) => !a.is_empty(),
        Value::Object(o) => !o.is_empty(),
    }
}

#[derive(Clone, Copy, Debug)]
pub enum Test {
    UseLetter,
    MinLen(usize),
    ExactLen(usize),
    Cursed,
    RackClear,
    TripleLetter,
    QuadLetter,
    TwoPair,
    HighScore,
    YOnlyVowel,
    VowelHeavy,
    Bookended,
    Palindrome,
    SpecificWord,
    Definition,
    Board,
}

pub struct QuestKind {
    pub id: &'static str,
    pub label: String,
    pub target: i64,
    pub desc: String,
    pub major: bool,
    pub pool: &'static str,
    pub test: Test,
}

impl QuestKind {
    pub fn board(&self) -> bool {
        matches!(self.test, Test::Board)
    }

    pub fn title(&self, q: &QuestSlot) -> String {
        match self.test {
            Test::UseLetter => {
                let l = if q.letter.is_empty() { "…".to_string() } else { format!("{}s", q.letter) };
                format!("USE {} {l}", self.target)
            }
            Test::SpecificWord => {
                if q.goal.is_empty() { "MAKE '…'".into() } else { format!("MAKE '{}'", q.goal.to_uppercase()) }
            }
            _ => self.label.clone(),
        }
    }

    pub fn flag(&self, rec: &UnitRecord, q: &QuestSlot) -> String {
        if let Test::UseLetter = self.test {
            let l = q.letter.to_lowercase();
            let n = if l.is_empty() { 0 } else { rec.word.matches(l.as_str()).count() };
            if n > 1 {
                return format!("×{n}");
            }
        }
        String::new()
    }
}

fn max_repeat(word: &str) -> usize {
    let mut c: HashMap<char, usize> = HashMap::new();
    for ch in word.chars() {
        *c.entry(ch).or_default() += 1;
    }
    c.values().copied().max().unwrap_or(0)
}

fn pair_count(word: &str) -> usize {
    let mut c: HashMap<char, usize> = HashMap::new();
    for ch in word.chars() {
        *c.entry(ch).or_default() += 1;
    }
    c.values().filter(|n| **n >= 2).count()
}

fn consonant_count(word: &str) -> usize {
    word.chars().filter(|c| c.is_ascii_lowercase() && !"aeiouy".contains(*c)).count()
}

fn y_only_vowel(word: &str) -> bool {
    word.contains('y') && !word.chars().any(|c| "aeiou".contains(c))
}

fn palindrome(word: &str) -> bool {
    word.chars().count() > 1 && word.chars().eq(word.chars().rev())
}

fn use_letter(id: &'static str, target: i64, pool: &'static str, tier: &str) -> QuestKind {
    let spaced: Vec<String> = pool.chars().map(|c| c.to_string()).collect();
    let spaced = spaced.join(" ");
    QuestKind {
        id,
        label: format!("USE {target} {tier} LETTERS ({spaced})"),
        target,
        desc: format!("Use {target} tiles of the chosen letter in completed words. The game picks the letter from {spaced}."),
        major: true,
        pool,
        test: Test::UseLetter,
    }
}

fn q(id: &'static str, major: bool, target: i64, label: &str, desc: &str, test: Test) -> QuestKind {
    QuestKind { id, label: label.into(), target, desc: desc.into(), major, pool: "", test }
}

pub fn quest_kinds() -> &'static [QuestKind] {
    static KINDS: std::sync::OnceLock<Vec<QuestKind>> = std::sync::OnceLock::new();
    KINDS.get_or_init(|| {
        use Test::*;
        vec![
            use_letter("UseLetterRare", 3, "QXJZ", "RARE"),
            use_letter("UseLetterHigh", 5, "FHVWYK", "HIGH"),
            use_letter("UseLetterMid", 7, "DGBCMP", "MID"),
            use_letter("UseLetterCommon", 12, "AEIOULNSTR", "COMMON"),
            q("Words7Plus", true, 5, "5 WORDS OF 7+ LETTERS", "Make words of 7 or more letters.", MinLen(7)),
            q("Words8Plus", true, 3, "3 WORDS OF 8+ LETTERS", "Make words of 8 or more letters.", MinLen(8)),
            q("WordsExactly3", true, 15, "15 THREE-LETTER WORDS", "Make words of exactly 3 letters.", ExactLen(3)),
            q("WordsExactly4", true, 12, "12 FOUR-LETTER WORDS", "Make words of exactly 4 letters.", ExactLen(4)),
            q("WordsExactly5", true, 10, "10 FIVE-LETTER WORDS", "Make words of exactly 5 letters.", ExactLen(5)),
            q("WordsExactly6", true, 7, "7 SIX-LETTER WORDS", "Make words of exactly 6 letters.", ExactLen(6)),
            q("WordsExactly7", true, 4, "4 SEVEN-LETTER WORDS", "Make words of exactly 7 letters.", ExactLen(7)),
            q("Word12Plus", true, 1, "A 12+ LETTER WORD", "Make a word of 12 or more letters.", MinLen(12)),
            q("CursedWordsMade", true, 6, "6 CURSED WORDS", "Make cursed words.", Cursed),
            q(
                "RackClears",
                true,
                5,
                "5 RACK CLEARS",
                "Use every letter on your rack. Flags words that use all your available letters.",
                RackClear,
            ),
            q("MetaWord8Plus", true, 1, "AN 8+ LETTER META WORD", "Spell a meta word of 8+ letters with your buildings.", Board),
            q("BuildingsDestroyed", true, 13, "13 BUILDINGS DESTROYED", "Have buildings destroyed by the enemy (deleting doesn't count).", Board),
            q("MineNodes", true, 3, "MINE OUT 3 NODES", "Mine resource nodes down to 0.", Board),
            q("HoldWood", true, 1250, "HOLD 1250 WOOD", "Have this much wood at one time.", Board),
            q("HoldOre", true, 1250, "HOLD 1250 ORE", "Have this much ore at one time.", Board),
            q("HoldCrystal", true, 1000, "HOLD 1000 CRYSTAL", "Have this much crystal at one time.", Board),
            q("ThreeClassBuildings", true, 1, "1 TRIPLE-CLASS BUILDING", "Control a building with 3+ secret classes.", Board),
            q("Word8Plus", false, 1, "AN 8+ LETTER WORD", "Make a word with 8 or more letters.", MinLen(8)),
            q("TripleLetterWords", false, 2, "2 TRIPLE-LETTER WORDS", "Make 2 words that each contain the same letter 3 or more times.", TripleLetter),
            q("QuadLetterWord", false, 1, "A QUADRUPLE LETTER", "Make a word that contains the same letter 4 or more times.", QuadLetter),
            q("TwoPairWords", false, 2, "2 DOUBLE-PAIR WORDS", "Make 2 words that each contain two different letters twice.", TwoPair),
            q(
                "Word15Score",
                false,
                1,
                "A 14+ POINT WORD",
                "Make a word worth 14 or more points across its tiles. Uses the fixed letter values; tile upgrades don't change it.",
                HighScore,
            ),
            q("YOnlyVowel", false, 1, "Y AS THE ONLY VOWEL", "Make a word with no A/E/I/O/U that uses a Y.", YOnlyVowel),
            q("OneConsonant6", false, 1, "A VOWEL-HEAVY WORD", "Make a word of 6+ letters with at most two consonants (Y counts as a vowel).", VowelHeavy),
            q("BeginEndSame", false, 3, "3 BOOKENDED WORDS", "Make 3 words that begin and end with the same letter.", Bookended),
            q("Palindromes", false, 2, "2 PALINDROMES", "Make 2 words that read the same backwards.", Palindrome),
            q(
                "SpecificWord",
                false,
                1,
                "MAKE '…' (8-letter goal word)",
                "Make the given 8-letter word. Pick it below, or leave it on any to flag all 24 possible goal words.",
                SpecificWord,
            ),
            q(
                "DefinitionWord",
                false,
                1,
                "MYSTERY WORD",
                "Make the 4–5 letter word whose definition the game shows. Optionally search the definition below.",
                Definition,
            ),
            q("AllBuildings2Mods", false, 4, "FULLY MODDED", "Control 4 buildings that each hold 2 modifiers.", Board),
            q("ControlThreeSame", false, 3, "3 OF A KIND", "Control 3 copies of the same tower or harvester.", Board),
        ]
    })
}

pub fn quest_kind(id: &str) -> Option<&'static QuestKind> {
    quest_kinds().iter().find(|k| k.id == id)
}

/// Dropdown options for a slot: word quests first, then board quests.
pub fn kind_options(slot: usize) -> Vec<(String, String)> {
    let mut opts = vec![(String::new(), "No quest".to_string())];
    let ids: Vec<&QuestKind> = quest_kinds().iter().filter(|k| k.major == (slot == 0)).collect();
    for k in ids.iter().filter(|k| !k.board()) {
        opts.push((k.id.to_string(), k.label.clone()));
    }
    for k in ids.iter().filter(|k| k.board()) {
        opts.push((k.id.to_string(), format!("{} (board quest)", k.label)));
    }
    opts
}

/// Context for word quest tests: rack size and mystery-word hits per slot.
pub struct QuestCtx<'a> {
    pub rack_len: usize,
    pub mystery_hits: &'a HashMap<usize, HashSet<String>>,
    pub mystery: &'a MysteryDefs,
}

pub fn test_word(kind: &QuestKind, slot: usize, rec: &UnitRecord, q: &QuestSlot, ctx: &QuestCtx) -> bool {
    use Test::*;
    let w = rec.word.as_str();
    match kind.test {
        UseLetter => !q.letter.is_empty() && w.contains(&q.letter.to_lowercase()),
        MinLen(n) => rec.length >= n,
        ExactLen(n) => rec.length == n,
        Cursed => rec.is_cursed,
        RackClear => ctx.rack_len > 0 && rec.length == ctx.rack_len,
        TripleLetter => max_repeat(w) >= 3,
        QuadLetter => max_repeat(w) >= 4,
        TwoPair => pair_count(w) >= 2,
        HighScore => rec.scrabble >= QUEST_HIGH_SCORE,
        YOnlyVowel => y_only_vowel(w),
        VowelHeavy => rec.length >= 6 && consonant_count(w) <= 2,
        Bookended => rec.length > 1 && w.chars().next() == w.chars().last(),
        Palindrome => palindrome(w),
        SpecificWord => {
            if q.goal.is_empty() {
                QUEST_GOAL_WORDS.contains(&w)
            } else {
                w == q.goal
            }
        }
        Definition => {
            if !q.pick.is_empty() {
                return w == q.pick;
            }
            if !q.def_len.is_empty() && q.def_len.parse::<usize>().ok() != Some(rec.length) {
                return false;
            }
            match ctx.mystery_hits.get(&slot) {
                Some(hits) => hits.contains(w),
                None => ctx.mystery.defs.contains_key(w),
            }
        }
        Board => false,
    }
}

/// Slots whose quest can be checked against a word right now.
pub fn active_word_quests(quests: &[QuestSlot]) -> Vec<(usize, &'static QuestKind)> {
    let mut out = Vec::new();
    for (i, q) in quests.iter().enumerate() {
        let Some(d) = quest_kind(&q.kind) else { continue };
        if d.board() || (i == 0 && q.done) {
            continue;
        }
        if !d.pool.is_empty() && q.letter.is_empty() {
            continue;
        }
        out.push((i, d));
    }
    out
}

// ---- Major quest reward: global upgrades ----

/// (key, name, default value, scope, unit). Scope: T = towers, H = harvesters, B = all buildings.
pub const GLOBAL_BUFFS: &[(&str, &str, f64, &str, &str)] = &[
    ("damage", "Damage", 23.25, "T", ""),
    ("range", "Range", 5.75, "B", ""),
    ("armor", "Armor", 11.5, "B", ""),
    ("health", "Health", 205.5, "B", ""),
    ("harvest_amount", "Harvest Amount", 6.0, "H", ""),
    ("harvest_interval", "Harvest Speed", 1.75, "H", "s interval"),
    ("attack_speed", "Attack Speed", 1.5, "T", ""),
    ("splash", "Splash", 2.75, "T", ""),
    ("poison", "Poison", 23.75, "T", ""),
    ("chain", "Chain", 4.75, "T", ""),
    ("multishot", "Multishot", 2.75, "T", ""),
    ("pierce", "Pierce", 3.5, "T", ""),
    ("crit", "Crit", 137.25, "T", "%"),
    ("slow", "Slow", 85.75, "T", ""),
    ("stun", "Stun", 57.25, "T", ""),
    ("knockback", "Knockback", 11.5, "T", ""),
    ("heal_aura", "Heal Aura", 5.5, "B", ""),
    ("slow_aura", "Slow Aura", 6.75, "B", ""),
    ("burn_aura", "Burn Aura", 6.75, "B", ""),
    ("dmg_buff_aura", "Dmg Aura", 4.5, "B", ""),
    ("firerate_buff_aura", "Atk Spd Aura", 4.5, "B", ""),
    ("armor_buff_aura", "Armor Aura", 5.5, "B", ""),
    ("harvest_aura", "Harvest Aura", 6.25, "B", ""),
    ("multi_harvest", "Multi-Harvest", 1.25, "H", ""),
];

pub fn global_buff(key: &str) -> Option<&'static (&'static str, &'static str, f64, &'static str, &'static str)> {
    GLOBAL_BUFFS.iter().find(|b| b.0 == key)
}

pub fn scope_text(scope: &str) -> &'static str {
    match scope {
        "T" => "all towers",
        "H" => "all harvesters",
        _ => "all buildings",
    }
}

fn fmt2(v: f64) -> String {
    let s = format!("{v:.2}");
    s.trim_end_matches('0').trim_end_matches('.').to_string()
}

pub fn boost_text(key: &str, value: f64) -> String {
    let Some(b) = global_buff(key) else { return String::new() };
    if b.4 == "s interval" {
        return format!("−{}s Harvest Interval", fmt2(value));
    }
    format!("+{}{} {}", fmt2(value), if b.4 == "%" { "%" } else { "" }, b.1)
}

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq)]
pub struct Boost {
    pub key: String,
    pub value: f64,
}

/// Totals of the global boosts that apply to a unit of this kind.
pub fn boosts_for(kind: Kind, boosts: &[Boost]) -> Vec<(String, f64)> {
    if boosts.is_empty() || kind == Kind::Mod {
        return Vec::new();
    }
    let mut tot: Vec<(String, f64)> = Vec::new();
    for b in boosts {
        let Some(g) = global_buff(&b.key) else { continue };
        if (g.3 == "T" && kind != Kind::Tower) || (g.3 == "H" && kind != Kind::Harvester) {
            continue;
        }
        match tot.iter_mut().find(|(k, _)| *k == b.key) {
            Some(e) => e.1 += b.value,
            None => tot.push((b.key.clone(), b.value)),
        }
    }
    tot
}

pub fn normalize_boosts(raw: Option<&Value>) -> Vec<Boost> {
    let Some(Value::Array(items)) = raw else { return Vec::new() };
    items
        .iter()
        .filter_map(|b| {
            let key = b.get("key")?.as_str()?;
            global_buff(key)?;
            let value = crate::upgrades::as_num(b.get("value")?)?;
            Some(Boost { key: key.to_string(), value })
        })
        .collect()
}

// ---- Mystery word definitions ----

const DEF_STOP: &[&str] = &[
    "a", "an", "the", "of", "or", "and", "to", "in", "on", "for", "by", "with", "as", "at", "is", "be", "from", "that",
    "which", "who", "its", "it", "this",
];

#[derive(Default)]
pub struct MysteryDefs {
    pub defs: HashMap<String, String>,
}

impl MysteryDefs {
    pub fn from_json(data: &Value) -> MysteryDefs {
        let mut defs = HashMap::new();
        if let Value::Object(m) = data {
            for (k, v) in m {
                let v = match v {
                    Value::String(s) => s.clone(),
                    other => other.to_string(),
                };
                defs.insert(k.to_lowercase(), v);
            }
        }
        MysteryDefs { defs }
    }

    /// Rank answers by how many query words their definition contains.
    pub fn search(&self, query: &str, length: &str) -> Vec<(String, String, f64)> {
        let lower = query.to_lowercase();
        let mut tokens: Vec<String> = Vec::new();
        let mut cur = String::new();
        for ch in lower.chars() {
            if ch.is_ascii_lowercase() || ch.is_ascii_digit() || ch == '\'' {
                cur.push(ch);
            } else if !cur.is_empty() {
                tokens.push(std::mem::take(&mut cur));
            }
        }
        if !cur.is_empty() {
            tokens.push(cur);
        }
        tokens.retain(|t| t.chars().count() > 1 && !DEF_STOP.contains(&t.as_str()));
        if tokens.is_empty() {
            return Vec::new();
        }
        let q_norm = lower.split_whitespace().collect::<Vec<_>>().join(" ");
        let want_len = if length.is_empty() { None } else { length.parse::<usize>().ok() };
        let mut res: Vec<(String, String, f64)> = Vec::new();
        for (word, d) in &self.defs {
            if let Some(n) = want_len
                && word.chars().count() != n
            {
                continue;
            }
            let dl = d.to_lowercase();
            let n = tokens.iter().filter(|t| dl.contains(t.as_str())).count();
            if n == 0 {
                continue;
            }
            let exact = if dl.split_whitespace().collect::<Vec<_>>().join(" ").contains(&q_norm) { 1.0 } else { 0.0 };
            res.push((word.clone(), d.clone(), n as f64 / tokens.len() as f64 + exact));
        }
        res.sort_by(|a, b| b.2.partial_cmp(&a.2).unwrap_or(std::cmp::Ordering::Equal).then_with(|| a.0.cmp(&b.0)));
        let Some(best) = res.first().map(|r| r.2) else { return res };
        let cut = if best >= 1.0 { 1.0 } else { best };
        res.into_iter().filter(|r| r.2 >= cut).take(50).collect()
    }
}

/// HTML table rows for the quest help dialog.
pub fn quest_table_html(major: bool) -> String {
    let mut out = String::new();
    for d in quest_kinds().iter().filter(|k| k.major == major) {
        let finder = if d.board() { "<td class='no'>Board quest</td>" } else { "<td class='yes'>Flags words</td>" };
        out.push_str(&format!(
            "<tr><td>{}</td><td>{}</td><td class='num'>{}</td>{finder}</tr>",
            html_escape(&d.label),
            html_escape(&d.desc),
            thousands(d.target)
        ));
    }
    out
}

pub fn thousands(n: i64) -> String {
    let s = n.abs().to_string();
    let mut out = String::new();
    for (i, ch) in s.chars().enumerate() {
        if i > 0 && (s.len() - i) % 3 == 0 {
            out.push(',');
        }
        out.push(ch);
    }
    if n < 0 { format!("-{out}") } else { out }
}

#[allow(dead_code)]
pub fn fmt_value(v: f64) -> String {
    fmt_f(v, 2)
}
