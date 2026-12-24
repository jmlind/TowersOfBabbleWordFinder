"use strict";
// Towers of Babble Word Finder: page logic. The server holds the word data.
// This page keeps favorites, used words, quests and the dictionary link in localStorage,
// sends them with each search, and renders what /api/search returns.

const PAGE_SIZE = 200;
const SEMANTIC_PAGE_SIZE = 60;
const VIEW_STATE_KEY = "babble_view_state";
const USER_KEY = "babble_user";
const ALPHABET = "ABCDEFGHIJKLMNOPQRSTUVWXYZ";
const HIDDEN_STAT_FILTERS = new Set(["dps"]);
const STAT_FILTER_TOOLTIPS = { dps: "Not a stat found in the game — an approximation based on Damage, Attack Speed, and Crit." };
const KIND_COLORS = { TOWER: "#C84300", HARVESTER: "#1B702D", MOD: "#BE2F7F" };
const RESOURCE_COLORS = { ore: "#303030", wood: "#2E7D32", crystal: "#1565C0" };
const FILE_LABELS = {
  units: "UNITS JSON", cursed: "CURSED WORDS JSON", blacklist: "BLACKLIST TXT",
  semantic: "SEMANTIC JSON", upgrades: "UPGRADES JSON",
};
const FILE_LOADERS = [
  ["units", "UNITS JSON", "The file that contains most of the games words and their stats. This is found inside the game files in Towers of Babble\\TowersOfBabble_Data\\StreamingAssets.", ".json"],
  ["cursed", "CURSED WORDS (JSON / TXT)", "Extracted automatically when linking the game folder, or upload cursed_words.txt from StreamingAssets or a cursed_words.json file manually. (optional)", ".json,.txt"],
  ["blacklist", "BLACKLIST TXT", "The file that contains the words the developer has blacklisted and therefore do not exist inside the game. This is found inside the game files in Towers of Babble\\TowersOfBabble_Data\\StreamingAssets. (optional, but will show invalid words in search result)", ".txt"],
  ["semantic", "SEMANTIC JSON", "Contains semantic bonus pairings between mods and towers/harvesters. Extracted automatically from resources.assets when linking the game folder, or loaded from game_data/semantic.json offline. (optional)", ".json"],
  ["upgrades", "UPGRADES JSON", "Contains per-letter upgrade types, tiers, and stat bonuses. Extracted automatically from balance.json and Assembly-CSharp.dll when linking the game folder, or loaded from game_data/upgrades.json offline. (optional)", ".json"],
];
const FIELD_HELP = {
  contains: "Letters the word must include. Wildcards:\n?  = exactly one letter (e.g., ??? = three letters)\n*  = any number of letters, or none (** is the same as *)\n\nQ??A = 4-letter words with a Q and an A\nQ*A = words of any length with a Q and an A\nQ??A* = 4 or more letters, with a Q and an A\n\nIN ORDER:\nQ??A = Q, then exactly two letters, then A\nQ*A = Q, then an A anywhere after it\n\nEXACT AMOUNT:\nQ??A = one Q, one A, and exactly two other letters\nQ*A = one Q, one A, and optionally other letters\nQ??A* = one Q, one A, and at least two other letters",
  starts: "The start of the word. Wildcards:\n?  = exactly one letter\n*  = any number of letters, or none\n\nQ??A = the first 4 letters are Q, any two letters, then A\nQ*A = starts with Q, with an A anywhere after it",
  ends: "The end of the word. Wildcards:\n?  = exactly one letter\n*  = any number of letters, or none\n\nQ??A = the last 4 letters are Q, any two letters, then A\nQ*A = ends in A, with a Q anywhere before it",
};

const $ = (id) => document.getElementById(id);
const esc = (s) => String(s ?? "").replace(/[&<>"']/g, (c) => ({ "&": "&amp;", "<": "&lt;", ">": "&gt;", '"': "&quot;", "'": "&#x27;" })[c]);
const fmtInt = (n) => Number(n || 0).toLocaleString("en-US");
const plural = (n, one, many) => `${fmtInt(n)} ${n === 1 ? one : many}`;
const isRackChar = (ch) => /[a-z?*]/i.test(ch);

function h(tag, attrs, ...children) {
  const el = document.createElement(tag);
  for (const [k, v] of Object.entries(attrs || {})) {
    if (v === null || v === undefined || v === false) continue;
    if (k === "class") el.className = v;
    else if (k === "html") el.innerHTML = v;
    else if (k === "text") el.textContent = v;
    else if (k === "style") el.style.cssText = v;
    else if (k.startsWith("on")) el.addEventListener(k.slice(2), v);
    else el.setAttribute(k, v === true ? "" : v);
  }
  for (const c of children.flat()) {
    if (c === null || c === undefined || c === false) continue;
    el.append(c instanceof Node ? c : document.createTextNode(String(c)));
  }
  return el;
}

// ---- Server calls ----
async function api(path, body) {
  const opts = body === undefined ? {} : { method: "POST", headers: { "Content-Type": "application/json" }, body: JSON.stringify(body) };
  const resp = await fetch(path, opts);
  if (!resp.ok) throw new Error(`${resp.status} ${resp.statusText}`);
  return resp.json();
}

function notify(message, type = "info", timeout = 2500) {
  const t = h("div", { class: `toast ${type}`, text: message });
  $("toasts").append(t);
  setTimeout(() => t.remove(), timeout);
}

function report(res, okMessage, okType = "positive") {
  if (res.error) notify(res.error, "negative", 4000);
  if (res.warning) notify(res.warning, "warning", 3000);
  if (okMessage && !res.error && !res.warning) notify(okMessage, okType, 3000);
}

// ---- State ----
const S = {
  meta: null,
  server: null,          // last /api/state
  form: { letters: "", contains: "", in_order: false, exact: false, starts: "", ends: "", min_len: "ALL", max_len: "ALL", effects: [], effect_any: false },
  applied: null,
  kinds: new Set(["TOWER", "HARVESTER", "MOD"]),
  sort_by: "points", sort_mode: "value", descending: true,
  group: false, two_letter: false, clever: false,
  favorites_only: false, used_only: false, hide_used: false,
  stats: new Set(),
  limit: PAGE_SIZE,
  group_limits: {},
  collapsed: new Set(),
  last: null,            // last search response
  searchSeq: 0,
  // Browser data (saved in localStorage).
  favorites: new Set(), used: new Set(), dictionary_url: "",
  quests: [], boosts: [], quest_only: false, quest_collapsed: false,
  qview: { quests: [], boosts: [] },  // quest slots and boosts as checked by the server
  upgSelected: null,
  restored: false,
};

function snapshotForm() {
  const f = S.form;
  const parse = (v) => (v === "ALL" ? null : parseInt(v, 10));
  let lo = parse(f.min_len), hi = parse(f.max_len);
  if (lo !== null && hi !== null && lo > hi) [lo, hi] = [hi, lo];
  return {
    letters: f.letters, contains: f.contains, in_order: f.in_order, exact: f.exact,
    starts: f.starts, ends: f.ends, min_len: lo, max_len: hi, effects: [...f.effects], effect_any: f.effect_any,
  };
}
const sameQuery = (a, b) => JSON.stringify(a) === JSON.stringify(b);

function usedAvailable() {
  if (S.last && S.last.used_available !== undefined) return S.last.used_available || S.used.size > 0;
  return S.used.size > 0 || !!(S.server && S.server.synced_words);
}

// ---- Browser data in localStorage ----
const emptyQuest = () => ({ kind: "", letter: "", goal: "", def_query: "", def_len: "", pick: "", done: false, reward: "" });

function loadUser() {
  let u = null;
  try { u = JSON.parse(localStorage.getItem(USER_KEY) || "null"); } catch (e) { u = null; }
  if (!u || typeof u !== "object") u = {};
  const words = (a) => new Set((Array.isArray(a) ? a : []).filter((w) => typeof w === "string").map((w) => w.trim().toLowerCase()).filter(Boolean));
  S.favorites = words(u.favorites);
  S.used = words(u.used);
  S.dictionary_url = typeof u.dictionary_url === "string" ? u.dictionary_url : "";
  const qs = Array.isArray(u.quests) ? u.quests : [];
  S.quests = [0, 1, 2].map((i) => ({ ...emptyQuest(), ...(qs[i] && typeof qs[i] === "object" ? qs[i] : {}) }));
  S.boosts = Array.isArray(u.boosts) ? u.boosts.filter((b) => b && typeof b.key === "string" && typeof b.value === "number") : [];
  S.quest_only = !!u.quest_only;
  S.quest_collapsed = !!u.quest_collapsed;
}

function saveUser() {
  try {
    localStorage.setItem(USER_KEY, JSON.stringify({
      favorites: [...S.favorites].sort(), used: [...S.used].sort(), dictionary_url: S.dictionary_url,
      quests: S.quests, boosts: S.boosts, quest_only: S.quest_only, quest_collapsed: S.quest_collapsed,
    }));
  } catch (e) { notify(`Could not save to browser storage: ${e.message}`, "negative"); }
}

function userRequest() {
  return { favorites: [...S.favorites], used: [...S.used], quests: S.quests, boosts: S.boosts, quest_only: S.quest_only };
}

// Same rules the old desktop app used: blank means default; only http(s) links.
function normalizeDictionaryUrl(raw) {
  const def = S.meta.default_dictionary_url;
  const cleaned = String(raw || "").trim().replace(/["']/g, "");
  if (!cleaned) return def;
  const lower = cleaned.toLowerCase();
  if (lower.startsWith("http://") || lower.startsWith("https://")) return cleaned;
  if (cleaned.includes("://") || lower.startsWith("javascript:")) return def;
  return `https://${cleaned}`;
}

// ---- Search ----
function searchRequest() {
  const q = S.applied;
  return {
    letters: q.letters, contains: q.contains, in_order: q.in_order, exact: q.exact,
    starts: q.starts, ends: q.ends, min_len: q.min_len, max_len: q.max_len,
    effects: q.effects, effect_any: q.effect_any,
    kinds: [...S.kinds], two_letter: S.two_letter, clever: S.clever,
    favorites_only: S.favorites_only, used_only: S.used_only, hide_used: S.hide_used,
    sort_by: S.sort_by, sort_mode: S.sort_mode, descending: S.descending, group: S.group,
    stats: [...S.stats], limit: S.limit, group_limits: S.group_limits,
    user: userRequest(),
  };
}

function resetPagination() {
  S.limit = PAGE_SIZE;
  S.group_limits = {};
  S.collapsed.clear();
}

let searchTimer = null;
async function runSearch(resetPages = true, { keepScroll = false } = {}) {
  persistViewState();
  if (resetPages) resetPagination();
  const seq = ++S.searchSeq;
  if (S.clever && hasRack(S.applied.letters)) {
    clearTimeout(searchTimer);
    searchTimer = setTimeout(() => {
      if (seq !== S.searchSeq) return;
      $("lbl-result-count").textContent = "Searching combinations...";
      $("results").replaceChildren(h("div", { class: "loading-row" }, h("span", { class: "spinner brown" }), "Searching combinations..."));
    }, 120);
  }
  let res;
  try {
    res = await api("/api/search", searchRequest());
  } catch (e) {
    if (seq === S.searchSeq) notify(`Search failed: ${e.message}`, "negative");
    return;
  }
  clearTimeout(searchTimer);
  if (seq !== S.searchSeq) return;
  if (res.loading) { showLoading(); return; }
  if (res.error) { notify(res.error, "negative"); return; }
  S.last = res;
  if (res.quests) {
    S.qview = { quests: res.quests, boosts: res.boosts || [] };
    renderQuests();
    syncControls();
  }
  const x = window.scrollX, y = window.scrollY;
  renderSearch(res);
  if (keepScroll) {
    const r = () => window.scrollTo(x, y);
    r(); setTimeout(r, 50); setTimeout(r, 150);
  }
}

function hasRack(letters) { return [...(letters || "")].some(isRackChar); }

function showLoading() {
  $("lbl-result-count").textContent = "Loading word database...";
  $("results").replaceChildren(h("div", { class: "loading-row" }, h("span", { class: "spinner" }), "Loading word database..."));
}

// ---- Rendering: controls ----
function setPill(btn, on, colors) {
  btn.classList.toggle("on", !!on && !colors);
  if (colors) {
    btn.style.background = on ? colors : "";
    btn.style.borderColor = on ? colors : "";
    btn.style.color = on ? "#FFFFFF" : "";
  }
}

function syncControls() {
  document.querySelectorAll("[data-kind]").forEach((b) => {
    const k = b.dataset.kind, c = KIND_COLORS[k], on = S.kinds.has(k);
    b.style.background = on ? c : "#DCDCDC";
    b.style.borderColor = c;
    b.style.color = on ? "#FFFFFF" : "#263238";
  });
  setPill($("btn-clever"), S.clever, "#795548");
  setPill($("btn-group"), S.group);
  setPill($("btn-two"), S.two_letter);
  setPill($("btn-in-order"), S.form.in_order);
  setPill($("btn-exact"), S.form.exact);
  setPill($("btn-favorites"), S.favorites_only);
  const hasUsed = usedAvailable();
  if (!hasUsed) { S.used_only = false; S.hide_used = false; }
  $("btn-used-only").classList.toggle("hidden", !hasUsed);
  $("btn-hide-used").classList.toggle("hidden", !hasUsed);
  setPill($("btn-used-only"), S.used_only, "#2E7D32");
  setPill($("btn-hide-used"), S.hide_used);
  $("sel-sort").value = S.sort_mode;
  $("sel-order").value = S.descending ? "desc" : "asc";
  document.querySelectorAll("[data-effect]").forEach((b) => {
    const res = b.dataset.effect.split(":")[1], fg = RESOURCE_COLORS[res] || "#111111", on = S.form.effects.includes(b.dataset.effect);
    b.style.background = on ? fg : "#DCDCDC";
    b.style.borderColor = res === "ore" && !on ? "#000000" : fg;
    b.style.color = on ? "#FFFFFF" : "#111111";
  });
  const em = $("btn-effect-mode");
  em.classList.toggle("hidden", S.form.effects.length < 2);
  em.textContent = S.form.effect_any ? "MATCH ANY" : "MATCH ALL";
  setPill($("btn-quest-only"), S.quest_only);
  updateLetterCount();
  updatePending();
}

function updateLetterCount() {
  const n = [...S.form.letters].filter(isRackChar).length;
  $("lbl-letter-count").textContent = n === 0 ? "0 letters (browsing all)" : n === 1 ? "1 letter" : `${n} letters`;
}

function updatePending() {
  const dirty = !sameQuery(snapshotForm(), S.applied) && !!(S.server && S.server.has_units);
  $("lbl-pending").classList.toggle("hidden", !dirty);
}

function lengthOptions() {
  const maxL = Math.max((S.server && S.server.max_len) || 0, 15);
  const minL = S.two_letter ? 2 : 3;
  const opts = [["ALL", "Any"]];
  for (let n = minL; n <= maxL; n++) opts.push([String(n), String(n)]);
  return opts;
}

function syncLengthOptions() {
  const opts = lengthOptions();
  for (const [key, id] of [["min_len", "sel-min-len"], ["max_len", "sel-max-len"]]) {
    const sel = $(id);
    sel.replaceChildren(...opts.map(([v, l]) => h("option", { value: v, text: l })));
    if (!opts.some(([v]) => v === S.form[key])) S.form[key] = "ALL";
    sel.value = S.form[key];
  }
  const snap = snapshotForm();
  if (S.applied) { S.applied.min_len = snap.min_len; S.applied.max_len = snap.max_len; }
}

function buildStatFilters() {
  const box = $("stat-filters");
  box.replaceChildren();
  for (const f of S.meta.stat_filters) {
    if (HIDDEN_STAT_FILTERS.has(f.key)) continue;
    const btn = h("button", { type: "button", class: "stat-filter", "data-stat": f.key, title: STAT_FILTER_TOOLTIPS[f.key] || null,
      onclick: () => toggleStat(f.key) },
      h("span", { class: "stat-filter-count", text: "0" }), h("span", { text: f.label }));
    box.append(btn);
  }
  updateStatFilters({});
}

function lighten(color, amount = 0.82) {
  const ch = [1, 3, 5].map((i) => parseInt(color.slice(i, i + 2), 16));
  return "#" + ch.map((c) => Math.round(c + (255 - c) * amount).toString(16).padStart(2, "0").toUpperCase()).join("");
}

function updateStatFilters(counts) {
  for (const f of S.meta.stat_filters) {
    const btn = document.querySelector(`[data-stat="${f.key}"]`);
    if (!btn) continue;
    const on = S.stats.has(f.key);
    btn.style.background = on ? f.bg : lighten(f.bg);
    btn.style.color = on ? f.fg : "#263238";
    btn.firstChild.textContent = fmtInt(counts[f.key] || 0);
  }
}

function toggleStat(key) {
  if (S.stats.has(key)) S.stats.delete(key); else S.stats.add(key);
  if (S.sort_mode === "alphabetical") S.sort_mode = "value";
  const selected = S.meta.stat_filters.map((f) => f.key).filter((k) => S.stats.has(k));
  S.sort_by = selected.length > 1 ? "combined_stats" : (selected[0] || "points");
  $("sel-sort").value = S.sort_mode;
  updateStatFilters((S.last && S.last.stat_counts) || {});
  clearTimeout(toggleStat.t);
  toggleStat.t = setTimeout(() => runSearch(true), 80);
}

function updateFileStatus() {
  const files = S.server.files;
  const missing = Object.keys(FILE_LABELS).filter((k) => !files[k].ok).map((k) => FILE_LABELS[k]);
  const lbl = $("lbl-file-status");
  lbl.textContent = missing.length ? `Missing: ${missing.join(", ")}` : "All files loaded";
  lbl.style.color = missing.length ? "#B71C1C" : "#2E7D32";
  for (const [key] of FILE_LOADERS) {
    const chip = $(`file-${key}`), btn = $(`load-${key}`);
    if (!chip) continue;
    chip.textContent = files[key].text;
    chip.className = `file-chip ${files[key].ok ? "ok" : "bad"}`;
    btn.classList.toggle("ok", files[key].ok);
  }
  const gs = $("lbl-game-folder-status");
  gs.textContent = S.server.linked ? "Linked to game files" : "Not linked";
  gs.className = `file-chip${S.server.linked ? " ok" : ""}`;
  const folder = S.server.game_folder;
  let ftxt = folder ? `Folder: ${folder}` : "No game folder set (using the bundled game_data).";
  if (folder && !S.server.linked) ftxt += " — could not load it; using the bundled game_data.";
  if (S.server.synced_words) ftxt += ` ${fmtInt(S.server.synced_words)} dictionary words synced.`;
  $("lbl-game-folder").textContent = ftxt;
  const n = Object.keys(S.server.upgrades.selections || {}).length;
  $("btn-upgrades").textContent = n ? `UPGRADES (${n})` : "UPGRADES";
}

function applyServerState(st) {
  S.server = st;
  updateFileStatus();
  syncLengthOptions();
  syncControls();
  renderQuests();
  if ($("dlg-upgrades").open) renderUpgrades();
}

async function refreshState() {
  applyServerState(await api("/api/state"));
}

// ---- Rendering: results ----
function renderSearch(res) {
  $("lbl-result-count").textContent = res.count_text || "";
  updateStatFilters(res.stat_counts || {});
  renderBanner(res.banner);
  renderQuestCounts(res.quest_counts || []);
  renderMystery(res.mystery || {});
  syncCollapseButton();
  const box = $("results");
  box.replaceChildren();
  if (res.kind === "empty") {
    box.append(h("div", { class: "empty" }, h("div", { class: "empty-title", text: res.empty[0] }), h("div", { class: "empty-sub", text: res.empty[1] })));
    return;
  }
  if (res.kind === "clever") {
    if (res.truncated_note) box.append(h("div", { class: "truncated-note", text: res.truncated_note }));
    for (const g of res.groups) box.append(renderGroup(g, (c) => comboBox(c)));
    box.append(groupFooter(res));
    return;
  }
  if (res.valid) {
    box.append(h("div", { class: "valid-word", text: res.valid.text }), unitBox(res.valid.card));
  }
  if (res.kind === "groups") {
    for (const g of res.groups) box.append(renderGroup(g, (c) => unitBox(c)));
    box.append(groupFooter(res));
    return;
  }
  const list = h("div", { class: "col gap-1-5" }, res.items.map((c) => unitBox(c)));
  box.append(list);
  const shown = res.items.length + (res.valid ? 1 : 0);
  const remaining = res.total - shown;
  if (remaining > 0) {
    box.append(h("div", { class: "pager" },
      h("span", { class: "text-xs bold muted", text: `Showing ${fmtInt(res.items.length)} of ${fmtInt(res.total)} words` }),
      h("button", { type: "button", class: "pill small px-4", text: `SHOW ${Math.min(PAGE_SIZE, remaining)} MORE`, onclick: () => { S.limit += PAGE_SIZE; runSearch(false, { keepScroll: true }); } }),
      remaining <= 600 ? h("button", { type: "button", class: "pill pill-blue small px-4", text: `SHOW ALL (${fmtInt(res.total)})`, onclick: () => { S.limit += remaining; runSearch(false, { keepScroll: true }); } }) : null,
    ));
  }
}

function groupVisible(g, gc) {
  return Math.min(g.total, S.group_limits[g.id] ?? Math.max(1, Math.floor(PAGE_SIZE / Math.max(gc, 1))));
}

function renderGroup(g, renderItem) {
  const collapsed = S.collapsed.has(g.id);
  const vis = g.items.length;
  const countTxt = vis < g.total ? `${fmtInt(vis)} / ${fmtInt(g.total)}` : fmtInt(g.total);
  const arrow = h("span", { class: "group-arrow", text: collapsed ? "▸" : "▾" });
  const body = h("div", { class: "group-body" + (collapsed ? " hidden" : "") }, g.items.map(renderItem));
  if (vis < g.total) {
    const rem = g.total - vis;
    body.append(h("button", { type: "button", class: "pill small px-4 self-center", text: `SHOW ${Math.min(PAGE_SIZE, rem)} MORE`,
      onclick: () => { S.group_limits[g.id] = Math.min(g.total, vis + PAGE_SIZE); runSearch(false, { keepScroll: true }); } }));
  }
  const bar = h("div", { class: "group-bar", onclick: () => {
    if (S.collapsed.has(g.id)) S.collapsed.delete(g.id); else S.collapsed.add(g.id);
    const c = S.collapsed.has(g.id);
    body.classList.toggle("hidden", c);
    arrow.textContent = c ? "▸" : "▾";
    syncCollapseButton();
  } }, h("span", { class: "row items-center gap-2" }, arrow, h("span", { class: "group-title", text: g.title })),
    h("span", { class: "text-xs bold muted", text: countTxt }));
  return h("div", { class: "group" }, bar, body);
}

function groupFooter(res) {
  const groups = res.groups, gc = groups.length;
  const visible = groups.reduce((a, g) => a + g.items.length, 0);
  const total = groups.reduce((a, g) => a + g.total, 0);
  const remaining = total - visible;
  if (remaining <= 0) return "";
  const step = Math.max(1, Math.floor(PAGE_SIZE / gc));
  const nextBatch = groups.reduce((a, g) => a + Math.min(step, g.total - g.items.length), 0);
  return h("div", { class: "pager" },
    h("span", { class: "text-xs bold muted", text: `Showing ${fmtInt(visible)} of ${fmtInt(total)} ${res.noun}` }),
    h("button", { type: "button", class: "pill small px-4", text: `SHOW ${fmtInt(nextBatch)} MORE`, onclick: () => {
      for (const g of groups) S.group_limits[g.id] = Math.min(g.total, groupVisible(g, gc) + step);
      runSearch(false, { keepScroll: true });
    } }),
    remaining <= 600 ? h("button", { type: "button", class: "pill pill-blue small px-4", text: `SHOW ALL (${fmtInt(total)})`, onclick: () => {
      for (const g of groups) S.group_limits[g.id] = g.total;
      runSearch(false, { keepScroll: true });
    } }) : null);
}

function activeGroups() {
  const r = S.last;
  return r && (r.kind === "groups" || r.kind === "clever") ? r.groups : [];
}

function syncCollapseButton() {
  const btn = $("btn-collapse-groups"), groups = activeGroups();
  if (!groups.length) { btn.classList.add("hidden"); return; }
  const all = groups.every((g) => S.collapsed.has(g.id));
  btn.classList.remove("hidden");
  btn.textContent = all ? "EXPAND GROUPS" : "COLLAPSE GROUPS";
  const c = all ? "#1565C0" : "#6A1B9A";
  btn.style.background = c; btn.style.borderColor = c; btn.style.color = "#FFFFFF";
}

function definitionUrl(word) {
  const base = S.dictionary_url || S.meta.default_dictionary_url;
  const enc = encodeURIComponent(word).replace(/%20/g, "+");
  return base.includes("{word}") ? base.replaceAll("{word}", enc) : base + enc;
}

function wordButton(c, cls) {
  return h("button", { type: "button", class: `word-btn ${cls}`, title: "Use this word: copy it, mark it used and remove its letters from Available Letters", html: c.title,
    onclick: (e) => { e.stopPropagation(); useWord(c.w); } });
}

function titleBits(c) {
  const bits = [
    wordButton(c, "card-word"),
    h("span", { class: "card-kind", style: `color:${c.color}`, text: `(${c.display})` }),
  ];
  if (c.used) bits.push(h("span", { class: "card-used", title: "Used before", text: "✔" }));
  for (const f of c.flags) bits.push(h("span", { class: "qflag", style: `background:${f.bg}`, title: f.title, text: f.text }));
  return bits;
}

function heartButton(c) {
  return h("button", { type: "button", class: "card-heart" + (c.fav ? " fav" : ""), "data-heart": c.w, text: c.fav ? "♥" : "♡",
    onclick: (e) => { e.stopPropagation(); toggleFavorite(c.w); } });
}

function cardHead(c, { chevron, preview }) {
  const main = h("div", { class: "card-main" }, h("div", { class: "card-title" }, heartButton(c), titleBits(c)));
  if (preview && c.preview.length) {
    const parts = [];
    c.preview.forEach(([val, lbl, tone], i) => {
      if (i) parts.push(h("span", { style: "color:#777777", text: " · " }));
      parts.push(h("span", {}, h("span", { class: `stat-${tone}`, text: val }), lbl ? h("span", { style: "color:#111111", text: ` ${lbl}` }) : null));
    });
    main.append(h("div", { class: "card-preview" }, parts));
  }
  if (c.boost) main.append(h("div", { class: "card-boost", title: `Global upgrades from major quests (apply to every ${c.boost.noun})`, text: `★ ${c.boost.text}` }));
  const actions = h("div", { class: "card-actions" },
    h("button", { type: "button", class: "mini-btn", title: "Copy word, remove its letters from Available Letters, and refresh", text: "USE",
      onclick: (e) => { e.stopPropagation(); useWord(c.w); } }),
    h("a", { class: "mini-btn", href: definitionUrl(c.w), target: "_blank", rel: "noopener", title: `Open definition for '${c.w}'`, text: "DEFINITION",
      onclick: (e) => e.stopPropagation() }));
  const value = h("div", { class: "card-value" }, h("span", { class: "pts-tile", text: `${c.value} VALUE` }), chevron ? h("span", { class: "card-chevron", text: "▸" }) : null);
  return h("div", { class: "card-head" }, main, h("div", { class: "card-right" }, actions, value, h("div", { class: "card-len", text: `${c.len} letters` })));
}

function kindClass(c) { return c.cursed ? "k-cursed" : `k-${c.kind.toLowerCase()}`; }

function unitBox(c) {
  const box = h("div", { class: `unit-box ${kindClass(c)}` }, cardHead(c, { chevron: true, preview: true }));
  let details = null;
  box.addEventListener("click", async () => {
    const open = !box.classList.contains("box-open");
    box.classList.toggle("box-open", open);
    if (open && !details) {
      details = h("div", { class: "details", onclick: (e) => e.stopPropagation() });
      box.append(details);
      await fillDetails(details, c.w);
    }
    if (details) details.classList.toggle("hidden", !open);
  });
  return box;
}

function comboBox(combo) {
  const words = [];
  combo.words.forEach((c, i) => {
    if (i) words.push(h("span", { class: "combo-plus", text: "+" }));
    const bits = [wordButton(c, "text-sm bold"), h("span", { class: "text-xs bold", style: `color:${c.color}`, text: `(${c.display})` })];
    if (c.used) bits.push(h("span", { class: "card-used", title: "Used before", text: "✔" }));
    for (const f of c.flags) bits.push(h("span", { class: "qflag", style: `background:${f.bg}`, title: f.title, text: f.text }));
    words.push(h("span", { class: "combo-word" }, bits));
  });
  const head = h("div", { class: "combo-head" }, h("div", { class: "combo-words" }, words),
    h("div", { class: "row items-center gap-1-5 nowrap" }, h("span", { class: "pts-tile", text: `${combo.value} VALUE` }), h("span", { class: "card-chevron", text: "▸" })));
  const box = h("div", { class: "combo-box" }, head);
  let details = null;
  box.addEventListener("click", async () => {
    const open = !box.classList.contains("box-open");
    box.classList.toggle("box-open", open);
    if (open && !details) {
      details = h("div", { class: "combo-details", onclick: (e) => e.stopPropagation() });
      box.append(details);
      for (const c of combo.words) {
        const d = h("div", { class: "details" });
        details.append(h("div", { class: `combo-unit ${kindClass(c)}` }, cardHead(c, { chevron: false, preview: false }), d));
        fillDetails(d, c.w);
      }
    }
    if (details) details.classList.toggle("hidden", !open);
  });
  return box;
}

const SEP = () => h("div", { class: "det-sep" });

async function fillDetails(box, word) {
  let d;
  try {
    d = await api("/api/word", { w: word, user: userRequest() });
  } catch (e) {
    box.append(h("div", { class: "text-xs", style: "color:#B71C1C", text: `Could not load details: ${e.message}` }));
    return;
  }
  if (d.error) { box.append(h("div", { class: "text-xs", style: "color:#B71C1C", text: d.error })); return; }
  const diff = d.difficulty ? h("div", { class: "difficulty" }, h("span", { class: "muted", text: "Difficulty: " }), h("span", { class: "bold", style: `color:${d.difficulty.color}`, text: d.difficulty.label })) : null;
  const specials = d.specials.map((s) => h("div", { class: "det-line" }, h("span", { class: "stat-pos", text: s.v }), h("span", { text: s.name }), s.crit ? h("span", { text: `(${s.crit})` }) : null));
  if (d.kind === "TOWER" || d.kind === "HARVESTER") {
    const left = h("div", { class: "col gap-0-5", style: "min-width:0" });
    if (d.kind === "HARVESTER" && d.resources && d.resources.length) {
      left.append(h("div", { class: "row wrap items-center pb-1", style: "gap:16px" }, d.resources.map((r) =>
        h("span", { class: "row items-center gap-1-5" }, h("span", { class: "res-dot", style: `background:${r.bg};color:${r.fg}`, text: r.letter }), h("span", { class: "text-sm bold", text: r.name })))));
    }
    left.append(...specials);
    if (left.childNodes.length || diff) box.append(h("div", { class: "det-top" }, left, diff));
    if (d.kind === "TOWER" && d.cursed && d.curse_effects.length) {
      box.append(SEP(), h("span", { class: "field-lbl", text: "Possible Curse Effects" }), h("div", { class: "col gap-0-5" }, d.curse_effects.map((e) => h("div", { class: "text-sm", text: e }))));
    }
    box.append(SEP(), h("span", { class: "field-lbl", text: d.grid_title }),
      h("div", { class: "stat-grid" }, d.grid.map(([l, v, t]) => h("div", {}, h("span", { class: "muted", text: `${l}:` }), h("span", { class: `stat-${t}`, text: v })))));
  } else if (!d.deltas.length) {
    box.append(h("div", { class: "text-sm", style: "color:#666666", text: "No modifier effects defined." }));
  } else {
    for (const x of d.deltas) {
      box.append(h("div", { class: "det-line" }, h("span", { class: "stat-pos", text: x.v }), h("span", { text: x.name }),
        x.op ? h("span", { class: "op-note", text: `(${x.op})` }) : null, x.crit ? h("span", { text: `(${x.crit})` }) : null));
    }
  }
  if (d.upgrades) {
    box.append(SEP(), h("span", { class: "field-lbl", text: "LETTER UPGRADES APPLIED" }),
      h("div", { class: "row wrap items-center gap-1-5" }, d.upgrades.map((u) => h("span", { class: "upg-chip static", style: `background:${u.bg};border-color:${u.border}`, text: u.text }))));
  }
  if (d.semantic) renderSemantic(box, word, d.semantic);
}

function renderSemantic(box, word, sem) {
  box.append(SEP());
  const st = { filter: "", limit: SEMANTIC_PAGE_SIZE, items: sem.items, ready: sem.ready };
  const title = h("span", { class: "field-lbl" });
  const filter = h("input", { class: "inp sem-filter", type: "search", placeholder: "SEARCH", autocomplete: "off", spellcheck: "false" });
  filter.addEventListener("input", () => { st.filter = filter.value; st.limit = SEMANTIC_PAGE_SIZE; refresh(); });
  const list = h("div", { class: "col gap-1-5" });
  box.append(h("div", { class: "col gap-1-5" }, h("div", { class: "sem-head" }, title, filter), list));
  function refresh() {
    const q = st.filter.trim().toLowerCase();
    const filtered = q ? st.items.filter((it) => it[3].includes(q)) : st.items;
    title.textContent = st.ready ? `SEMANTIC BONUSES (${fmtInt(st.items.length)} TOTAL)` : "SEMANTIC BONUSES (INDEXING...)";
    filter.classList.toggle("hidden", !(st.items.length || !st.ready));
    list.replaceChildren();
    if (!st.ready) list.append(h("div", { class: "row items-center gap-2 text-xs muted" }, h("span", { class: "spinner purple" }), "Indexing semantic bonuses in background..."));
    if (!filtered.length) {
      if (st.ready) list.append(h("div", { class: "text-xs", style: "color:#666666", text: q ? "No matching semantic bonuses." : "No semantic bonuses for this word." }));
      return;
    }
    const visible = filtered.slice(0, st.limit);
    list.append(h("div", { class: "sem-list" }, visible.map(([w, pct, color]) =>
      h("span", { class: "sem-chip", style: `border-color:${color}` }, h("span", { style: `color:${color}`, text: w }), h("span", { class: "sem-pct", text: `+${pct}%` })))));
    const rem = filtered.length - visible.length;
    if (rem > 0) {
      list.append(h("div", { class: "row items-center justify-between gap-2" },
        h("span", { class: "text-xs muted", text: `Showing ${fmtInt(visible.length)} of ${fmtInt(filtered.length)}` }),
        h("button", { type: "button", class: "pill small", text: `SHOW ${Math.min(SEMANTIC_PAGE_SIZE, rem)} MORE`, onclick: () => { st.limit += SEMANTIC_PAGE_SIZE; refresh(); } })));
    }
  }
  refresh();
  if (!st.ready) {
    const poll = async () => {
      if (!box.isConnected) return;
      try {
        const d = await api("/api/word", { w: word, user: userRequest() });
        if (d.semantic && d.semantic.ready) { st.items = d.semantic.items; st.ready = true; refresh(); return; }
      } catch (e) { /* retry */ }
      setTimeout(poll, 1000);
    };
    setTimeout(poll, 1000);
  }
}

function renderBanner(b) {
  const fav = $("lbl-fav-count"), cur = $("lbl-curse-count"), row = $("quest-counts-row");
  row.replaceChildren();
  fav.classList.toggle("hidden", !(b && b.fav));
  cur.classList.toggle("hidden", !(b && b.cursed));
  if (!b) return;
  fav.textContent = b.fav || "";
  cur.textContent = b.cursed || "";
  for (const q of b.quests) {
    row.append(h("span", { class: "row items-center gap-1 nowrap", title: q.title },
      h("span", { class: "qflag", style: `background:${q.bg}`, text: q.tag }),
      h("span", { class: "text-xs bold", style: `color:${q.fg}`, text: q.text })));
  }
}

// ---- Actions on words ----
function toggleFavorite(word) {
  const w = word.trim().toLowerCase();
  if (!w) return;
  const res = { fav: !S.favorites.has(w) };
  if (res.fav) S.favorites.add(w); else S.favorites.delete(w);
  saveUser();
  if (S.favorites_only) { runSearch(false, { keepScroll: true }); return; }
  document.querySelectorAll(".card-heart").forEach((b) => {
    if (b.dataset.heart !== word) return;
    b.textContent = res.fav ? "♥" : "♡";
    b.classList.toggle("fav", res.fav);
  });
  // The heart was clicked on a shown result, so the word is one of the current matches.
  const b = S.last && S.last.banner;
  if (b) {
    b.fav_n = Math.max(0, (b.fav_n || 0) + (res.fav ? 1 : -1));
    b.fav = b.fav_n ? `♥ ${plural(b.fav_n, "favorite", "favorites")} found` : null;
    renderBanner(b);
  }
}

function consumeWordLetters(available, word) {
  const chars = [...available].filter(isRackChar).map((c) => c.toUpperCase());
  if (!chars.length) return ["", 0];
  let consumed = 0;
  for (const needed of word.toUpperCase()) {
    if (needed < "A" || needed > "Z") continue;
    for (const token of [needed, "?", "*"]) {
      const i = chars.indexOf(token);
      if (i >= 0) { chars.splice(i, 1); consumed++; break; }
    }
  }
  return [chars.join(""), consumed];
}

function copyText(text) {
  if (navigator.clipboard && navigator.clipboard.writeText) {
    navigator.clipboard.writeText(text).catch(() => fallbackCopy(text));
  } else fallbackCopy(text);
}
function fallbackCopy(text) {
  const a = h("textarea", { style: "position:fixed;opacity:0" });
  a.value = text;
  document.body.append(a);
  a.select();
  try { document.execCommand("copy"); } catch (e) { /* ignore */ }
  a.remove();
}

async function useWord(word) {
  copyText(word);
  const w = word.trim().toLowerCase();
  if (w && !S.used.has(w)) {
    S.used.add(w);
    saveUser();
    syncControls();
  }
  const [remaining, removed] = consumeWordLetters(S.form.letters || S.applied.letters, word);
  S.form.letters = remaining;
  $("inp-letters").value = remaining;
  S.applied.letters = remaining;
  updateLetterCount();
  updatePending();
  if (removed > 0) notify(`Used ${word.toUpperCase()} — copied & removed ${removed} letters (${remaining.length} left)`, "positive", 2200);
  else notify(`Copied ${word.toUpperCase()} to clipboard`, "info", 1800);
  runSearch(true);
}

// ---- Quests ----
function slotColors(i) { return S.meta.slot_colors[i]; }
function questKind(i) { const q = S.qview.quests[i]; return q && q.label !== undefined && q.kind === S.quests[i].kind ? q : null; }

async function saveQuests({ search = true, resetPages = true } = {}) {
  saveUser();
  if (!search) { renderQuests(); return; }
  await runSearch(resetPages, { keepScroll: !resetPages });
}

function qflag(i, text, title) {
  return h("span", { class: "qflag", style: `background:${slotColors(i)[0]}`, title: title || null, text });
}

function renderQuests() {
  if (!S.meta) return;
  $("btn-quest-collapse").textContent = S.quest_collapsed ? "▸" : "▾";
  setPill($("btn-quest-only"), S.quest_only);
  const boosts = $("quest-boosts");
  boosts.classList.toggle("hidden", !S.boosts.length);
  boosts.replaceChildren(h("span", { class: "field-lbl", text: "GLOBAL UPGRADES" }),
    S.qview.boosts.map((b, idx) => h("span", { class: "boost-chip" }, h("span", { text: b.text }),
      h("button", { type: "button", title: "Remove", text: "✕", onclick: () => { S.boosts.splice(idx, 1); saveQuests({ resetPages: false }); } }))));
  const summary = $("quest-summary");
  const parts = S.qview.quests.map((q, i) => [q, i]).filter(([q, i]) => questKind(i));
  summary.classList.toggle("hidden", !(S.quest_collapsed && parts.length));
  summary.replaceChildren(...parts.map(([q, i]) => h("span", { class: "row items-center gap-1 nowrap" }, qflag(i, S.meta.slot_tags[i]),
    h("span", { class: "text-xs bold", style: "color:#333333", text: q.title + (i === 0 && q.done ? " ✓" : "") }))));
  const body = $("quest-body");
  body.classList.toggle("hidden", S.quest_collapsed);
  body.replaceChildren(...[0, 1, 2].map(renderQuestSlot));
  if (S.last) { renderQuestCounts(S.last.quest_counts || []); renderMystery(S.last.mystery || {}); }
}

function select(options, value, onchange, cls = "inp sel") {
  const s = h("select", { class: cls }, options.map(([v, l]) => h("option", { value: v, text: l })));
  s.value = value;
  s.addEventListener("change", () => onchange(s.value));
  return s;
}

function renderQuestSlot(i) {
  const q = S.quests[i], d = questKind(i), [bg, fg] = slotColors(i);
  const done = i === 0 && q.done;
  const slot = h("div", { class: "qslot" + (done ? " qslot-done" : ""), style: `border-top:3px solid ${bg}` });
  const head = h("div", { class: "row items-center gap-2 nowrap" },
    h("span", { class: "field-lbl", style: `color:${fg}`, text: S.meta.slot_names[i] }),
    h("span", { class: "text-xs bold muted", id: `quest-count-${i}` }), h("span", { class: "grow" }));
  if (i === 0 && d) {
    if (done) {
      head.append(h("span", { class: "text-xs bold", style: "color:#2E7D32", text: "✓ COMPLETE" }),
        h("button", { type: "button", class: "pill small", title: "Mark the major quest as not finished", text: "UNDO", onclick: () => questAction("undo") }));
    } else {
      head.append(h("button", { type: "button", class: "pill small", title: "Mark the major quest as finished", text: "✓ DONE", onclick: () => questAction("done") }));
    }
  }
  slot.append(head);
  slot.append(select(S.meta.kind_options[i], q.kind, (v) => {
    S.quests[i] = { ...emptyQuest(), kind: v };
    saveQuests();
  }));
  if (d && d.title !== d.label) slot.append(h("div", { class: "text-sm bold", text: d.title }));
  if (d && d.pool) {
    slot.append(h("span", { class: "field-lbl", text: "LETTER" }),
      select([["", "Pick the letter…"], ...[...d.pool].map((c) => [c, c])], q.letter, (v) => { q.letter = v; saveQuests(); }));
  }
  if (q.kind === "SpecificWord") {
    slot.append(h("span", { class: "field-lbl", text: "WORD" }),
      select([["", "Any of the 24 goal words"], ...S.meta.goal_words.map((w) => [w, w.toUpperCase()])], q.goal, (v) => { q.goal = v; saveQuests(); }));
  }
  if (q.kind === "DefinitionWord") {
    const inp = h("input", { class: "inp grow", type: "text", placeholder: "Type or paste the definition…", autocomplete: "off" });
    inp.value = q.def_query;
    inp.addEventListener("input", () => {
      clearTimeout(inp.t);
      inp.t = setTimeout(async () => {
        q.def_query = inp.value;
        q.pick = "";
        saveUser();
        runSearch(true);
      }, 250);
    });
    const len = select([["", "4–5"], ["4", "4"], ["5", "5"]], q.def_len, (v) => { q.def_len = v; q.pick = ""; saveQuests(); }, "inp sel");
    len.style.width = "96px";
    len.title = "Word length shown in the quest";
    slot.append(h("span", { class: "field-lbl", text: "DEFINITION (OPTIONAL)" }), h("div", { class: "row items-center gap-1 nowrap" }, inp, len),
      h("div", { class: "col gap-0-5", id: `mystery-${i}` }));
  }
  if (done) slot.append(rewardBox());
  if (d) slot.append(h("div", { class: "text-xs", style: "color:#666666", text: d.desc + (d.board ? " Not decided by words, so no words are flagged." : "") }));
  return slot;
}

function rewardBox() {
  const q0 = S.quests[0];
  if (q0.reward) {
    const txt = q0.reward === "mod" ? "third mod slot on one building" : "global upgrade added (listed above)";
    return h("div", { class: "row items-center gap-2" }, h("span", { class: "text-xs bold", style: "color:#2E7D32", text: `Reward: ${txt}` }),
      h("button", { type: "button", class: "link-btn", text: "change", onclick: () => questAction("reward-reset") }));
  }
  const buffs = S.meta.global_buffs;
  const val = h("input", { class: "inp", type: "number", step: "0.25", min: "0", title: "Value shown on the card", style: "width:112px" });
  val.value = buffs[0].value;
  const sel = select(buffs.map((b) => [b.key, b.label]), buffs[0].key, (v) => { const b = buffs.find((x) => x.key === v); if (b) val.value = b.value; });
  sel.style.width = "100%";
  return h("div", { class: "reward-box" },
    h("div", { class: "text-sm bold", text: "Which reward did you take?" }),
    h("div", { class: "text-xs", style: "color:#666666", text: "Pick the global upgrade card you took. It's added to every matching word below." }),
    sel,
    h("div", { class: "row items-center gap-2 nowrap" }, val,
      h("button", { type: "button", class: "pill pill-blue small", text: "ADD UPGRADE", onclick: () => questAction("add-boost", sel.value, val.value) })),
    h("button", { type: "button", class: "pill small self-start", text: "TOOK THE 3RD MOD SLOT INSTEAD", onclick: () => questAction("mod-slot") }));
}

function questAction(action, key, value) {
  const q0 = S.quests[0];
  if (action === "done") { q0.done = true; q0.reward = ""; }
  else if (action === "undo") { q0.done = false; q0.reward = ""; }
  else if (action === "mod-slot") q0.reward = "mod";
  else if (action === "reward-reset") q0.reward = "";
  else if (action === "add-boost") {
    const v = parseFloat(value);
    if (!S.meta.global_buffs.some((b) => b.key === key) || !(v > 0)) { notify("Enter the upgrade's value from the card.", "warning"); return; }
    S.boosts.push({ key, value: v });
    q0.reward = "global";
    saveQuests({ resetPages: false }).then(() => {
      const b = S.qview.boosts[S.qview.boosts.length - 1];
      if (b) notify(`Added ${b.text}`, "positive");
    });
    return;
  }
  saveQuests({ resetPages: false });
}

function renderQuestCounts(counts) {
  for (let i = 0; i < 3; i++) {
    const lbl = $(`quest-count-${i}`);
    if (!lbl) continue;
    const d = questKind(i), n = counts[i];
    lbl.textContent = d && !d.board && n !== null && n !== undefined ? plural(n, "word", "words") : "";
  }
}

function renderMystery(m) {
  for (let i = 0; i < 3; i++) {
    const box = $(`mystery-${i}`);
    if (!box) continue;
    const v = m[String(i)];
    box.replaceChildren();
    if (!v) continue;
    const pickBtn = (w, inner, on) => h("button", { type: "button", class: "qhit" + (on ? " qhit-on" : ""), title: on ? "Click to unlock" : null, html: inner,
      onclick: () => { const q = S.quests[i]; q.pick = q.pick === w ? "" : w; saveQuests(); } });
    if (v.pick) { box.append(pickBtn(v.pick.w, `<b>${esc(v.pick.w.toUpperCase())}</b> <span style="color:#666">${esc(v.pick.d)}</span>`, true)); continue; }
    if (v.missing) { box.append(h("div", { class: "text-xs", style: "color:#B71C1C", text: "Definitions file not found (game_data/mystery_defs.json)." })); continue; }
    if (v.none) { box.append(h("div", { class: "text-xs", style: "color:#666666", text: "No definition matches. Try fewer or different words." })); continue; }
    if (!v.items) continue;
    box.append(h("div", { class: "text-xs", style: "color:#666666", text: v.head }));
    for (const it of v.items) {
      const can = it.makeable ? " <span style='color:#2E7D32;font-weight:700'>✓ makeable</span>" : "";
      box.append(pickBtn(it.w, `<b>${esc(it.w.toUpperCase())}</b>${can} <span style="color:#666">${esc(it.d)}</span>`, false));
    }
  }
}

// ---- Letter upgrades ----
function upgSelections() { return { ...(S.server.upgrades.selections || {}) }; }

async function saveUpgrades(sel) {
  let st;
  try { st = await api("/api/upgrades", { selections: sel }); } catch (e) { notify(`Could not apply upgrades: ${e.message}`, "negative"); return; }
  applyServerState(st);
  renderUpgrades();
  runSearch(false, { keepScroll: true });
}

function upgTiers(ch, key) { return ((S.server.upgrades.letters[ch] || {}).buffs || {})[key] || []; }

function stepTier(ch, delta) {
  const sel = upgSelections(), cur = sel[ch];
  if (!cur) return;
  const avail = upgTiers(ch, cur[0]).map((t) => t[0]);
  if (!avail.length) return;
  const idx = Math.max(0, avail.indexOf(cur[1]));
  const nxt = idx + delta;
  if (nxt < 0) delete sel[ch];
  else if (nxt < avail.length) sel[ch] = [cur[0], avail[nxt]];
  else return;
  saveUpgrades(sel);
}

function renderUpgrades() {
  const U = S.server.upgrades, grid = $("upg-grid"), picker = $("upg-picker"), summary = $("upg-summary");
  $("upg-tier-legend").replaceChildren(...S.meta.default_tiers.map((t) => h("span", { class: "upg-chip static", style: `background:${t.color};border-color:${t.border};font-size:10px`, text: t.name })));
  grid.replaceChildren(); picker.replaceChildren(); summary.replaceChildren();
  if (!U.loaded) {
    grid.append(h("div", { class: "text-xs bold", style: "color:#B71C1C;padding:16px 0", text: "Upgrade data is not loaded. Link the game folder or load upgrades.json in Options." }));
    return;
  }
  const sel = U.selections, tierInfo = (t) => U.tiers[String(t)];
  const valOf = (ch, key, tier) => (upgTiers(ch, key).find((x) => x[0] === tier) || [])[1] ?? 0;
  const txtOf = (ch, key, tier) => (upgTiers(ch, key).find((x) => x[0] === tier) || [])[2] ?? "";
  const label = (key) => (U.buff_types.find((b) => b.key === key) || { label: key }).label;
  const tiles = h("div", { class: "letter-grid" });
  for (const ch of ALPHABET) {
    const cur = sel[ch], pts = U.letters[ch].pts;
    const top = h("div", { class: "tier-slot" }), bottom = h("div", { class: "tier-slot" });
    let style = "", tip = `Click to select an upgrade for ${ch}`;
    if (cur) {
      const avail = upgTiers(ch, cur[0]).map((t) => t[0]);
      const idx = Math.max(0, avail.indexOf(cur[1]));
      const canUp = idx + 1 < avail.length;
      top.append(h("button", { type: "button", class: "tier-btn", text: "+", disabled: !canUp,
        title: canUp ? `Upgrade ${ch} to ${tierInfo(avail[idx + 1]).name}` : "Already at max tier for this upgrade", onclick: () => stepTier(ch, 1) }));
      bottom.append(h("button", { type: "button", class: "tier-btn", text: "−",
        title: idx > 0 ? `Downgrade ${ch} to ${tierInfo(avail[idx - 1]).name}` : `Remove upgrade from ${ch}`, onclick: () => stepTier(ch, -1) }));
      const ti = tierInfo(cur[1]);
      style = `background:${ti.color};border-color:${ti.border}`;
      tip = `${ch}: ${ti.name} ${label(cur[0])} (${txtOf(ch, cur[0], cur[1])}) — click to change`;
    }
    const tile = h("div", { class: "letter-tile" + (S.upgSelected === ch ? " letter-tile-selected" : ""), style, title: tip,
      onclick: () => { S.upgSelected = ch; renderUpgrades(); } }, h("span", { class: "letter-char", text: ch }), h("span", { class: "letter-pts", text: pts }));
    tiles.append(h("div", { class: "letter-slot" }, top, tile, bottom));
  }
  grid.append(tiles);

  const sc = S.upgSelected;
  if (!sc) {
    picker.append(h("div", { class: "text-xs muted", text: "Click any letter tile above to select its upgrade type." }));
  } else {
    const cur = sel[sc];
    const left = h("div", { class: "row items-center gap-2" }, h("span", { class: "field-lbl", text: `SELECT UPGRADE FOR "${sc}"` }));
    if (cur) {
      const ti = tierInfo(cur[1]);
      left.append(h("span", { class: "upg-chip static", style: `background:${ti.color};border-color:${ti.border}`, text: `${ti.name} ${label(cur[0])} (${txtOf(sc, cur[0], cur[1])})` }));
    }
    picker.append(h("div", { class: "row wrap items-center justify-between gap-2" }, left,
      cur ? h("button", { type: "button", class: "pill small", text: "REMOVE UPGRADE", onclick: () => { const s = upgSelections(); delete s[sc]; saveUpgrades(s); } }) : null));
    const choices = h("div", { class: "upgrade-grid" });
    for (const b of U.buff_types) {
      const tiers = upgTiers(sc, b.key);
      let vals = tiers.filter((t) => t[2] !== null).map((t) => t[2]).join(" / ");
      if (tiers.length === 1) vals = `${vals} (${tierInfo(tiers[0][0]).name} only)`;
      const active = cur && cur[0] === b.key;
      choices.append(h("div", { class: "upgrade-choice" + (active ? " upgrade-choice-active" : ""), onclick: () => {
        if (!tiers.length) return;
        const s = upgSelections(), prev = s[sc];
        if (prev && prev[0] === b.key && tiers.some((t) => t[0] === prev[1])) return;
        s[sc] = [b.key, tiers[0][0]];
        saveUpgrades(s);
      } }, h("span", { class: "upg-label", text: b.label }), h("span", { class: "upg-vals", text: vals })));
    }
    picker.append(choices);
  }

  const letters = Object.keys(sel).sort();
  if (!letters.length) summary.append(h("span", { class: "text-xs", style: "color:#666666", text: "No letter upgrades active." }));
  for (const ch of letters) {
    const [key, tier] = sel[ch], ti = tierInfo(tier);
    summary.append(h("span", { class: "upg-chip", style: `background:${ti.color};border-color:${ti.border}`, text: `${ch}: ${txtOf(ch, key, tier)} ${label(key)}`,
      onclick: () => { S.upgSelected = ch; renderUpgrades(); } }));
  }
  void valOf;
}

// ---- Options dialog ----
function buildFileLoaders() {
  const box = $("file-loaders");
  for (const [key, title, desc, accept] of FILE_LOADERS) {
    const input = h("input", { type: "file", accept });
    input.addEventListener("change", async () => {
      const file = input.files[0];
      input.value = "";
      if (!file) return;
      let res;
      try {
        const resp = await fetch(`/api/upload?key=${key}&name=${encodeURIComponent(file.name)}`, { method: "POST", body: file });
        res = await resp.json();
      } catch (e) { res = { error: `Could not load file: ${e.message}` }; }
      report(res, res.message);
      await afterFileChange();
    });
    box.append(h("div", { class: "col gap-1" },
      h("span", { class: "opt-title", text: title }),
      h("div", { class: "text-xs muted relaxed", text: desc }),
      h("div", { class: "row wrap items-center justify-between gap-2" },
        h("span", { class: "file-chip bad", id: `file-${key}`, text: "File not loaded" }),
        h("label", { class: "load-btn", id: `load-${key}` }, "LOAD", input))),
      h("div", { class: "sep" }));
  }
}

async function afterFileChange() {
  await refreshState();
  S.applied = snapshotForm();
  updatePending();
  runSearch(true);
}

function saveDictionary(url, label) {
  S.dictionary_url = normalizeDictionaryUrl(url);
  saveUser();
  notify(label(S.dictionary_url), "positive", 3000);
  $("inp-dictionary").value = S.dictionary_url;
  if (S.last) renderSearch(S.last);
}

// ---- View state in localStorage ----
function persistViewState() {
  if (!S.restored) return;
  try {
    localStorage.setItem(VIEW_STATE_KEY, JSON.stringify({ letters: S.applied.letters, kinds: [...S.kinds].sort(), clever: S.clever }));
  } catch (e) { /* ignore */ }
}

function restoreViewState() {
  let st = null;
  try { st = JSON.parse(localStorage.getItem(VIEW_STATE_KEY) || "null"); } catch (e) { st = null; }
  if (st && typeof st === "object") {
    S.form.letters = String(st.letters || "");
    $("inp-letters").value = S.form.letters;
    const kinds = (st.kinds || []).filter((k) => k in KIND_COLORS);
    if (kinds.length) S.kinds = new Set(kinds);
    S.clever = !!st.clever;
  }
  S.restored = true;
}

// ---- Tooltips for field help ----
function wireHelp() {
  const tip = $("tip");
  document.querySelectorAll("[data-help]").forEach((el) => {
    el.addEventListener("mouseenter", () => {
      tip.textContent = FIELD_HELP[el.dataset.help];
      tip.classList.remove("hidden");
      const r = el.getBoundingClientRect();
      const left = Math.min(r.left, window.innerWidth - tip.offsetWidth - 8);
      tip.style.left = `${Math.max(8, left)}px`;
      tip.style.top = `${r.bottom + 6}px`;
    });
    el.addEventListener("mouseleave", () => tip.classList.add("hidden"));
  });
}

// ---- Wiring ----
function wire() {
  const deferred = (id, key) => $(id).addEventListener("input", (e) => { S.form[key] = e.target.value; if (key === "letters") updateLetterCount(); updatePending(); });
  deferred("inp-letters", "letters");
  deferred("inp-contains", "contains");
  deferred("inp-starts", "starts");
  deferred("inp-ends", "ends");
  for (const id of ["inp-letters", "inp-contains", "inp-starts", "inp-ends"]) {
    $(id).addEventListener("keydown", (e) => { if (e.key === "Enter") findWords(); });
  }
  $("btn-find").onclick = findWords;
  $("btn-reset").onclick = resetAll;
  document.querySelectorAll("[data-kind]").forEach((b) => (b.onclick = () => {
    const k = b.dataset.kind;
    if (S.kinds.has(k)) S.kinds.delete(k); else S.kinds.add(k);
    syncControls(); runSearch(true);
  }));
  $("btn-clever").onclick = () => { S.clever = !S.clever; syncControls(); runSearch(true); };
  $("sel-sort").onchange = (e) => { S.sort_mode = e.target.value; runSearch(true); };
  $("sel-order").onchange = (e) => { S.descending = e.target.value === "desc"; runSearch(true); };
  $("btn-group").onclick = () => { S.group = !S.group; syncControls(); runSearch(true); };
  $("btn-two").onclick = () => { S.two_letter = !S.two_letter; syncLengthOptions(); syncControls(); runSearch(true); };
  $("btn-collapse-groups").onclick = () => {
    const groups = activeGroups();
    if (!groups.length) return;
    const all = groups.every((g) => S.collapsed.has(g.id));
    for (const g of groups) { if (all) S.collapsed.delete(g.id); else S.collapsed.add(g.id); }
    renderSearch(S.last);
  };
  $("btn-used-only").onclick = () => { if (!usedAvailable()) return; S.used_only = !S.used_only; if (S.used_only) S.hide_used = false; syncControls(); runSearch(true); };
  $("btn-hide-used").onclick = () => { if (!usedAvailable()) return; S.hide_used = !S.hide_used; if (S.hide_used) S.used_only = false; syncControls(); runSearch(true); };
  $("btn-favorites").onclick = () => { S.favorites_only = !S.favorites_only; syncControls(); runSearch(true); };
  $("btn-in-order").onclick = () => { S.form.in_order = !S.form.in_order; syncControls(); };
  $("btn-exact").onclick = () => { S.form.exact = !S.form.exact; syncControls(); };
  for (const [id, key] of [["sel-min-len", "min_len"], ["sel-max-len", "max_len"]]) {
    $(id).onchange = (e) => {
      S.form[key] = e.target.value;
      const snap = snapshotForm();
      S.applied.min_len = snap.min_len; S.applied.max_len = snap.max_len;
      updatePending(); runSearch(true);
    };
  }
  document.querySelectorAll("[data-effect]").forEach((b) => (b.onclick = () => {
    const ef = b.dataset.effect, i = S.form.effects.indexOf(ef);
    if (i >= 0) S.form.effects.splice(i, 1); else S.form.effects.push(ef);
    S.applied.effects = [...S.form.effects];
    syncControls(); runSearch(true);
  }));
  $("btn-effect-mode").onclick = () => { S.form.effect_any = !S.form.effect_any; S.applied.effect_any = S.form.effect_any; syncControls(); runSearch(true); };

  $("btn-quest-collapse").onclick = () => { S.quest_collapsed = !S.quest_collapsed; saveQuests({ search: false }); };
  $("btn-quest-only").onclick = () => { S.quest_only = !S.quest_only; saveQuests(); };
  $("btn-quest-new").onclick = () => { S.quests = [0, 1, 2].map(emptyQuest); saveQuests(); };
  $("btn-quest-help").onclick = () => $("dlg-quests").showModal();

  $("btn-settings").onclick = () => {
    $("inp-dictionary").value = S.dictionary_url || S.meta.default_dictionary_url;
    $("dlg-settings").showModal();
  };
  $("btn-upgrades").onclick = () => { renderUpgrades(); $("dlg-upgrades").showModal(); };
  $("btn-upg-clear").onclick = () => { if (Object.keys(upgSelections()).length) saveUpgrades({}); };
  document.querySelectorAll("[data-close]").forEach((b) => (b.onclick = () => b.closest("dialog").close()));
  document.querySelectorAll("dialog").forEach((d) => d.addEventListener("click", (e) => { if (e.target === d) d.close(); }));

  $("btn-dict-save").onclick = () => saveDictionary($("inp-dictionary").value, (u) => `Dictionary link saved: ${u}`);
  $("inp-dictionary").addEventListener("keydown", (e) => { if (e.key === "Enter") $("btn-dict-save").click(); });
  $("btn-dict-default").onclick = () => saveDictionary(S.meta.default_dictionary_url, (u) => `Dictionary link reset to default (${u})`);
}

function findWords() {
  S.applied = snapshotForm();
  updatePending();
  runSearch(true);
}

function resetAll() {
  S.form = { letters: "", contains: "", in_order: false, exact: false, starts: "", ends: "", min_len: "ALL", max_len: "ALL", effects: [], effect_any: false };
  for (const id of ["inp-letters", "inp-contains", "inp-starts", "inp-ends"]) $(id).value = "";
  S.kinds = new Set(["TOWER", "HARVESTER", "MOD"]);
  S.sort_by = "points"; S.sort_mode = "value"; S.descending = true;
  S.group = false; S.two_letter = false; S.clever = false;
  S.favorites_only = false; S.used_only = false; S.hide_used = false;
  S.stats.clear();
  syncLengthOptions();
  S.applied = snapshotForm();
  syncControls();
  runSearch(true);
}

async function init() {
  wire();
  wireHelp();
  try {
    S.meta = await api("/api/meta");
  } catch (e) {
    notify(`Could not reach the word finder: ${e.message}`, "negative", 10000);
    return;
  }
  $("quest-table-major").innerHTML = S.meta.quest_table_major;
  $("quest-table-minor").innerHTML = S.meta.quest_table_minor;
  buildStatFilters();
  buildFileLoaders();
  loadUser();
  restoreViewState();
  S.applied = snapshotForm();
  await refreshState();
  if (S.server.loading) {
    showLoading();
    while (S.server.loading) {
      await new Promise((r) => setTimeout(r, 400));
      await refreshState();
    }
  }
  S.applied = snapshotForm();
  syncControls();
  runSearch(true);
}

init();
