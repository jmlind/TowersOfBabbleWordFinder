//! Word filters (letters rack, patterns, lengths, kinds) and result sorting.

use crate::config::{clean_rack, STAT_FILTERS};
use crate::unit::{Kind, UnitRecord};
use std::cmp::Ordering;
use std::collections::HashSet;

/// Pattern of letters with `*` (any run, also empty) and `?` (exactly one letter).
#[derive(Clone, Debug)]
pub struct Affix {
    pat: Vec<u8>,
}

impl Affix {
    /// Build a Starts / Ends / Contains matcher. `anchor` is "start", "end" or "any".
    /// Returns None when the pattern is empty.
    pub fn new(raw: &str, anchor: &str) -> Option<Affix> {
        let mut core: Vec<u8> = Vec::new();
        for ch in raw.to_lowercase().chars() {
            if ch.is_ascii_lowercase() || ch == '*' || ch == '?' {
                if ch == '*' && core.last() == Some(&b'*') {
                    continue;
                }
                core.push(ch as u8);
            }
        }
        if anchor != "end" {
            while core.last() == Some(&b'*') {
                core.pop();
            }
        }
        if anchor != "start" {
            while core.first() == Some(&b'*') {
                core.remove(0);
            }
        }
        if core.is_empty() {
            return None;
        }
        // Turn the anchored search into one full-word glob match.
        let mut pat = Vec::with_capacity(core.len() + 2);
        if anchor != "start" {
            pat.push(b'*');
        }
        pat.extend_from_slice(&core);
        if anchor != "end" {
            pat.push(b'*');
        }
        Some(Affix { pat })
    }

    pub fn matches(&self, word: &str) -> bool {
        glob_match(&self.pat, word.as_bytes())
    }
}

/// Full-text glob match with `*` and `?` (iterative, linear backtracking).
fn glob_match(p: &[u8], t: &[u8]) -> bool {
    let (mut pi, mut ti) = (0usize, 0usize);
    let mut star: Option<usize> = None;
    let mut mark = 0usize;
    while ti < t.len() {
        if pi < p.len() && (p[pi] == b'?' || p[pi] == t[ti]) {
            pi += 1;
            ti += 1;
        } else if pi < p.len() && p[pi] == b'*' {
            star = Some(pi);
            mark = ti;
            pi += 1;
        } else if let Some(s) = star {
            pi = s + 1;
            mark += 1;
            ti = mark;
        } else {
            return false;
        }
    }
    while pi < p.len() && p[pi] == b'*' {
        pi += 1;
    }
    pi == p.len()
}

#[derive(Default, Clone, Debug)]
pub struct SearchParams<'a> {
    pub available_letters: &'a str,
    pub starts_with: &'a str,
    pub ends_with: &'a str,
    pub contains: &'a str,
    pub in_order: bool,
    pub exact_amount: bool,
    pub kind_filters: Option<HashSet<Kind>>,
    pub min_length: Option<usize>,
    pub max_length: Option<usize>,
    pub effect_filters: Vec<String>,
    pub effect_any: bool,
    pub favorites_only: bool,
    pub favorites: Option<&'a HashSet<String>>,
    pub used_only: bool,
    pub hide_used: bool,
    pub used_words: Option<&'a HashSet<String>>,
    pub include_two_letter_words: bool,
}

fn count_char(w: &str, ch: char) -> usize {
    w.chars().filter(|c| *c == ch).count()
}

/// Indexes of the records listed in `order` that pass every filter, in that order.
pub fn search_units(units: &[UnitRecord], order: &[usize], p: &SearchParams) -> Vec<usize> {
    let avail = clean_rack(p.available_letters);
    let starts = Affix::new(p.starts_with, "start");
    let ends = Affix::new(p.ends_with, "end");
    let cont_raw: String = p
        .contains
        .to_lowercase()
        .chars()
        .filter(|c| c.is_ascii_lowercase() || *c == '*' || *c == '?')
        .collect();
    let cont: String = cont_raw.chars().filter(|c| c.is_ascii_lowercase()).collect();
    let cont_order = if p.in_order { Affix::new(&cont_raw, "any") } else { None };
    let cont_q = cont_raw.chars().filter(|c| *c == '?').count();
    let cont_star = cont_raw.contains('*');
    let cont_len = if !p.in_order && (cont_q > 0 || cont_star) { cont.chars().count() + cont_q } else { 0 };

    let use_rack = !avail.is_empty();
    let wildcards = avail.chars().filter(|c| *c == '?' || *c == '*').count();
    let mut rack_counts = [0usize; 26];
    let mut rack_mask = 0u32;
    let mut rack_letters = 0usize;
    for ch in avail.chars().filter(|c| c.is_ascii_lowercase()) {
        let i = (ch as u8 - b'a') as usize;
        rack_counts[i] += 1;
        rack_mask |= 1 << i;
        rack_letters += 1;
    }
    let rack_len = rack_letters + wildcards;
    let not_rack = !rack_mask;

    let mut cont_counts: Vec<(char, usize)> = Vec::new();
    for ch in cont.chars() {
        match cont_counts.iter_mut().find(|(c, _)| *c == ch) {
            Some(e) => e.1 += 1,
            None => cont_counts.push((ch, 1)),
        }
    }

    let empty = HashSet::new();
    let favs = p.favorites.unwrap_or(&empty);
    let used = p.used_words.unwrap_or(&empty);

    let mut out = Vec::new();
    for &idx in order {
        let rec = &units[idx];
        if !p.include_two_letter_words && rec.length == 2 {
            continue;
        }
        if p.favorites_only && !favs.contains(&rec.word) {
            continue;
        }
        if p.used_only && !used.contains(&rec.word) {
            continue;
        }
        if p.hide_used && used.contains(&rec.word) {
            continue;
        }
        if let Some(kinds) = &p.kind_filters
            && !kinds.contains(&rec.kind)
        {
            continue;
        }
        if p.min_length.is_some_and(|m| rec.length < m) || p.max_length.is_some_and(|m| rec.length > m) {
            continue;
        }
        if cont_len > 0 && (if cont_star { rec.length < cont_len } else { rec.length != cont_len }) {
            continue;
        }
        let w = rec.word.as_str();
        if use_rack {
            if rec.length > rack_len {
                continue;
            }
            let wc = crate::unit::letter_counts(w);
            let non_letters = w.chars().filter(|c| !c.is_ascii_lowercase()).count();
            if wildcards == 0 {
                if rec.mask & not_rack != 0 || non_letters > 0 {
                    continue;
                }
                if (0..26).any(|i| wc[i] as usize > rack_counts[i]) {
                    continue;
                }
            } else {
                let mut needed = non_letters;
                for i in 0..26 {
                    let have = rack_counts[i];
                    if wc[i] as usize > have {
                        needed += wc[i] as usize - have;
                    }
                }
                if needed > wildcards {
                    continue;
                }
            }
        }
        if !p.effect_filters.is_empty() {
            if rec.kind != Kind::Harvester {
                continue;
            }
            let tags = &rec.s.effect_tags;
            let has = |e: &String| tags.iter().any(|t| t == e);
            if p.effect_any {
                if !p.effect_filters.iter().any(has) {
                    continue;
                }
            } else if !p.effect_filters.iter().all(has) {
                continue;
            }
        }
        if starts.as_ref().is_some_and(|m| !m.matches(w)) || ends.as_ref().is_some_and(|m| !m.matches(w)) {
            continue;
        }
        if cont_order.as_ref().is_some_and(|m| !m.matches(w)) {
            continue;
        }
        if !cont.is_empty() {
            if p.exact_amount && cont_counts.iter().any(|(ch, n)| count_char(w, *ch) != *n) {
                continue;
            }
            if !p.exact_amount && !p.in_order && cont_counts.iter().any(|(ch, n)| count_char(w, *ch) < *n) {
                continue;
            }
        }
        out.push(idx);
    }
    out
}

fn fcmp(a: f64, b: f64) -> Ordering {
    a.partial_cmp(&b).unwrap_or(Ordering::Equal)
}

/// Value used for a stat sort, or None when the unit lacks the stat.
pub fn sort_value(r: &UnitRecord, key: &str) -> Option<f64> {
    r.stat_value(key)
}

/// Sort result indexes in place, exactly like the original finder.
pub fn sort_results(units: &[UnitRecord], results: &mut [usize], sort_by: &str, descending: bool, group: bool) {
    let u = |i: &usize| &units[*i];
    match sort_by {
        "length" => {
            results.sort_by(|a, b| {
                let (ra, rb) = (u(a), u(b));
                let len = if descending { rb.length.cmp(&ra.length) } else { ra.length.cmp(&rb.length) };
                len.then(fcmp(rb.word_value, ra.word_value)).then_with(|| ra.word.cmp(&rb.word))
            });
        }
        "alphabetical" => {
            if group {
                if descending {
                    results.sort_by(|a, b| u(b).length.cmp(&u(a).length).then_with(|| u(a).word.cmp(&u(b).word)));
                } else {
                    results.sort_by(|a, b| u(b).word.cmp(&u(a).word));
                    results.sort_by(|a, b| u(a).length.cmp(&u(b).length));
                }
            } else if descending {
                results.sort_by(|a, b| u(a).word.cmp(&u(b).word));
            } else {
                results.sort_by(|a, b| u(b).word.cmp(&u(a).word));
            }
        }
        "points" | "value" => {
            results.sort_by(|a, b| {
                let (ra, rb) = (u(a), u(b));
                let ord = if group {
                    if descending {
                        rb.length.cmp(&ra.length).then(fcmp(rb.word_value, ra.word_value))
                    } else {
                        ra.length.cmp(&rb.length).then(fcmp(ra.word_value, rb.word_value))
                    }
                } else if descending {
                    fcmp(rb.word_value, ra.word_value).then(rb.length.cmp(&ra.length))
                } else {
                    fcmp(ra.word_value, rb.word_value).then(ra.length.cmp(&rb.length))
                };
                ord.then_with(|| ra.word.cmp(&rb.word))
            });
        }
        stat => {
            let vals: std::collections::HashMap<usize, Option<f64>> =
                results.iter().map(|i| (*i, sort_value(&units[*i], stat))).collect();
            results.sort_by(|a, b| {
                let (ra, rb) = (u(a), u(b));
                let (va, vb) = (vals[a], vals[b]);
                let len = if !group {
                    Ordering::Equal
                } else if descending {
                    rb.length.cmp(&ra.length)
                } else {
                    ra.length.cmp(&rb.length)
                };
                let val = match (va, vb) {
                    (None, None) => Ordering::Equal,
                    (Some(_), None) => Ordering::Less,
                    (None, Some(_)) => Ordering::Greater,
                    (Some(x), Some(y)) => {
                        if descending {
                            fcmp(y, x)
                        } else {
                            fcmp(x, y)
                        }
                    }
                };
                len.then(val).then(fcmp(rb.word_value, ra.word_value)).then_with(|| ra.word.cmp(&rb.word))
            });
        }
    }
}

/// Count of records per stat-filter bit.
pub fn stat_counts(units: &[UnitRecord], idxs: &[usize]) -> Vec<usize> {
    let mut counts = vec![0usize; STAT_FILTERS.len()];
    for &i in idxs {
        let mut mask = units[i].s.pos_mask;
        while mask != 0 {
            let bit = mask.trailing_zeros() as usize;
            counts[bit] += 1;
            mask &= mask - 1;
        }
    }
    counts
}

#[cfg(test)]
mod tests {
    use super::*;

    fn m(raw: &str, anchor: &str, w: &str) -> bool {
        Affix::new(raw, anchor).unwrap().matches(w)
    }

    #[test]
    fn affix() {
        assert!(m("ab", "start", "abc"));
        assert!(!m("ab", "start", "cab"));
        assert!(m("ab", "end", "cab"));
        assert!(m("q??a", "start", "quoat"));
        assert!(!m("q??a", "start", "quat"));
        assert!(m("q*a", "start", "qxxxa"));
        assert!(m("q*a", "start", "qa"));
        assert!(m("q*a", "end", "xqbca"));
        assert!(!m("q*a", "end", "xqbcab"));
        assert!(m("q?a", "any", "xxqzaxx"));
        assert!(m("**a**", "any", "bab"));
        assert!(Affix::new("*", "any").is_none());
        assert!(Affix::new("12", "any").is_none());
    }
}
