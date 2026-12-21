//! Clever Mode: word combinations that use every available letter (and wildcard) exactly.

use crate::unit::UnitRecord;
use std::collections::{HashMap, HashSet};
use std::time::{Duration, Instant};

pub const MAX_COMBINATIONS: usize = 5000;
pub const TIME_LIMIT: Duration = Duration::from_secs(2);

type Sig = [u8; 26];

struct Solver<'a> {
    group_words: Vec<Vec<usize>>,
    group_sigs: Vec<Sig>,
    group_sparse: Vec<Vec<(usize, u8)>>,
    group_masks: Vec<u32>,
    group_lens: Vec<usize>,
    sig_to_group: HashMap<Sig, usize>,
    groups_by_len: HashMap<usize, Vec<usize>>,
    groups_by_letter: Vec<Vec<usize>>,
    groups_by_letter_and_len: HashMap<(usize, usize), Vec<usize>>,
    max_group_len: usize,
    min_word_length: usize,
    deadline: Instant,
    max_combinations: usize,
    units: &'a [UnitRecord],
    results: Vec<Vec<usize>>,
    seen_sig_combos: HashSet<Vec<usize>>,
    failed_states: HashSet<(Sig, usize, usize)>,
    truncated: bool,
    stopped: bool,
    steps: u64,
}

impl Solver<'_> {
    fn check_stop(&mut self) -> bool {
        if self.stopped {
            return true;
        }
        self.steps += 1;
        if self.steps & 255 == 0 && Instant::now() >= self.deadline {
            self.truncated = true;
            self.stopped = true;
            return true;
        }
        false
    }

    fn emit(&mut self, path: &[usize], gi: usize) {
        let mut combo: Vec<usize> = path.to_vec();
        combo.push(gi);
        combo.sort_unstable();
        if !self.seen_sig_combos.insert(combo.clone()) {
            return;
        }
        // Each distinct group contributes a multiset (combination with replacement) of its anagrams.
        let mut factors: Vec<Vec<Vec<usize>>> = Vec::new();
        let mut idx = 0;
        while idx < combo.len() {
            let g = combo[idx];
            let mut end = idx + 1;
            while end < combo.len() && combo[end] == g {
                end += 1;
            }
            factors.push(combinations_with_replacement(&self.group_words[g], end - idx));
            idx = end;
        }
        let mut pick = vec![0usize; factors.len()];
        loop {
            let mut words: Vec<usize> = Vec::new();
            for (f, &p) in factors.iter().zip(&pick) {
                words.extend_from_slice(&f[p]);
            }
            let units = self.units;
            words.sort_by(|a, b| units[*a].word.cmp(&units[*b].word));
            self.results.push(words);
            if self.results.len() >= self.max_combinations {
                self.truncated = true;
                self.stopped = true;
                return;
            }
            // Advance the mixed-radix counter (last factor fastest, like itertools.product).
            let mut k = factors.len();
            loop {
                if k == 0 {
                    return;
                }
                k -= 1;
                pick[k] += 1;
                if pick[k] < factors[k].len() {
                    break;
                }
                pick[k] = 0;
            }
        }
    }

    fn consume(&self, remaining: &Sig, rem_mask: u32, wild: usize, gi: usize) -> Option<(Sig, u32, usize)> {
        let sparse = &self.group_sparse[gi];
        if wild == 0 {
            if self.group_masks[gi] & !rem_mask != 0 {
                return None;
            }
            if sparse.iter().any(|&(i, need)| need > remaining[i]) {
                return None;
            }
            let mut updated = *remaining;
            let mut mask = rem_mask;
            for &(i, need) in sparse {
                updated[i] -= need;
                if updated[i] == 0 {
                    mask &= !(1 << i);
                }
            }
            return Some((updated, mask, 0));
        }
        let mut needed = 0usize;
        for &(i, need) in sparse {
            let avail = remaining[i];
            if need > avail {
                needed += (need - avail) as usize;
                if needed > wild {
                    return None;
                }
            }
        }
        let mut updated = *remaining;
        let mut mask = rem_mask;
        for &(i, need) in sparse {
            let avail = updated[i];
            if need < avail {
                updated[i] = avail - need;
            } else if avail > 0 {
                updated[i] = 0;
                mask &= !(1 << i);
            }
        }
        Some((updated, mask, wild - needed))
    }

    fn dfs(&mut self, remaining: Sig, rem_mask: u32, rem_len: usize, wild: usize, words_left: usize, path: &mut Vec<usize>) -> bool {
        if self.check_stop()
            || rem_len < words_left * self.min_word_length
            || rem_len > words_left * self.max_group_len
        {
            return false;
        }

        if words_left == 1 {
            if wild == 0 {
                let Some(&gi) = self.sig_to_group.get(&remaining) else { return false };
                self.emit(path, gi);
                return true;
            }
            if rem_mask == 0 {
                let Some(cands) = self.groups_by_len.get(&rem_len).cloned() else { return false };
                if cands.is_empty() {
                    return false;
                }
                for gi in cands {
                    self.emit(path, gi);
                    if self.stopped || self.check_stop() {
                        return true;
                    }
                }
                return true;
            }
            let mut pivot = usize::MAX;
            let mut best = usize::MAX;
            let mut rem_pairs: Vec<(usize, u8)> = Vec::new();
            let mut m = rem_mask;
            while m != 0 {
                let i = m.trailing_zeros() as usize;
                m &= m - 1;
                rem_pairs.push((i, remaining[i]));
                match self.groups_by_letter_and_len.get(&(i, rem_len)) {
                    None => return false,
                    Some(b) if b.is_empty() => return false,
                    Some(b) => {
                        if b.len() < best {
                            best = b.len();
                            pivot = i;
                        }
                    }
                }
            }
            let mut found = false;
            let bucket = self.groups_by_letter_and_len[&(pivot, rem_len)].clone();
            for gi in bucket {
                if self.group_masks[gi] & rem_mask != rem_mask {
                    continue;
                }
                let sig = &self.group_sigs[gi];
                if rem_pairs.iter().all(|&(i, need)| sig[i] >= need) {
                    found = true;
                    self.emit(path, gi);
                    if self.stopped || self.check_stop() {
                        return true;
                    }
                }
            }
            return found;
        }

        let state = (remaining, wild, words_left);
        if self.failed_states.contains(&state) {
            return false;
        }

        let candidates: Vec<usize> = if rem_mask != 0 {
            let mut pivot = usize::MAX;
            let mut best = usize::MAX;
            let mut m = rem_mask;
            while m != 0 {
                let i = m.trailing_zeros() as usize;
                m &= m - 1;
                let b = &self.groups_by_letter[i];
                if b.is_empty() {
                    self.failed_states.insert(state);
                    return false;
                }
                if b.len() < best {
                    best = b.len();
                    pivot = i;
                }
            }
            self.groups_by_letter[pivot].clone()
        } else {
            (0..self.group_words.len()).collect()
        };

        let max_next = rem_len - (words_left - 1) * self.min_word_length;
        let min_next = self.min_word_length.max(rem_len.saturating_sub((words_left - 1) * self.max_group_len));
        let mut found = false;
        for gi in candidates {
            let glen = self.group_lens[gi];
            if glen < min_next || glen > max_next {
                continue;
            }
            let Some((next_rem, next_mask, next_wild)) = self.consume(&remaining, rem_mask, wild, gi) else { continue };
            path.push(gi);
            if self.dfs(next_rem, next_mask, rem_len - glen, next_wild, words_left - 1, path) {
                found = true;
            }
            path.pop();
            if self.stopped {
                return found;
            }
        }
        if !found && !self.stopped {
            self.failed_states.insert(state);
        }
        found
    }
}

fn combinations_with_replacement(items: &[usize], r: usize) -> Vec<Vec<usize>> {
    if r == 1 {
        return items.iter().map(|i| vec![*i]).collect();
    }
    let n = items.len();
    let mut out = Vec::new();
    let mut idx = vec![0usize; r];
    loop {
        out.push(idx.iter().map(|i| items[*i]).collect());
        let mut k = r;
        loop {
            if k == 0 {
                return out;
            }
            k -= 1;
            if idx[k] != n - 1 {
                break;
            }
            if k == 0 && idx[0] == n - 1 {
                return out;
            }
        }
        let v = idx[k] + 1;
        for j in idx.iter_mut().skip(k) {
            *j = v;
        }
    }
}

/// Find word combinations that use every available letter exactly.
/// `candidates` are indexes into `units`. Returns (combinations, truncated).
pub fn find_exact_word_combinations(
    units: &[UnitRecord],
    candidates: &[usize],
    available_letters: &str,
    include_two_letter_words: bool,
) -> (Vec<Vec<usize>>, bool) {
    find_with_limits(units, candidates, available_letters, include_two_letter_words, MAX_COMBINATIONS, TIME_LIMIT)
}

pub fn find_with_limits(
    units: &[UnitRecord],
    candidates: &[usize],
    available_letters: &str,
    include_two_letter_words: bool,
    max_combinations: usize,
    time_limit: Duration,
) -> (Vec<Vec<usize>>, bool) {
    let rack = crate::config::clean_rack(available_letters);
    let rack_length = rack.chars().count();
    let min_word_length = if include_two_letter_words { 2 } else { 3 };
    if rack_length < min_word_length {
        return (Vec::new(), false);
    }
    let mut rack_counts: Sig = [0; 26];
    let mut wildcards = 0usize;
    for ch in rack.chars() {
        if ch == '?' || ch == '*' {
            wildcards += 1;
        } else {
            rack_counts[(ch as u8 - b'a') as usize] += 1;
        }
    }
    let rack_mask: u32 = (0..26).filter(|i| rack_counts[*i] > 0).fold(0, |m, i| m | (1 << i));

    let mut sorted: Vec<usize> = candidates.to_vec();
    sorted.sort_by(|a, b| units[*a].word.cmp(&units[*b].word));
    let mut groups_by_sig: HashMap<Sig, Vec<usize>> = HashMap::new();
    let mut sig_order: Vec<Sig> = Vec::new();
    for idx in sorted {
        let rec = &units[idx];
        if rec.length < min_word_length || rec.length > rack_length {
            continue;
        }
        if wildcards == 0 && rec.mask & !rack_mask != 0 {
            continue;
        }
        if !rec.word.chars().all(|c| c.is_ascii_lowercase()) {
            continue;
        }
        let counts = crate::unit::letter_counts(&rec.word);
        let mut needed = 0usize;
        for i in 0..26 {
            if counts[i] > rack_counts[i] {
                needed += (counts[i] - rack_counts[i]) as usize;
                if needed > wildcards {
                    break;
                }
            }
        }
        if needed <= wildcards {
            let entry = groups_by_sig.entry(counts).or_default();
            if entry.is_empty() {
                sig_order.push(counts);
            }
            entry.push(idx);
        }
    }
    if groups_by_sig.is_empty() {
        return (Vec::new(), false);
    }
    // Groups ordered by their first (alphabetical) word: the order of first appearance.
    let mut s = Solver {
        group_words: Vec::new(),
        group_sigs: Vec::new(),
        group_sparse: Vec::new(),
        group_masks: Vec::new(),
        group_lens: Vec::new(),
        sig_to_group: HashMap::new(),
        groups_by_len: HashMap::new(),
        groups_by_letter: vec![Vec::new(); 26],
        groups_by_letter_and_len: HashMap::new(),
        max_group_len: 0,
        min_word_length,
        deadline: Instant::now() + time_limit,
        max_combinations,
        units,
        results: Vec::new(),
        seen_sig_combos: HashSet::new(),
        failed_states: HashSet::new(),
        truncated: false,
        stopped: false,
        steps: 0,
    };
    for (gi, sig) in sig_order.iter().enumerate() {
        let words = groups_by_sig.remove(sig).unwrap();
        let wlen = units[words[0]].length;
        let sparse: Vec<(usize, u8)> = (0..26).filter(|i| sig[*i] > 0).map(|i| (i, sig[i])).collect();
        let mut mask = 0u32;
        for &(i, _) in &sparse {
            mask |= 1 << i;
            s.groups_by_letter[i].push(gi);
            s.groups_by_letter_and_len.entry((i, wlen)).or_default().push(gi);
        }
        s.group_words.push(words);
        s.group_sigs.push(*sig);
        s.group_sparse.push(sparse);
        s.group_masks.push(mask);
        s.group_lens.push(wlen);
        s.sig_to_group.insert(*sig, gi);
        s.groups_by_len.entry(wlen).or_default().push(gi);
    }
    s.max_group_len = s.group_lens.iter().copied().max().unwrap_or(0);
    let max_words = rack_length / min_word_length;

    for target in 1..=max_words {
        if s.stopped {
            break;
        }
        let mut path = Vec::new();
        s.dfs(rack_counts, rack_mask, rack_length, wildcards, target, &mut path);
    }

    let mut results = std::mem::take(&mut s.results);
    results.sort_by(|a, b| {
        a.len().cmp(&b.len()).then_with(|| {
            let wa = a.iter().map(|i| units[*i].word.as_str());
            let wb = b.iter().map(|i| units[*i].word.as_str());
            wa.cmp(wb)
        })
    });
    (results, s.truncated)
}

#[cfg(test)]
mod tests {
    use super::combinations_with_replacement;

    #[test]
    fn cwr() {
        assert_eq!(combinations_with_replacement(&[1, 2, 3], 2).len(), 6);
        assert_eq!(combinations_with_replacement(&[7], 3), vec![vec![7, 7, 7]]);
        assert_eq!(
            combinations_with_replacement(&[1, 2], 2),
            vec![vec![1, 1], vec![1, 2], vec![2, 2]]
        );
    }
}
