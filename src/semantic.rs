//! Semantic bonus index (Host <-> Mod) from game assets or a standalone semantic.json.

use base64::Engine;
use serde_json::{Map, Value, json};
use sha2::{Digest, Sha256};
use std::collections::{HashMap, HashSet};
use std::io::Read;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, OnceLock};

pub struct Thresholds {
    pub t50_q: Vec<i16>,
    pub t150_q: Vec<i16>,
    pub t50_a: Vec<i16>,
    pub t150_a: Vec<i16>,
}

pub struct SemanticIndex {
    pub pairs_by_host: Vec<(String, Vec<String>)>,
    host_pairs: HashMap<String, usize>,
    pairs_by_mod: HashMap<String, Vec<String>>,
    pub dims: usize,
    pub top_n: usize,
    pub full_n: usize,
    pub per_mod_max: f64,
    pub min_fraction: f64,
    pub vectors_sha256: String,
    pub source_path: String,
    pub source_size_bytes: Option<u64>,
    pub host_words: Vec<String>,
    host_index: HashMap<String, usize>,
    q_words: Vec<String>,
    q_index: HashMap<String, usize>,
    a_words: Vec<String>,
    a_index: HashMap<String, usize>,
    host_vecs: Vec<i8>,
    q_vecs: Vec<i8>,
    a_vecs: Vec<i8>,
    thresholds: OnceLock<Thresholds>,
    computing: AtomicBool,
    host_cache: Mutex<HashMap<String, Arc<Vec<(String, i64)>>>>,
    mod_cache: Mutex<HashMap<String, Arc<Vec<(String, i64)>>>>,
}

fn b64_decompress(encoded: &str) -> Result<Vec<u8>, String> {
    let raw = base64::engine::general_purpose::STANDARD
        .decode(encoded.trim().as_bytes())
        .map_err(|e| format!("bad base64: {e}"))?;
    let mut out = Vec::new();
    flate2::read::ZlibDecoder::new(&raw[..])
        .read_to_end(&mut out)
        .map_err(|e| format!("bad zlib data: {e}"))?;
    Ok(out)
}

fn b64_compress(raw: &[u8]) -> String {
    use std::io::Write;
    let mut enc = flate2::write::ZlibEncoder::new(Vec::new(), flate2::Compression::new(6));
    enc.write_all(raw).ok();
    base64::engine::general_purpose::STANDARD.encode(enc.finish().unwrap_or_default())
}

fn to_i8(b: Vec<u8>) -> Vec<i8> {
    b.into_iter().map(|x| x as i8).collect()
}

fn to_i16(b: &[u8]) -> Vec<i16> {
    b.chunks_exact(2).map(|c| i16::from_le_bytes([c[0], c[1]])).collect()
}

fn dedupe(items: impl Iterator<Item = String>) -> Vec<String> {
    let mut seen = HashSet::new();
    items.filter(|s| seen.insert(s.clone())).collect()
}

fn dot(a: &[i8], b: &[i8]) -> i32 {
    a.iter().zip(b).map(|(x, y)| *x as i32 * *y as i32).sum()
}

pub struct Parts {
    pub pairs_by_host: Vec<(String, Vec<String>)>,
    pub dims: usize,
    pub host_words: Vec<String>,
    pub host_vecs: Vec<i8>,
    pub q_words: Vec<String>,
    pub q_vecs: Vec<i8>,
    pub a_words: Vec<String>,
    pub a_vecs: Vec<i8>,
    pub thresholds: Option<Thresholds>,
    pub vectors_sha256: String,
    pub top_n: usize,
    pub full_n: usize,
    pub per_mod_max: f64,
    pub min_fraction: f64,
    pub source_path: String,
    pub source_size_bytes: Option<u64>,
}

impl SemanticIndex {
    pub fn new(p: Parts) -> Arc<SemanticIndex> {
        let mut pairs_by_mod: HashMap<String, Vec<String>> = HashMap::new();
        for (host, mods) in &p.pairs_by_host {
            for m in mods {
                let hosts = pairs_by_mod.entry(m.clone()).or_default();
                if !hosts.contains(host) {
                    hosts.push(host.clone());
                }
            }
        }
        let index = |words: &[String]| words.iter().enumerate().map(|(i, w)| (w.clone(), i)).collect();
        let dims = p.dims;
        let valid = |words: &[String], vecs: &[i8]| dims > 0 && !words.is_empty() && vecs.len() == words.len() * dims;
        let (host_words, host_vecs) =
            if valid(&p.host_words, &p.host_vecs) { (p.host_words, p.host_vecs) } else { (p.host_words, Vec::new()) };
        let (q_words, q_vecs) = if valid(&p.q_words, &p.q_vecs) { (p.q_words, p.q_vecs) } else { (Vec::new(), Vec::new()) };
        let (a_words, a_vecs) = if valid(&p.a_words, &p.a_vecs) { (p.a_words, p.a_vecs) } else { (Vec::new(), Vec::new()) };

        let thresholds = OnceLock::new();
        if let Some(t) = p.thresholds {
            let n = host_words.len();
            if t.t50_q.len() == n && t.t150_q.len() == n && t.t50_a.len() == n && t.t150_a.len() == n {
                let _ = thresholds.set(t);
            }
        }
        let host_pairs = p.pairs_by_host.iter().enumerate().map(|(i, (h, _))| (h.clone(), i)).collect();
        let idx = Arc::new(SemanticIndex {
            host_pairs,
            pairs_by_host: p.pairs_by_host,
            pairs_by_mod,
            dims,
            top_n: p.top_n,
            full_n: p.full_n,
            per_mod_max: p.per_mod_max,
            min_fraction: p.min_fraction,
            vectors_sha256: p.vectors_sha256,
            source_path: p.source_path,
            source_size_bytes: p.source_size_bytes,
            host_index: index(&host_words),
            q_index: index(&q_words),
            a_index: index(&a_words),
            host_words,
            q_words,
            a_words,
            host_vecs,
            q_vecs,
            a_vecs,
            thresholds,
            computing: AtomicBool::new(false),
            host_cache: Mutex::new(HashMap::new()),
            mod_cache: Mutex::new(HashMap::new()),
        });
        if !idx.thresholds_ready() {
            idx.ensure_thresholds_in_background();
        }
        idx
    }

    pub fn loaded(&self) -> bool {
        !self.pairs_by_host.is_empty() || !self.host_words.is_empty()
    }

    fn has_host_vecs(&self) -> bool {
        !self.host_vecs.is_empty()
    }

    pub fn thresholds_ready(&self) -> bool {
        !self.has_host_vecs() || self.thresholds.get().is_some()
    }

    pub fn ensure_thresholds_in_background(self: &Arc<Self>) {
        if self.thresholds_ready() || self.computing.swap(true, Ordering::SeqCst) {
            return;
        }
        let me = Arc::clone(self);
        std::thread::spawn(move || {
            let t = me.compute_thresholds();
            let _ = me.thresholds.set(t);
            me.mod_cache.lock().unwrap().clear();
        });
    }

    /// Exact Top-FullN and Top-TopN dot-product cutoffs for every host.
    pub fn compute_thresholds(&self) -> Thresholds {
        let n = self.host_words.len();
        let d = self.dims;
        let mut t = Thresholds {
            t50_q: vec![i16::MAX; n],
            t150_q: vec![i16::MAX; n],
            t50_a: vec![i16::MAX; n],
            t150_a: vec![i16::MAX; n],
        };
        let mut scores: Vec<i32> = Vec::new();
        let mut cut = |mods: &[i8], count: usize, h: &[i8], full: &mut i16, top: &mut i16| {
            if count == 0 {
                return;
            }
            scores.clear();
            scores.extend(mods.chunks_exact(d).map(|m| dot(h, m)));
            let k_top = self.top_n.min(count);
            let k_full = self.full_n.min(count);
            if k_top == 0 {
                return;
            }
            scores.sort_unstable();
            *top = scores[count - k_top] as i16;
            *full = scores[count - k_full.max(1)] as i16;
            if k_full == 0 {
                *full = scores[count - 1] as i16;
            }
        };
        for hi in 0..n {
            let h = &self.host_vecs[hi * d..(hi + 1) * d];
            cut(&self.q_vecs, self.q_words.len(), h, &mut t.t50_q[hi], &mut t.t150_q[hi]);
            cut(&self.a_vecs, self.a_words.len(), h, &mut t.t50_a[hi], &mut t.t150_a[hi]);
        }
        t
    }

    fn fraction_for_rank(&self, rank: usize) -> f64 {
        if rank == 0 || rank > self.top_n {
            return 0.0;
        }
        if rank <= self.full_n {
            return 1.0;
        }
        let span = (self.top_n - self.full_n).max(1);
        let t = (rank - self.full_n) as f64 / span as f64;
        1.0 + (self.min_fraction - 1.0) * t
    }

    fn top_mods(&self, host_idx: usize, words: &[String], vecs: &[i8]) -> Vec<(String, i64, i64)> {
        if words.is_empty() || !self.has_host_vecs() {
            return Vec::new();
        }
        let d = self.dims;
        let h = &self.host_vecs[host_idx * d..(host_idx + 1) * d];
        let mut scored: Vec<(i32, &String)> = vecs.chunks_exact(d).map(|m| dot(h, m)).zip(words).collect();
        scored.sort_by(|a, b| b.0.cmp(&a.0).then_with(|| a.1.cmp(b.1)));
        scored.truncate(self.top_n.min(words.len()));
        let max_pct = self.per_mod_max * 100.0;
        scored
            .into_iter()
            .enumerate()
            .map(|(r, (dv, w))| (w.clone(), (self.fraction_for_rank(r + 1) * max_pct).round_ties_even() as i64, dv as i64))
            .collect()
    }

    /// [(mod word, bonus pct)] for a TOWER or HARVESTER word.
    pub fn bonuses_for_host(&self, word: &str, blacklist: &HashSet<String>) -> Vec<(String, i64)> {
        let w = word.trim().to_lowercase();
        if w.is_empty() {
            return Vec::new();
        }
        let cached = self.host_cache.lock().unwrap().get(&w).cloned();
        let list = match cached {
            Some(c) => c,
            None => {
                let mut best: HashMap<String, (i64, i64)> = HashMap::new();
                let max_pct = (self.per_mod_max * 100.0).round_ties_even() as i64;
                if let Some(&pi) = self.host_pairs.get(&w) {
                    for m in &self.pairs_by_host[pi].1 {
                        best.insert(m.clone(), (max_pct, 1 << 30));
                    }
                }
                if let Some(&hi) = self.host_index.get(&w) {
                    for (words, vecs) in [(&self.q_words, &self.q_vecs), (&self.a_words, &self.a_vecs)] {
                        for (mw, pct, dv) in self.top_mods(hi, words, vecs) {
                            let better = match best.get(&mw) {
                                None => true,
                                Some(prev) => pct > prev.0 || (pct == prev.0 && dv > prev.1),
                            };
                            if better {
                                best.insert(mw, (pct, dv));
                            }
                        }
                    }
                }
                let list = Arc::new(order(best));
                let mut cache = self.host_cache.lock().unwrap();
                if cache.len() > 512 {
                    cache.clear();
                }
                cache.insert(w, Arc::clone(&list));
                list
            }
        };
        list.iter().filter(|(m, _)| !blacklist.contains(m)).cloned().collect()
    }

    /// ([(host word, bonus pct)], ready) for a MOD word.
    pub fn bonuses_for_mod(self: &Arc<Self>, word: &str, blacklist: &HashSet<String>) -> (Vec<(String, i64)>, bool) {
        let w = word.trim().to_lowercase();
        if w.is_empty() {
            return (Vec::new(), true);
        }
        let ready = self.thresholds_ready();
        if !ready {
            self.ensure_thresholds_in_background();
        }
        if ready && let Some(c) = self.mod_cache.lock().unwrap().get(&w).cloned() {
            return (c.iter().filter(|(h, _)| !blacklist.contains(h)).cloned().collect(), true);
        }
        let mut best: HashMap<String, (i64, i64)> = HashMap::new();
        let max_pct = (self.per_mod_max * 100.0).round_ties_even() as i64;
        let min_pct = (self.per_mod_max * self.min_fraction * 100.0).round_ties_even() as i64;
        if let Some(hosts) = self.pairs_by_mod.get(&w) {
            for h in hosts {
                best.insert(h.clone(), (max_pct, 1 << 30));
            }
        }
        if ready
            && self.has_host_vecs()
            && let Some(t) = self.thresholds.get()
        {
            let d = self.dims;
            let pick = if let Some(&qi) = self.q_index.get(&w) {
                Some((&self.q_vecs[qi * d..(qi + 1) * d], &t.t50_q, &t.t150_q))
            } else {
                self.a_index.get(&w).map(|&ai| (&self.a_vecs[ai * d..(ai + 1) * d], &t.t50_a, &t.t150_a))
            };
            if let Some((mv, t50, t150)) = pick {
                for (hi, h) in self.host_vecs.chunks_exact(d).enumerate() {
                    let dv = dot(h, mv);
                    let cut150 = t150[hi] as i32;
                    if dv < cut150 {
                        continue;
                    }
                    let cut50 = t50[hi] as i32;
                    let pct = if dv >= cut50 {
                        max_pct
                    } else {
                        let denom = (cut50 - cut150).max(1);
                        let frac = (dv - cut150) as f64 / denom as f64;
                        let v = (min_pct as f64 + (max_pct - min_pct) as f64 * frac).round_ties_even() as i64;
                        v.max(min_pct).min(max_pct)
                    };
                    let hw = &self.host_words[hi];
                    let better = match best.get(hw) {
                        None => true,
                        Some(prev) => pct > prev.0 || (pct == prev.0 && dv as i64 > prev.1),
                    };
                    if better {
                        best.insert(hw.clone(), (pct, dv as i64));
                    }
                }
            }
        }
        let list = Arc::new(order(best));
        if ready {
            let mut cache = self.mod_cache.lock().unwrap();
            if cache.len() > 256 {
                cache.clear();
            }
            cache.insert(w, Arc::clone(&list));
        }
        (list.iter().filter(|(h, _)| !blacklist.contains(h)).cloned().collect(), ready)
    }

    pub fn from_json(data: &Value, source_path: &str, size: Option<u64>) -> Result<Arc<SemanticIndex>, String> {
        let obj = data.as_object().ok_or("Semantic JSON must be an object.")?;
        let raw_pairs = obj.get("pairs");
        if raw_pairs.is_none() && !obj.contains_key("hosts") {
            return Err("Semantic JSON is missing 'pairs' and 'hosts' data.".into());
        }
        let mut pairs: Vec<(String, Vec<String>)> = Vec::new();
        if let Some(Value::Object(map)) = raw_pairs {
            for (h, ms) in map {
                if let Value::Array(ms) = ms {
                    let hk = h.trim().to_lowercase();
                    let vals = dedupe(
                        ms.iter()
                            .map(|m| match m {
                                Value::String(s) => s.trim().to_lowercase(),
                                other => other.to_string().trim().to_lowercase(),
                            })
                            .filter(|m| !m.is_empty()),
                    );
                    if !hk.is_empty() && !vals.is_empty() {
                        set_pair(&mut pairs, hk, vals);
                    }
                }
            }
        }
        let words_of = |o: &Map<String, Value>| -> Result<Option<(Vec<String>, Vec<i8>)>, String> {
            match (o.get("words_b64").and_then(Value::as_str), o.get("vecs_b64").and_then(Value::as_str)) {
                (Some(w), Some(v)) => {
                    let words = String::from_utf8_lossy(&b64_decompress(w)?).lines().map(str::to_string).collect();
                    Ok(Some((words, to_i8(b64_decompress(v)?))))
                }
                _ => Ok(None),
            }
        };
        let mut host_words = Vec::new();
        let mut host_vecs = Vec::new();
        let mut thresholds = None;
        if let Some(Value::Object(h)) = obj.get("hosts")
            && let Some((w, v)) = words_of(h)?
        {
            host_words = w;
            host_vecs = v;
            let keys = ["t50_q_b64", "t150_q_b64", "t50_a_b64", "t150_a_b64"];
            if keys.iter().all(|k| h.contains_key(*k)) {
                let get = |k: &str| -> Result<Vec<i16>, String> {
                    Ok(to_i16(&b64_decompress(h.get(k).and_then(Value::as_str).unwrap_or(""))?))
                };
                thresholds = Some(Thresholds {
                    t50_q: get(keys[0])?,
                    t150_q: get(keys[1])?,
                    t50_a: get(keys[2])?,
                    t150_a: get(keys[3])?,
                });
            }
        }
        let (mut q_words, mut q_vecs, mut a_words, mut a_vecs) = (Vec::new(), Vec::new(), Vec::new(), Vec::new());
        if let Some(Value::Object(m)) = obj.get("mods_q")
            && let Some((w, v)) = words_of(m)?
        {
            q_words = w;
            q_vecs = v;
        }
        if let Some(Value::Object(m)) = obj.get("mods_a")
            && let Some((w, v)) = words_of(m)?
        {
            a_words = w;
            a_vecs = v;
        }
        if pairs.is_empty() && host_words.is_empty() {
            return Err("Semantic JSON contains no semantic bonus data.".into());
        }
        let num = |k: &str, d: f64| obj.get(k).and_then(Value::as_f64).unwrap_or(d);
        Ok(SemanticIndex::new(Parts {
            pairs_by_host: pairs,
            dims: num("dims", 64.0) as usize,
            host_words,
            host_vecs,
            q_words,
            q_vecs,
            a_words,
            a_vecs,
            thresholds,
            vectors_sha256: obj.get("vectors_sha256").and_then(Value::as_str).unwrap_or("").to_string(),
            top_n: num("top_n", 150.0) as usize,
            full_n: num("full_n", 50.0) as usize,
            per_mod_max: num("per_mod_max", 0.5),
            min_fraction: num("min_fraction", 0.6),
            source_path: source_path.to_string(),
            source_size_bytes: size,
        }))
    }

    /// Serialize pairs, vectors and thresholds (used to cache extracted game data).
    #[allow(dead_code)]
    pub fn to_json(&self) -> Value {
        let mut payload = json!({
            "version": 1,
            "top_n": self.top_n,
            "full_n": self.full_n,
            "per_mod_max": self.per_mod_max,
            "min_fraction": self.min_fraction,
            "dims": self.dims,
            "vectors_sha256": self.vectors_sha256,
        });
        let mut pairs: Vec<&(String, Vec<String>)> = self.pairs_by_host.iter().collect();
        pairs.sort_by(|a, b| a.0.cmp(&b.0));
        let pairs: Map<String, Value> = pairs.into_iter().map(|(h, m)| (h.clone(), json!(m))).collect();
        payload["pairs"] = Value::Object(pairs);
        let bytes = |v: &[i8]| v.iter().map(|x| *x as u8).collect::<Vec<u8>>();
        if self.has_host_vecs() {
            let mut hosts = json!({
                "words_b64": b64_compress(self.host_words.join("\n").as_bytes()),
                "vecs_b64": b64_compress(&bytes(&self.host_vecs)),
            });
            let t = self.thresholds.get_or_init(|| self.compute_thresholds());
            let le = |v: &[i16]| v.iter().flat_map(|x| x.to_le_bytes()).collect::<Vec<u8>>();
            hosts["t50_q_b64"] = json!(b64_compress(&le(&t.t50_q)));
            hosts["t150_q_b64"] = json!(b64_compress(&le(&t.t150_q)));
            hosts["t50_a_b64"] = json!(b64_compress(&le(&t.t50_a)));
            hosts["t150_a_b64"] = json!(b64_compress(&le(&t.t150_a)));
            payload["hosts"] = hosts;
        }
        if !self.q_words.is_empty() {
            payload["mods_q"] = json!({"words_b64": b64_compress(self.q_words.join("\n").as_bytes()), "vecs_b64": b64_compress(&bytes(&self.q_vecs))});
        }
        if !self.a_words.is_empty() {
            payload["mods_a"] = json!({"words_b64": b64_compress(self.a_words.join("\n").as_bytes()), "vecs_b64": b64_compress(&bytes(&self.a_vecs))});
        }
        payload
    }
}

fn set_pair(pairs: &mut Vec<(String, Vec<String>)>, host: String, mods: Vec<String>) {
    match pairs.iter_mut().find(|(h, _)| *h == host) {
        Some(e) => e.1 = mods,
        None => pairs.push((host, mods)),
    }
}

fn order(best: HashMap<String, (i64, i64)>) -> Vec<(String, i64)> {
    let mut v: Vec<(String, (i64, i64))> = best.into_iter().collect();
    v.sort_by(|a, b| b.1.0.cmp(&a.1.0).then(b.1.1.cmp(&a.1.1)).then_with(|| a.0.cmp(&b.0)));
    v.into_iter().map(|(w, (p, _))| (w, p)).collect()
}

/// Locate a Unity TextAsset payload by exact name inside resources.assets.
pub fn read_unity_text_asset<'a>(asset: &'a [u8], name: &[u8]) -> Option<&'a [u8]> {
    let name_len = name.len();
    let padded = (name_len + 3) & !3;
    let finder = memchr::memmem::Finder::new(name);
    let mut from = 0usize;
    loop {
        let pos = from + finder.find(&asset[from..])?;
        if pos < 4 {
            from = pos + 1;
            continue;
        }
        let len_field = u32::from_le_bytes(asset[pos - 4..pos].try_into().ok()?) as usize;
        if len_field == name_len {
            let off = pos + padded;
            if off + 4 <= asset.len() {
                let data_len = u32::from_le_bytes(asset[off..off + 4].try_into().ok()?) as usize;
                let start = off + 4;
                if data_len > 0 && start + data_len <= asset.len() {
                    return Some(&asset[start..start + data_len]);
                }
            }
        }
        from = pos + 1;
    }
}

fn parse_semantic_pairs(raw: &str) -> Vec<(String, Vec<String>)> {
    let mut pairs = Vec::new();
    for line in raw.lines() {
        let Some(tab) = line.find('\t') else { continue };
        if tab == 0 {
            continue;
        }
        let host = line[..tab].trim().to_lowercase();
        let mods = dedupe(line[tab + 1..].split_whitespace().map(str::to_lowercase));
        if !host.is_empty() && !mods.is_empty() {
            set_pair(&mut pairs, host, mods);
        }
    }
    pairs
}

type Vectors = (usize, Vec<String>, Vec<i8>, Vec<String>, Vec<i8>, Vec<String>, Vec<i8>);

/// Parse Unity's SSV1/SSV2 semantic_vectors payload into host, Q-mod and A-mod buffers.
fn parse_ssv_vectors(raw: &[u8], kinds: &HashMap<String, String>) -> Result<Vectors, String> {
    if raw.len() < 12 || &raw[..3] != b"SSV" || !(raw[3] == b'1' || raw[3] == b'2') {
        return Err("Unsupported semantic_vectors format.".into());
    }
    let has_flags = raw[3] == b'2';
    let count = u32::from_le_bytes(raw[4..8].try_into().unwrap()) as usize;
    let dims = u32::from_le_bytes(raw[8..12].try_into().unwrap()) as usize;
    let (mut hw, mut hv, mut qw, mut qv, mut aw, mut av) = (vec![], vec![], vec![], vec![], vec![], vec![]);
    let mut pos = 12usize;
    let err = || "Truncated semantic_vectors data.".to_string();
    for _ in 0..count {
        let wlen = *raw.get(pos).ok_or_else(err)? as usize;
        pos += 1;
        let word = String::from_utf8_lossy(raw.get(pos..pos + wlen).ok_or_else(err)?).to_lowercase();
        pos += wlen;
        let flag = if has_flags {
            let f = *raw.get(pos).ok_or_else(err)?;
            pos += 1;
            f
        } else {
            1
        };
        let vec = raw.get(pos..pos + dims).ok_or_else(err)?;
        pos += dims;
        let as_i8 = vec.iter().map(|x| *x as i8);
        match kinds.get(&word).map(String::as_str) {
            Some("TOWER") | Some("HARVESTER") => {
                hw.push(word);
                hv.extend(as_i8);
            }
            Some("MODIFIER_QUALITY") if flag & 1 == 1 => {
                qw.push(word);
                qv.extend(as_i8);
            }
            Some("MODIFIER_ACTION") if flag & 1 == 1 => {
                aw.push(word);
                av.extend(as_i8);
            }
            _ => {}
        }
    }
    Ok((dims, hw, hv, qw, qv, aw, av))
}

pub fn hex(bytes: &[u8]) -> String {
    bytes.iter().map(|b| format!("{b:02x}")).collect()
}

/// Constants from SticksAndStones.Sim.SemanticBuffs (or the defaults).
pub struct SemanticConstants {
    pub top_n: f64,
    pub full_n: f64,
    pub per_mod_max: f64,
    pub min_fraction: f64,
}

impl Default for SemanticConstants {
    fn default() -> Self {
        SemanticConstants { top_n: 150.0, full_n: 50.0, per_mod_max: 0.5, min_fraction: 0.6 }
    }
}

/// Extract semantic_pairs and semantic_vectors directly from Unity's resources.assets.
/// `cached_semantic` provides semantic.json documents whose precomputed thresholds can be reused.
pub fn from_game_assets(
    resources_assets: &Path,
    kinds: &HashMap<String, String>,
    consts: &SemanticConstants,
    cached_semantic: &dyn Fn() -> Vec<(PathBuf, Value)>,
) -> Result<Option<Arc<SemanticIndex>>, String> {
    if !resources_assets.is_file() {
        return Ok(None);
    }
    let asset = std::fs::read(resources_assets).map_err(|e| e.to_string())?;
    let pairs_bytes = read_unity_text_asset(&asset, b"semantic_pairs");
    let vec_bytes = read_unity_text_asset(&asset, b"semantic_vectors");
    if pairs_bytes.is_none() && vec_bytes.is_none() {
        return Ok(None);
    }
    let pairs = pairs_bytes.map(|b| parse_semantic_pairs(&String::from_utf8_lossy(b))).unwrap_or_default();
    let total_size = pairs_bytes.map_or(0, |b| b.len()) + vec_bytes.map_or(0, |b| b.len());
    let mut parts = Parts {
        pairs_by_host: pairs,
        dims: 64,
        host_words: vec![],
        host_vecs: vec![],
        q_words: vec![],
        q_vecs: vec![],
        a_words: vec![],
        a_vecs: vec![],
        thresholds: None,
        vectors_sha256: String::new(),
        top_n: consts.top_n as usize,
        full_n: consts.full_n as usize,
        per_mod_max: consts.per_mod_max,
        min_fraction: consts.min_fraction,
        source_path: resources_assets.display().to_string(),
        source_size_bytes: Some(total_size as u64),
    };
    if let Some(vb) = vec_bytes {
        let hash = hex(&Sha256::digest(vb));
        let (dims, hw, hv, qw, qv, aw, av) = parse_ssv_vectors(vb, kinds)?;
        // Reuse precomputed thresholds when a local semantic.json matches this exact vector table.
        for (_path, cached) in cached_semantic() {
            if cached.get("vectors_sha256").and_then(Value::as_str) != Some(hash.as_str()) {
                continue;
            }
            let Some(Value::Object(h)) = cached.get("hosts") else { continue };
            let get = |k: &str| h.get(k).and_then(Value::as_str).map(b64_decompress);
            if let (Some(Ok(a)), Some(Ok(b)), Some(Ok(c)), Some(Ok(d))) =
                (get("t50_q_b64"), get("t150_q_b64"), get("t50_a_b64"), get("t150_a_b64"))
                && a.len() == hw.len() * 2
            {
                parts.thresholds =
                    Some(Thresholds { t50_q: to_i16(&a), t150_q: to_i16(&b), t50_a: to_i16(&c), t150_a: to_i16(&d) });
                break;
            }
        }
        parts.vectors_sha256 = hash;
        parts.dims = dims;
        parts.host_words = hw;
        parts.host_vecs = hv;
        parts.q_words = qw;
        parts.q_vecs = qv;
        parts.a_words = aw;
        parts.a_vecs = av;
    }
    Ok(Some(SemanticIndex::new(parts)))
}
