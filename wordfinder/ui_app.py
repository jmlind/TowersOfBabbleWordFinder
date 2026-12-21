"""NiceGUI web/native UI for Towers of Babble Word Finder."""

import asyncio
import html
import json
import threading
from typing import Any, Callable, Dict, List, Optional, Set, Tuple

from .config import (
    DEFAULT_DICTIONARY_URL,
    DIFFICULTY_COLORS,
    FIELD_HELP,
    HARVESTER_DEFAULTS,
    HIDDEN_STAT_FILTERS,
    KIND_META,
    RESOURCE_COLORS,
    RESOURCE_FILTER_OPTIONS,
    SCRABBLE_POINTS,
    SORT_MODE_OPTIONS,
    STAT_FILTER_BITS,
    STAT_FILTER_TOOLTIPS,
    STAT_FILTERS,
    TOWER_DEFAULTS,
    build_definition_url,
    consume_word_letters,
    fmt_num,
    format_crit_summary,
    format_file_size,
    lighten_stat_filter_color,
    normalize_dictionary_url,
    pretty_name,
)
from .database import DB_LOAD_EVENT, GLOBAL_DB, UnitRecord, autoload_database, is_autoload_started
from .game_extractor import build_cursed_units_from_text, clean_folder_path
from .quests import (
    GLOBAL_BUFF_BY_KEY,
    GLOBAL_BUFFS,
    MYSTERY,
    QUEST_GOAL_WORDS,
    QUEST_KINDS,
    SCOPE_TEXT,
    SLOT_COLORS,
    SLOT_NAMES,
    SLOT_TAGS,
    QuestSlot,
    active_word_quests,
    boost_text,
    boosts_for,
    kind_options,
    normalize_boosts,
    quest_hits,
)
from .solver import find_exact_word_combinations
from .storage import (
    load_user_data_json,
    normalize_user_data,
    resolve_legacy_favorites_path,
    resolve_user_data_path,
    save_user_data_json,
    validate_units_json,
)
from .styles import get_custom_css
from .upgrades import DEFAULT_TIERS

PAGE_SIZE = 200
_VIEW_STATE_KEY = "babble_view_state"
SEMANTIC_PAGE_SIZE = 60
_ALPHABET = "ABCDEFGHIJKLMNOPQRSTUVWXYZ"
_FILE_SUMMARY_LABELS = {
    "units": "UNITS JSON",
    "cursed": "CURSED WORDS JSON",
    "blacklist": "BLACKLIST TXT",
    "semantic": "SEMANTIC JSON",
    "upgrades": "UPGRADES JSON",
    "user_data": "USER DATA JSON",
}


def build_nicegui_app():
    from nicegui import app, background_tasks, ui
    from nicegui.translations import translations as nicegui_translations

    for entry in nicegui_translations.values():
        entry["connection_lost"] = "Please wait."
        entry["trying_to_reconnect"] = "The program is loading..."

    class FinderSession:
        def __init__(self):
            self._last_persisted_state: Optional[Dict[str, Any]] = None
            self._view_state_ready = False  # no saving until the saved state was read back
            self.user_data_path = resolve_user_data_path()
            self.user_data: Dict[str, Any] = {
                "version": 1,
                "favorites": [],
                "used_words": [],
                "dictionary_url": DEFAULT_DICTIONARY_URL,
                "game_folder": "",
            }
            self.user_data_size_bytes: Optional[int] = None
            self.user_data_loaded = False
            self._load_initial_user_data()

            self.favorites: Set[str] = set(self.user_data["favorites"])
            self.used_words: Set[str] = set(self.user_data.get("used_words", []))
            self.dictionary_url: str = normalize_dictionary_url(
                self.user_data.get("dictionary_url", DEFAULT_DICTIONARY_URL)
            )
            self.game_folder: str = clean_folder_path(self.user_data.get("game_folder", ""))

            # Deferred form state (applied on Find Words / Reset / Use)
            self.form_letters = ""
            self.form_contains = ""
            self.form_in_order = False
            self.form_exact_amount = False
            self.form_starts = ""
            self.form_ends = ""
            self.form_min_len = "ALL"
            self.form_max_len = "ALL"
            self.form_effects: List[str] = []
            self.form_effect_any = False
            self.applied_query: Dict[str, Any] = self._snapshot_form()

            # Immediate-update controls
            self.selected_kinds: Set[str] = {"TOWER", "HARVESTER", "MOD"}
            self.sort_by = "points"
            self.sort_mode = "value"
            self.descending = True
            self.group_by_length = False
            self.show_two_letter_words = False
            self.clever_mode = False
            self.favorites_only = False
            self.used_only = False
            self.hide_used = False
            self.selected_stat_filters: Set[str] = set()
            self.stat_filter_counts: Dict[str, int] = {}
            self.letter_upgrades: Dict[str, Tuple[str, int]] = {
                ch.upper(): (bkey, tier) for ch, (bkey, tier, _val) in GLOBAL_DB.active_letter_upgrades.items()
            }
            self.active_upgrades_resolved: Dict[str, Tuple[str, int, float]] = dict(GLOBAL_DB.active_letter_upgrades)
            self.selected_upgrade_letter: Optional[str] = None

            # Results, pagination, caches, and background tasks
            self.current_matches: List[UnitRecord] = []
            self.current_combinations: List[Tuple[UnitRecord, ...]] = []
            self.combinations_by_word_count: Dict[int, List[Tuple[UnitRecord, ...]]] = {}
            self.combinations_truncated = False
            self.clever_searching = False
            self._clever_search_generation = 0
            self._clever_cancel_event: Optional[threading.Event] = None
            self._clever_task: Optional[asyncio.Task] = None
            self._stat_filter_generation = 0
            self._stat_filter_task: Optional[asyncio.Task] = None
            self._cached_base_key: Optional[Tuple[Any, ...]] = None
            self._cached_base_matches: List[UnitRecord] = []
            self._cached_stat_counts: Dict[str, int] = {}
            self._cached_max_changes: Dict[str, float] = {}
            self._cached_sorted_key: Optional[Tuple[Any, ...]] = None
            self._cached_sorted_matches: List[UnitRecord] = []
            self._cached_quest_key: Optional[Tuple[Any, ...]] = None
            self._max_changes_quest_filtered = False
            self._cached_quest_counts: List[Optional[int]] = [None, None, None]
            self._cached_quest_hits: Dict[int, int] = {}
            self._cached_clever_key: Optional[Tuple[Any, ...]] = None
            self._cached_clever_result: Optional[Tuple[List[Tuple[UnitRecord, ...]], Dict[int, List[Tuple[UnitRecord, ...]]], bool]] = None
            self.stat_filter_widgets: Dict[str, Tuple[Any, Any]] = {}
            self._rendered_stat_filter_state: Dict[str, Tuple[int, bool]] = {}
            self.visible_limit = PAGE_SIZE
            self.collapsed_lengths: Set[int] = set()
            self.collapsed_clever_groups: Set[int] = set()
            self.group_visible_limits: Dict[Tuple[str, int], int] = {}
            self._suppress_events = False

            # Quests (saved in user_data.json)
            raw_quests = self.user_data.get("quests")
            raw_quests = raw_quests if isinstance(raw_quests, list) and len(raw_quests) == 3 else [None, None, None]
            self.quests: List[QuestSlot] = [QuestSlot.from_json(q, i) for i, q in enumerate(raw_quests)]
            self.quest_boosts: List[Dict[str, Any]] = normalize_boosts(self.user_data.get("quest_boosts"))
            quest_prefs = self.user_data.get("quest_prefs") if isinstance(self.user_data.get("quest_prefs"), dict) else {}
            self.quest_only = bool(quest_prefs.get("quest_only", False))
            self.quest_collapsed = bool(quest_prefs.get("collapsed", False))
            self.mystery_hits: Dict[int, Set[str]] = {}
            self.mystery_results: Dict[int, List[Tuple[str, str, float]]] = {}
            self.quest_counts: List[Optional[int]] = [None, None, None]
            self.base_words: Set[str] = set()
            self._quest_active: List[Any] = []
            self._quest_ctx: Dict[str, Any] = {}
            self.quest_panel_body = self.quest_summary_row = self.quest_boosts_row = None
            self.btn_quest_collapse = self.btn_quest_only = self.quest_dialog = None
            self.lbl_quest_counts_row = None
            self.quest_slot_containers: List[Any] = []
            self.quest_count_labels: Dict[int, Any] = {}
            self.mystery_hit_containers: Dict[int, Any] = {}
            if any(q.kind == "DefinitionWord" for q in self.quests):
                MYSTERY.load()
                for i, q in enumerate(self.quests):
                    if q.kind == "DefinitionWord":
                        self._update_mystery_hits(i)

            # Widget references populated in build()
            self.inp_letters = self.inp_contains = self.inp_starts = self.inp_ends = None
            self.sel_min_len = self.sel_max_len = self.sel_sort = self.sel_order = None
            self.resource_buttons: Dict[str, Any] = {}
            self.btn_effect_mode = None
            self.kind_buttons: Dict[str, Any] = {}
            self.btn_group = self.btn_two_letter_words = None
            self.btn_clever_mode = self.btn_collapse_groups = None
            self.btn_used_only = self.btn_hide_used = self.btn_favorites = None
            self.btn_in_order = self.btn_exact = None
            self.lbl_letter_count = self.lbl_file_status = self.lbl_pending = None
            self.lbl_fav_count = self.lbl_curse_count = self.lbl_result_count = None
            self.stat_filter_container = self.results_container = None
            self.settings_dialog = self.inp_dictionary_url = None
            self.inp_game_folder = self.lbl_game_folder_status = None
            self.btn_upgrades = self.upgrades_dialog = None
            self.upgrades_grid_container = self.upgrades_picker_container = self.upgrades_summary_container = None
            self.settings_file_labels: Dict[str, Any] = {}
            self.settings_upload_boxes: Dict[str, Any] = {}

            def file_status(loaded: bool, size_bytes: Optional[int]) -> Tuple[str, bool]:
                return (format_file_size(size_bytes), True) if (loaded and size_bytes is not None) else ("File not loaded", False)

            self.settings_file_status: Dict[str, Tuple[str, bool]] = {
                "units": file_status(bool(GLOBAL_DB.source_path and GLOBAL_DB._base_records), GLOBAL_DB.source_size_bytes),
                "cursed": file_status(
                    bool(GLOBAL_DB.extra_source_path and any(r.is_cursed for r in GLOBAL_DB._extra_records)),
                    GLOBAL_DB.extra_source_size_bytes,
                ),
                "blacklist": file_status(GLOBAL_DB.blacklist_loaded, GLOBAL_DB.blacklist_size_bytes),
                "semantic": file_status(
                    bool(GLOBAL_DB.semantic_index and GLOBAL_DB.semantic_index.loaded),
                    GLOBAL_DB.semantic_source_size_bytes,
                ),
                "upgrades": file_status(
                    bool(GLOBAL_DB.upgrade_catalog and GLOBAL_DB.upgrade_catalog.loaded),
                    GLOBAL_DB.upgrades_source_size_bytes,
                ),
                "user_data": file_status(self.user_data_loaded, self.user_data_size_bytes),
            }

        def _load_initial_user_data(self) -> None:
            if self.user_data_path.is_file():
                try:
                    self.user_data = load_user_data_json(self.user_data_path)
                    self.user_data_size_bytes = self.user_data_path.stat().st_size
                    self.user_data_loaded = True
                except (OSError, UnicodeDecodeError, json.JSONDecodeError, ValueError) as exc:
                    print(f"Could not load {self.user_data_path.name}: {exc}")
                return
            legacy_path = resolve_legacy_favorites_path()
            if legacy_path.is_file():
                try:
                    from .storage import parse_word_list
                    self.user_data["favorites"] = sorted(parse_word_list(legacy_path.read_text(encoding="utf-8")))
                    save_user_data_json(self.user_data_path, self.user_data)
                    self.user_data_size_bytes = self.user_data_path.stat().st_size
                    self.user_data_loaded = True
                except (OSError, UnicodeDecodeError) as exc:
                    print(f"Could not migrate {legacy_path.name}: {exc}")

        def _save_user_data(self, error_prefix: str, *, mark_unloaded_on_error: bool = False) -> bool:
            self._store_quest_state()
            try:
                save_user_data_json(self.user_data_path, self.user_data)
                self.user_data_size_bytes = self.user_data_path.stat().st_size
                self.user_data_loaded = True
                self._set_settings_file_status("user_data", self.user_data_size_bytes, True)
                return True
            except (OSError, TypeError, ValueError) as exc:
                if mark_unloaded_on_error:
                    self.user_data_loaded = False
                    self._set_settings_file_status("user_data", None, False)
                ui.notify(f"{error_prefix}: {exc}", type="negative")
                return False

        def _length_range(self) -> Tuple[Optional[int], Optional[int]]:
            def parse(v: str) -> Optional[int]:
                try:
                    return None if v == "ALL" else int(v)
                except ValueError:
                    return None
            lo, hi = parse(self.form_min_len), parse(self.form_max_len)
            if lo is not None and hi is not None and lo > hi:
                lo, hi = hi, lo
            return lo, hi

        def _snapshot_form(self) -> Dict[str, Any]:
            min_len, max_len = self._length_range()
            return {
                "available_letters": self.form_letters,
                "contains": self.form_contains,
                "in_order": self.form_in_order,
                "exact_amount": self.form_exact_amount,
                "starts_with": self.form_starts,
                "ends_with": self.form_ends,
                "min_length": min_len,
                "max_length": max_len,
                "effect_filters": tuple(self.form_effects),
                "effect_any": self.form_effect_any,
            }

        @staticmethod
        def _field_label(text: str, help_key: str = "") -> None:
            with ui.row().classes("items-center gap-1 no-wrap"):
                ui.label(text).classes("babble-field-lbl")
                if help_key:
                    with ui.icon("help_outline").classes("babble-help-icon"):
                        ui.tooltip(FIELD_HELP[help_key]).classes("babble-help-tip")

        @staticmethod
        def _set_btn_colors(btn, bg: str, border: str, fg: str) -> None:
            btn.style(f"background: {bg} !important; border: 2px solid {border} !important; color: {fg} !important;")

        def _sync_pill_style(self, btn, active: bool) -> None:
            btn.classes(remove="babble-pill babble-pill-blue babble-favorite-btn", add="babble-pill")
            self._set_btn_colors(btn, "#FF5604" if active else "#DCDCDC", "#FF5604" if active else "#939393", "#FFFFFF" if active else "#111111")

        def _has_used_words_data(self) -> bool:
            return bool(self.user_data_loaded and self.used_words)

        def _sync_used_filter_controls(self) -> None:
            has_used = self._has_used_words_data()
            if not has_used:
                self.used_only = False
                self.hide_used = False
            if self.btn_used_only is not None:
                self.btn_used_only.set_visibility(has_used)
                self._set_btn_colors(
                    self.btn_used_only,
                    "#2E7D32" if self.used_only else "#DCDCDC",
                    "#2E7D32" if self.used_only else "#939393",
                    "#FFFFFF" if self.used_only else "#111111",
                )
            if self.btn_hide_used is not None:
                self.btn_hide_used.set_visibility(has_used)
                self._sync_pill_style(self.btn_hide_used, self.hide_used)

        def _sync_favorite_style(self, active: bool) -> None:
            self.btn_favorites.classes(
                remove="babble-pill babble-favorite-btn",
                add="babble-favorite-btn" if active else "babble-pill",
            )
            self._set_btn_colors(
                self.btn_favorites,
                "#FF5604" if active else "#DCDCDC",
                "#FF5604" if active else "#939393",
                "#FFFFFF" if active else "#111111",
            )

        def _sync_kind_filter_controls(self) -> None:
            for kind, button in self.kind_buttons.items():
                color = KIND_META[kind]["button_color"]
                selected = kind in self.selected_kinds
                self._set_btn_colors(button, color if selected else "#DCDCDC", color, "#FFFFFF" if selected else "#263238")

        def _sync_sort_mode_button(self) -> None:
            if self.sel_sort is None:
                return
            prev = self._suppress_events
            self._suppress_events = True
            try:
                self.sel_sort.value = self.sort_mode
            finally:
                self._suppress_events = prev

        def _sync_resource_controls(self) -> None:
            for effect, btn in self.resource_buttons.items():
                res = effect.split(":", 1)[1]
                _letter, fg, _bg = RESOURCE_COLORS.get(res, ("?", "#111111", "#CCCCCC"))
                selected = effect in self.form_effects
                border = "#000000" if (res == "ore" and not selected) else fg
                self._set_btn_colors(btn, fg if selected else "#DCDCDC", border, "#FFFFFF" if selected else "#111111")
            if self.btn_effect_mode is not None:
                self.btn_effect_mode.set_visibility(len(self.form_effects) > 1)
                self.btn_effect_mode.set_text("MATCH ANY" if self.form_effect_any else "MATCH ALL")
                self._sync_pill_style(self.btn_effect_mode, False)

        def _sync_clever_mode_button(self) -> None:
            if self.btn_clever_mode is None:
                return
            self._set_btn_colors(
                self.btn_clever_mode,
                "#795548" if self.clever_mode else "#DCDCDC",
                "#795548" if self.clever_mode else "#939393",
                "#FFFFFF" if self.clever_mode else "#111111",
            )

        def _update_letter_count_label(self) -> None:
            n = sum(1 for ch in self.form_letters if ("a" <= ch.lower() <= "z") or ch in ("?", "*"))
            self.lbl_letter_count.set_text("0 letters (browsing all)" if n == 0 else ("1 letter" if n == 1 else f"{n} letters"))

        def _update_pending_indicator(self) -> None:
            dirty = self._snapshot_form() != self.applied_query and bool(GLOBAL_DB.units)
            self.lbl_pending.set_text("• Click FIND WORDS to apply filter changes" if dirty else "")
            self.lbl_pending.set_visibility(dirty)

        def _update_favorites_banner(self) -> None:
            if self.lbl_fav_count is None or self.lbl_curse_count is None:
                return
            has_letters = any(("a" <= ch.lower() <= "z") or ch in ("?", "*") for ch in self.applied_query["available_letters"])
            if self.lbl_quest_counts_row is not None:
                self.lbl_quest_counts_row.clear()
            if not has_letters:
                for lbl in (self.lbl_fav_count, self.lbl_curse_count):
                    lbl.set_text("")
                    lbl.set_visibility(False)
                return

            # One colored count per active word quest, in the same colors as the MAJOR / Q1 / Q2 word tags.
            if self.lbl_quest_counts_row is not None and self._quest_active:
                with self.lbl_quest_counts_row:
                    for i, q, d in self._quest_active:
                        self._quest_ctx["slot"] = i
                        n = sum(1 for r in self.current_matches if d.test(r, q, self._quest_ctx))
                        if not n:
                            continue
                        with ui.row().classes("items-center gap-1 no-wrap") as row:
                            self._quest_flag(i, SLOT_TAGS[i])
                            ui.label(f"{n:,} {'word' if n == 1 else 'words'}").classes("text-xs font-bold").style(f"color: {SLOT_COLORS[i][1]};")
                        row.tooltip(f"{SLOT_NAMES[i]}: {d.title(q)}")

            fav_n = sum(1 for r in self.current_matches if r.word in self.favorites)
            self.lbl_fav_count.set_text(f"♥ {fav_n:,} {'favorite' if fav_n == 1 else 'favorites'} found" if fav_n else "")
            self.lbl_fav_count.set_visibility(fav_n > 0)

            cursed_n = sum(1 for r in self.current_matches if r.is_cursed)
            self.lbl_curse_count.set_text(f"☠ {cursed_n:,} {'cursed word' if cursed_n == 1 else 'cursed words'}" if cursed_n else "")
            self.lbl_curse_count.set_visibility(cursed_n > 0)

        def _build_stat_filter_controls(self) -> None:
            if self.stat_filter_container is None:
                return
            self.stat_filter_container.clear()
            self.stat_filter_widgets.clear()
            self._rendered_stat_filter_state.clear()
            with self.stat_filter_container:
                for stat_key, label, active_bg, _active_fg in STAT_FILTERS:
                    if stat_key in HIDDEN_STAT_FILTERS:
                        continue
                    bg = lighten_stat_filter_color(active_bg)
                    btn = (
                        ui.button(on_click=lambda _e, key=stat_key: self.on_toggle_stat_filter(key))
                        .props("unelevated dense no-caps")
                        .classes("babble-stat-filter")
                        .style(f"background-color: {bg} !important; color: #263238 !important;")
                    )
                    with btn:
                        cnt_lbl = ui.label("0").classes("babble-stat-filter-count")
                        ui.label(label).classes("babble-stat-filter-label")
                    if tip := STAT_FILTER_TOOLTIPS.get(stat_key):
                        btn.tooltip(tip)
                    self.stat_filter_widgets[stat_key] = (btn, cnt_lbl)
                    self._rendered_stat_filter_state[stat_key] = (0, False)

        def _update_stat_filter_controls(self) -> None:
            if not self.stat_filter_widgets:
                self._build_stat_filter_controls()
                if not self.stat_filter_widgets:
                    return
            for stat_key, _label, active_bg, active_fg in STAT_FILTERS:
                if stat_key not in self.stat_filter_widgets:
                    continue
                count = self.stat_filter_counts.get(stat_key, 0)
                selected = stat_key in self.selected_stat_filters
                state = (count, selected)
                if self._rendered_stat_filter_state.get(stat_key) == state:
                    continue
                self._rendered_stat_filter_state[stat_key] = state
                btn, cnt_lbl = self.stat_filter_widgets[stat_key]
                bg = active_bg if selected else lighten_stat_filter_color(active_bg)
                fg = active_fg if selected else "#263238"
                btn.style(f"background-color: {bg} !important; color: {fg} !important;")
                cnt_lbl.set_text(f"{count:,}")

        def _get_max_positive_stat_change(self, base_results: List[UnitRecord], stat_key: str) -> float:
            if (cached := self._cached_max_changes.get(stat_key)) is not None:
                return cached
            if stat_key == "curse":
                max_val = 1.0 if self.stat_filter_counts.get("curse", 0) > 0 else 0.0
            else:
                bit = STAT_FILTER_BITS.get(stat_key, 0)
                max_val = 0.0
                for rec in base_results:
                    if rec._positive_stat_mask & bit:
                        val = rec.get_positive_stat_change(stat_key)
                        if val is not None and val > max_val:
                            max_val = val
            self._cached_max_changes[stat_key] = max_val
            return max_val

        def _sort_combined_results(self, results: List[UnitRecord], base_results: List[UnitRecord], stat_keys: List[str]) -> None:
            inv_scales = [
                (key, 1.0 / mv)
                for key in stat_keys
                if (mv := self._get_max_positive_stat_change(base_results, key)) > 0.0
            ]
            order_sign = -1 if self.descending else 1
            if self.group_by_length:
                def grouped_sort_key(rec: UnitRecord):
                    score = sum((val * s) for k, s in inv_scales if (val := rec.get_positive_stat_change(k)) is not None)
                    return (order_sign * rec.length, order_sign * score, -rec.word_value, rec.word)
                results.sort(key=grouped_sort_key)
            else:
                def sort_key(rec: UnitRecord):
                    score = sum((val * s) for k, s in inv_scales if (val := rec.get_positive_stat_change(k)) is not None)
                    return (order_sign * score, -rec.word_value, rec.word)
                results.sort(key=sort_key)

        def _find_exact_valid_word(self, matches: List[UnitRecord]) -> Optional[UnitRecord]:
            exact = "".join(ch for ch in self.applied_query["available_letters"].lower() if ("a" <= ch <= "z") or ch in ("?", "*"))
            if exact and "?" not in exact and "*" not in exact:
                return next((r for r in matches if r.word == exact), None)
            return None

        def _get_active_group_totals(self) -> Dict[Tuple[str, int], int]:
            if self.clever_mode:
                return {("clever", wc): len(items) for wc, items in self.combinations_by_word_count.items()}
            if not self.group_by_length:
                return {}
            valid_word = self._find_exact_valid_word(self.current_matches)
            totals: Dict[Tuple[str, int], int] = {}
            for rec in self.current_matches:
                if rec is not valid_word:
                    key = ("length", rec.length)
                    totals[key] = totals.get(key, 0) + 1
            return totals

        def _group_visible_count(self, key: Tuple[str, int], total_count: int, group_count: int) -> int:
            return min(total_count, self.group_visible_limits.get(key, max(1, PAGE_SIZE // max(group_count, 1))))

        def _sync_group_collapse_button(self) -> None:
            if self.btn_collapse_groups is None:
                return
            totals = self._get_active_group_totals()
            if not totals:
                self.btn_collapse_groups.set_visibility(False)
                return
            collapsed = all(
                k[1] in (self.collapsed_clever_groups if k[0] == "clever" else self.collapsed_lengths)
                for k in totals
            )
            self.btn_collapse_groups.set_text("EXPAND GROUPS" if collapsed else "COLLAPSE GROUPS")
            self.btn_collapse_groups.set_visibility(True)
            color = "#1565C0" if collapsed else "#6A1B9A"
            self._set_btn_colors(self.btn_collapse_groups, color, color, "#FFFFFF")

        def on_toggle_all_groups(self) -> None:
            totals = self._get_active_group_totals()
            if not totals:
                return
            collapsed = all(
                k[1] in (self.collapsed_clever_groups if k[0] == "clever" else self.collapsed_lengths)
                for k in totals
            )
            for mode, gkey in totals:
                target = self.collapsed_clever_groups if mode == "clever" else self.collapsed_lengths
                (target.discard if collapsed else target.add)(gkey)
            self._sync_group_collapse_button()
            self._render_results()

        def _load_more_group(self, key: Tuple[str, int], total_count: int) -> None:
            cur = self._group_visible_count(key, total_count, len(self._get_active_group_totals()))
            self.group_visible_limits[key] = min(total_count, cur + PAGE_SIZE)
            self._render_results_preserving_scroll()

        def _load_more_grouped_results(self) -> None:
            totals = self._get_active_group_totals()
            if not totals:
                return
            step = max(1, PAGE_SIZE // len(totals))
            for key, total in totals.items():
                cur = self._group_visible_count(key, total, len(totals))
                self.group_visible_limits[key] = min(total, cur + step)
            self._render_results_preserving_scroll()

        def _show_all_grouped_results(self) -> None:
            self.group_visible_limits.update(self._get_active_group_totals())
            self._render_results_preserving_scroll()

        def _render_grouped_pagination_footer(self) -> None:
            totals = self._get_active_group_totals()
            if not totals:
                return
            gc = len(totals)
            visible = sum(self._group_visible_count(k, t, gc) for k, t in totals.items())
            total = sum(totals.values())
            remaining = total - visible
            if remaining <= 0:
                return
            step = max(1, PAGE_SIZE // gc)
            next_batch = sum(min(step, t - self._group_visible_count(k, t, gc)) for k, t in totals.items())
            noun = "combinations" if self.clever_mode else "words"
            with ui.row().classes("w-full items-center justify-center gap-3 pt-3 pb-1"):
                ui.label(f"Showing {visible:,} of {total:,} {noun}").classes("text-xs font-bold").style("color: #595959;")
                ui.button(f"SHOW {next_batch:,} MORE", on_click=self._load_more_grouped_results).props("unelevated dense").classes("babble-pill px-4")
                if remaining <= 600:
                    ui.button(f"SHOW ALL ({total:,})", on_click=self._show_all_grouped_results).props("unelevated dense").classes("babble-pill-blue px-4")

        def _get_length_options(self) -> Dict[str, str]:
            max_l = max(GLOBAL_DB.max_len, 15)
            min_l = 2 if self.show_two_letter_words else 3
            opts = {"ALL": "Any"}
            for n in range(min_l, max_l + 1):
                opts[str(n)] = str(n)
            return opts

        def _sync_length_options(self) -> None:
            if self.sel_min_len is None or self.sel_max_len is None:
                return
            opts = self._get_length_options()
            prev = self._suppress_events
            self._suppress_events = True
            try:
                for attr, sel in (("form_min_len", self.sel_min_len), ("form_max_len", self.sel_max_len)):
                    sel.options = opts
                    if getattr(self, attr) not in opts:
                        setattr(self, attr, "ALL")
                        sel.value = "ALL"
                    sel.update()
                self.applied_query["min_length"], self.applied_query["max_length"] = self._length_range()
            finally:
                self._suppress_events = prev

        def _refresh_dynamic_dropdowns(self) -> None:
            self._sync_length_options()

        # ---- Quests ----
        def _store_quest_state(self) -> None:
            if not hasattr(self, "quests"):
                return
            self.user_data["quests"] = [q.to_json() for q in self.quests]
            self.user_data["quest_boosts"] = list(self.quest_boosts)
            self.user_data["quest_prefs"] = {"quest_only": self.quest_only, "collapsed": self.quest_collapsed}

        def _save_quests(self) -> None:
            self._save_user_data("Could not save quests")

        def _refresh_quest_context(self) -> None:
            self._quest_active = active_word_quests(self.quests)
            rack = "".join(ch for ch in self.applied_query["available_letters"].lower() if ("a" <= ch <= "z") or ch in ("?", "*"))
            self._quest_ctx = {"rack_len": len(rack), "mystery_hits": self.mystery_hits}

        def _rec_quest_hits(self, rec: UnitRecord) -> List[int]:
            if not self._quest_active:
                return []
            return quest_hits(rec, self._quest_active, self._quest_ctx)

        @staticmethod
        def _quest_flag(slot: int, text: str, tip: str = ""):
            bg, _fg = SLOT_COLORS[slot]
            lbl = ui.label(text).classes("babble-qflag").style(f"background: {bg};")
            if tip:
                lbl.tooltip(tip)
            return lbl

        def _render_quest_flags(self, rec: UnitRecord) -> None:
            for i, q, d in self._quest_active:
                self._quest_ctx["slot"] = i
                if not d.test(rec, q, self._quest_ctx):
                    continue
                extra = d.flag_fn(rec, q) if d.flag_fn else ""
                self._quest_flag(i, f"{SLOT_TAGS[i]} {extra}".strip(), d.title(q))

        def _render_boost_line(self, rec: UnitRecord) -> None:
            items = boosts_for(rec.kind, self.quest_boosts)
            if not items:
                return
            noun = "tower" if rec.kind == "TOWER" else "harvester"
            ui.label("★ " + " · ".join(boost_text(k, v) for k, v in items)).classes("text-xs font-bold pl-7").style(
                "color: #B8860B;"
            ).tooltip(f"Global upgrades from major quests (apply to every {noun})")

        def _update_mystery_hits(self, i: int) -> None:
            q = self.quests[i]
            query = q.def_query.strip()
            if q.kind != "DefinitionWord" or not query:
                self.mystery_hits.pop(i, None)
                self.mystery_results.pop(i, None)
                return
            MYSTERY.load()
            res = MYSTERY.search(query, q.def_len)
            self.mystery_results[i] = res
            self.mystery_hits[i] = {r[0] for r in res}

        def _render_mystery_hits(self, i: int) -> None:
            box = self.mystery_hit_containers.get(i)
            if box is None or box.is_deleted:
                return
            box.clear()
            q = self.quests[i]
            with box:
                if q.pick:
                    d = MYSTERY.defs.get(q.pick, "")
                    btn = ui.button(on_click=lambda _e, i=i: self._on_mystery_pick(i, q.pick)).props("flat dense no-caps align=left").classes("babble-qhit babble-qhit-on w-full")
                    with btn:
                        ui.html(f"<b>{html.escape(q.pick.upper())}</b> <span style='color:#666'>{html.escape(d)}</span>", sanitize=False)
                    btn.tooltip("Click to unlock")
                    return
                if not MYSTERY.defs:
                    ui.label("Definitions file not found (game_data/mystery_defs.json).").classes("text-xs").style("color: #B71C1C;")
                    return
                if not q.def_query.strip():
                    return
                res = self.mystery_results.get(i, [])
                if not res:
                    ui.label("No definition matches. Try fewer or different words.").classes("text-xs").style("color: #666666;")
                    return
                partial = res[0][2] < 1
                shown = res[:8]
                head = "No exact match; showing the closest" if partial else f"{len(res):,} {'match' if len(res) == 1 else 'matches'}"
                if len(res) > len(shown):
                    head += f" (showing {len(shown)})"
                ui.label(head + ". Click one to lock it in.").classes("text-xs").style("color: #666666;")
                for w, d, _score in shown:
                    short = d if len(d) <= 110 else d[:107] + "…"
                    can = " <span style='color:#2E7D32;font-weight:700'>✓ makeable</span>" if w in self.base_words else ""
                    btn = ui.button(on_click=lambda _e, i=i, w=w: self._on_mystery_pick(i, w)).props("flat dense no-caps align=left").classes("babble-qhit w-full")
                    with btn:
                        ui.html(f"<b>{html.escape(w.upper())}</b>{can} <span style='color:#666'>{html.escape(short)}</span>", sanitize=False)

        def _on_mystery_pick(self, i: int, word: str) -> None:
            q = self.quests[i]
            q.pick = "" if q.pick == word else word
            self._save_quests()
            self._render_mystery_hits(i)
            self.run_applied_search(reset_pagination=True)

        def _on_quest_field(self, i: int, field_name: str, value: Any) -> None:
            if self._suppress_events:
                return
            q = self.quests[i]
            if field_name == "kind":
                self.quests[i] = QuestSlot(kind=str(value or ""))
                self.mystery_hits.pop(i, None)
                self.mystery_results.pop(i, None)
                if value == "DefinitionWord":
                    MYSTERY.load()
            else:
                setattr(q, field_name, str(value or ""))
                if field_name == "def_len":
                    q.pick = ""
                    self._update_mystery_hits(i)
            self._save_quests()
            self._render_quest_slots()
            self.run_applied_search(reset_pagination=True)

        def _on_def_query(self, i: int, value: str) -> None:
            if self._suppress_events:
                return
            q = self.quests[i]
            q.def_query = str(value or "")
            q.pick = ""
            self._save_quests()
            self._update_mystery_hits(i)
            self.run_applied_search(reset_pagination=True)
            self._render_mystery_hits(i)

        def _on_quest_action(self, action: str, **kw) -> None:
            q0 = self.quests[0]
            if action == "done":
                q0.done, q0.reward = True, ""
            elif action == "undo":
                q0.done, q0.reward = False, ""
            elif action == "mod-slot":
                q0.reward = "mod"
            elif action == "reward-reset":
                q0.reward = ""
            elif action == "add-boost":
                key, value = kw.get("key"), kw.get("value")
                try:
                    value = float(value)
                except (TypeError, ValueError):
                    value = 0.0
                if key not in GLOBAL_BUFF_BY_KEY or value <= 0:
                    ui.notify("Enter the upgrade's value from the card.", type="warning")
                    return
                self.quest_boosts.append({"key": key, "value": value})
                q0.reward = "global"
                ui.notify(f"Added {boost_text(key, value)}", type="positive")
            self._save_quests()
            self._render_quest_slots()
            self.run_applied_search(reset_pagination=False)

        def _on_remove_boost(self, idx: int) -> None:
            if 0 <= idx < len(self.quest_boosts):
                self.quest_boosts.pop(idx)
                self._save_quests()
                self._render_quest_slots()
                self.run_applied_search(reset_pagination=False)

        def on_toggle_quest_collapse(self) -> None:
            self.quest_collapsed = not self.quest_collapsed
            self._save_quests()
            self._render_quest_slots()

        def on_toggle_quest_only(self) -> None:
            self.quest_only = not self.quest_only
            self._save_quests()
            self._sync_pill_style(self.btn_quest_only, self.quest_only)
            self.run_applied_search(reset_pagination=True)

        def on_quest_new_level(self) -> None:
            self.quests = [QuestSlot(), QuestSlot(), QuestSlot()]
            self.mystery_hits.clear()
            self.mystery_results.clear()
            self._save_quests()
            self._render_quest_slots()
            self.run_applied_search(reset_pagination=True)

        def _render_reward_box(self) -> None:
            q0 = self.quests[0]
            if q0.reward:
                with ui.row().classes("items-center gap-2"):
                    txt = "third mod slot on one building" if q0.reward == "mod" else "global upgrade added (listed above)"
                    ui.label(f"Reward: {txt}").classes("text-xs font-bold").style("color: #2E7D32;")
                    ui.button("change", on_click=lambda: self._on_quest_action("reward-reset")).props("flat dense no-caps size=sm").style("color: #1565C0;")
                return
            with ui.column().classes("w-full gap-1 babble-reward-box"):
                ui.label("Which reward did you take?").classes("text-sm font-bold")
                ui.label("Pick the global upgrade card you took. It's added to every matching word below.").classes("text-xs").style("color: #666666;")
                opts = {k: f"{boost_text(k, v)} ({SCOPE_TEXT[sc]})" for k, _n, v, sc, _u in GLOBAL_BUFFS}
                first = GLOBAL_BUFFS[0]
                widgets: Dict[str, Any] = {}
                sel = ui.select(
                    options=opts, value=first[0],
                    on_change=lambda e: widgets["val"].set_value(GLOBAL_BUFF_BY_KEY[e.value][2]) if e.value in GLOBAL_BUFF_BY_KEY else None,
                ).props("outlined dense options-dense").classes("w-full babble-input")
                with ui.row().classes("items-center gap-2 no-wrap"):
                    val_inp = widgets["val"] = ui.number(value=first[2], step=0.25, min=0).props("outlined dense").classes("babble-input w-28")
                    val_inp.tooltip("Value shown on the card")
                    ui.button("ADD UPGRADE", on_click=lambda: self._on_quest_action("add-boost", key=sel.value, value=val_inp.value)).props("unelevated dense").classes("babble-pill-blue px-3 h-8 text-xs")
                ui.button("TOOK THE 3RD MOD SLOT INSTEAD", on_click=lambda: self._on_quest_action("mod-slot")).props("unelevated dense").classes("babble-pill px-3 h-8 text-xs self-start")

        def _render_quest_slot(self, i: int) -> None:
            q = self.quests[i]
            d = QUEST_KINDS.get(q.kind)
            _bg, fg = SLOT_COLORS[i]
            done = i == 0 and q.done
            with ui.column().classes("babble-qslot gap-1.5 min-w-0" + (" babble-qslot-done" if done else "")).style(f"border-top: 3px solid {SLOT_COLORS[i][0]};"):
                with ui.row().classes("w-full items-center gap-2 no-wrap"):
                    ui.label(SLOT_NAMES[i]).classes("babble-field-lbl").style(f"color: {fg};")
                    self.quest_count_labels[i] = ui.label("").classes("text-xs font-bold").style("color: #595959;")
                    ui.space()
                    if i == 0 and d is not None:
                        if done:
                            ui.label("✓ COMPLETE").classes("text-xs font-bold").style("color: #2E7D32;")
                            ui.button("UNDO", on_click=lambda: self._on_quest_action("undo")).props("unelevated dense").classes("babble-pill px-2 h-7 text-xs").tooltip("Mark the major quest as not finished")
                        else:
                            ui.button("✓ DONE", on_click=lambda: self._on_quest_action("done")).props("unelevated dense").classes("babble-pill px-2 h-7 text-xs").tooltip("Mark the major quest as finished")
                ui.select(options=kind_options(i), value=q.kind, on_change=lambda e, i=i: self._on_quest_field(i, "kind", e.value)).props("outlined dense options-dense").classes("w-full babble-input")
                if d is not None and d.title(q) != d.label:
                    ui.label(d.title(q)).classes("text-sm font-bold").style("color: #111111;")
                if d is not None and d.pool:
                    ui.label("LETTER").classes("babble-field-lbl")
                    ui.select(options={"": "Pick the letter…", **{ch: ch for ch in d.pool}}, value=q.letter, on_change=lambda e, i=i: self._on_quest_field(i, "letter", e.value)).props("outlined dense options-dense").classes("w-full babble-input")
                if q.kind == "SpecificWord":
                    ui.label("WORD").classes("babble-field-lbl")
                    ui.select(options={"": "Any of the 24 goal words", **{w: w.upper() for w in QUEST_GOAL_WORDS}}, value=q.goal, on_change=lambda e, i=i: self._on_quest_field(i, "goal", e.value)).props("outlined dense options-dense").classes("w-full babble-input")
                if q.kind == "DefinitionWord":
                    ui.label("DEFINITION (OPTIONAL)").classes("babble-field-lbl")
                    with ui.row().classes("w-full items-center gap-1 no-wrap"):
                        inp = ui.input(placeholder="Type or paste the definition…", value=q.def_query).props("outlined dense debounce=250").classes("flex-grow babble-input")
                        inp.on_value_change(lambda e, i=i: self._on_def_query(i, e.value))
                        ui.select(options={"": "4–5", "4": "4", "5": "5"}, value=q.def_len, on_change=lambda e, i=i: self._on_quest_field(i, "def_len", e.value)).props("outlined dense options-dense").classes("babble-input w-24").tooltip("Word length shown in the quest")
                    self.mystery_hit_containers[i] = ui.column().classes("w-full gap-0.5")
                    self._render_mystery_hits(i)
                if done:
                    self._render_reward_box()
                if d is not None:
                    note = " Not decided by words, so no words are flagged." if d.board else ""
                    ui.label(d.desc + note).classes("text-xs").style("color: #666666;")

        def _render_quest_slots(self) -> None:
            if self.quest_panel_body is None:
                return
            self.btn_quest_collapse.set_text("▸" if self.quest_collapsed else "▾")
            self._sync_pill_style(self.btn_quest_only, self.quest_only)

            self.quest_boosts_row.clear()
            self.quest_boosts_row.set_visibility(bool(self.quest_boosts))
            with self.quest_boosts_row:
                ui.label("GLOBAL UPGRADES").classes("babble-field-lbl")
                for idx, b in enumerate(self.quest_boosts):
                    with ui.row().classes("babble-boost-chip items-center gap-1 no-wrap"):
                        ui.label(boost_text(b["key"], b["value"]))
                        ui.button("✕", on_click=lambda _e, idx=idx: self._on_remove_boost(idx)).props("flat dense round size=xs").tooltip("Remove")

            self.quest_summary_row.clear()
            parts = [(i, q, QUEST_KINDS[q.kind]) for i, q in enumerate(self.quests) if q.kind in QUEST_KINDS]
            self.quest_summary_row.set_visibility(self.quest_collapsed and bool(parts))
            with self.quest_summary_row:
                for i, q, d in parts:
                    with ui.row().classes("items-center gap-1 no-wrap"):
                        self._quest_flag(i, SLOT_TAGS[i])
                        ui.label(d.title(q) + (" ✓" if i == 0 and q.done else "")).classes("text-xs font-bold").style("color: #333333;")

            self.quest_panel_body.clear()
            self.quest_count_labels.clear()
            self.mystery_hit_containers.clear()
            self.quest_panel_body.set_visibility(not self.quest_collapsed)
            with self.quest_panel_body:
                for i in range(3):
                    self._render_quest_slot(i)
            self._update_quest_count_labels()

        def _update_quest_count_labels(self) -> None:
            for i, lbl in self.quest_count_labels.items():
                if lbl.is_deleted:
                    continue
                d = QUEST_KINDS.get(self.quests[i].kind)
                n = self.quest_counts[i]
                lbl.set_text(f"{n:,} {'word' if n == 1 else 'words'}" if (d is not None and not d.board and n is not None) else "")

        def _build_quest_panel(self) -> None:
            with ui.column().classes("w-full babble-panel gap-2"):
                with ui.row().classes("w-full items-center justify-between gap-2 flex-wrap"):
                    with ui.row().classes("items-center gap-1.5"):
                        self.btn_quest_collapse = ui.button("▾", on_click=self.on_toggle_quest_collapse).props("flat dense round size=sm").style("color: #595959;")
                        self.btn_quest_collapse.tooltip("Show or hide quests")
                        ui.label("ACTIVE QUESTS").classes("babble-field-lbl")
                        ui.button("?", on_click=lambda: self.quest_dialog.open()).props("unelevated dense round size=xs").classes("babble-q-help").tooltip("All quests and their targets")
                    with ui.row().classes("items-center gap-2"):
                        self.btn_quest_only = ui.button("QUEST WORDS ONLY", on_click=self.on_toggle_quest_only).props("unelevated dense").classes("babble-pill px-3 h-9 text-xs")
                        self.btn_quest_only.tooltip("Only list words that count toward an active quest")
                        ui.button("NEW LEVEL", on_click=self.on_quest_new_level).props("unelevated dense").classes("babble-pill px-3 h-9 text-xs").tooltip("Clear all three quests and bring back the major quest")
                self.quest_summary_row = ui.row().classes("w-full items-center gap-3 flex-wrap")
                self.quest_boosts_row = ui.row().classes("w-full items-center gap-1.5 flex-wrap")
                self.quest_panel_body = ui.element("div").classes("w-full grid grid-cols-1 md:grid-cols-3 gap-2")
            self._render_quest_slots()

        def _build_quest_dialog(self) -> None:
            def rows(kinds: List[str]) -> str:
                out = []
                for k in kinds:
                    d = QUEST_KINDS[k]
                    finder = "<td class='no'>Board quest</td>" if d.board else "<td class='yes'>Flags words</td>"
                    out.append(f"<tr><td>{html.escape(d.label)}</td><td>{html.escape(d.desc)}</td><td class='num'>{d.target:,}</td>{finder}</tr>")
                return "".join(out)

            head = "<thead><tr><th>Quest</th><th>Goal</th><th class='num'>Target</th><th>Finder</th></tr></thead>"
            major = [k for k, d in QUEST_KINDS.items() if d.major]
            minor = [k for k, d in QUEST_KINDS.items() if not d.major]
            with ui.dialog() as self.quest_dialog, ui.card().classes("babble-quest-dialog"):
                with ui.row().classes("w-full items-center justify-between"):
                    ui.label("Quests").classes("text-lg font-bold")
                    ui.button("✕", on_click=self.quest_dialog.close).props("flat dense round")
                ui.label(
                    "Read from the game files. Each level has a major quest and minor quests, which reward a stat bonus. "
                    "Below difficulty 4, major quest targets are scaled down (the triple-class quest is not). Word quests flag "
                    "matching words with a MAJOR, Q1 or Q2 tag; board quests are shown as a reminder."
                ).classes("text-sm").style("color: #595959;")
                ui.label("MAJOR QUESTS").classes("babble-field-lbl")
                ui.html(f"<table class='babble-quest-table'>{head}<tbody>{rows(major)}</tbody></table>", sanitize=False)
                ui.label("MINOR QUESTS").classes("babble-field-lbl")
                ui.html(f"<table class='babble-quest-table'>{head}<tbody>{rows(minor)}</tbody></table>", sanitize=False)

        # ---- Input & Control Handlers ----
        def _set_deferred_field(self, attr: str, value: Any) -> None:
            setattr(self, attr, value)
            if not self._suppress_events:
                self._update_pending_indicator()

        def on_letters_change(self, e) -> None:
            self.form_letters = str(e.value or "")
            self._update_letter_count_label()
            if not self._suppress_events:
                self._update_pending_indicator()

        def on_length_change(self, which: str, e) -> None:
            setattr(self, "form_min_len" if which == "min" else "form_max_len", str(e.value or "ALL"))
            if not self._suppress_events:
                self.applied_query["min_length"], self.applied_query["max_length"] = self._length_range()
                self._update_pending_indicator()
                self.run_applied_search(reset_pagination=True)

        def on_toggle_resource(self, effect: str) -> None:
            if effect in self.form_effects:
                self.form_effects.remove(effect)
            else:
                self.form_effects.append(effect)
            self._sync_resource_controls()
            self.applied_query["effect_filters"] = tuple(self.form_effects)
            self._update_pending_indicator()
            self.run_applied_search(reset_pagination=True)

        def on_toggle_effect_mode(self) -> None:
            self.form_effect_any = not self.form_effect_any
            self._sync_resource_controls()
            self.applied_query["effect_any"] = self.form_effect_any
            self._update_pending_indicator()
            self.run_applied_search(reset_pagination=True)

        def on_toggle_in_order(self) -> None:
            self.form_in_order = not self.form_in_order
            self._sync_pill_style(self.btn_in_order, self.form_in_order)
            self._update_pending_indicator()

        def on_toggle_exact_amount(self) -> None:
            self.form_exact_amount = not self.form_exact_amount
            self._sync_pill_style(self.btn_exact, self.form_exact_amount)
            self._update_pending_indicator()

        def on_toggle_kind(self, kind: str) -> None:
            (self.selected_kinds.remove if kind in self.selected_kinds else self.selected_kinds.add)(kind)
            self._sync_kind_filter_controls()
            self.run_applied_search(reset_pagination=True)

        def on_toggle_two_letter_words(self) -> None:
            self.show_two_letter_words = not self.show_two_letter_words
            self._sync_pill_style(self.btn_two_letter_words, self.show_two_letter_words)
            self._sync_length_options()
            self._update_pending_indicator()
            self.run_applied_search(reset_pagination=True)

        def on_toggle_clever_mode(self) -> None:
            self.clever_mode = not self.clever_mode
            self._sync_clever_mode_button()
            self.run_applied_search(reset_pagination=True)

        def on_sort_mode_change(self, e) -> None:
            if self._suppress_events:
                return
            self.sort_mode = str(e.value or "value")
            self.run_applied_search(reset_pagination=True)

        def on_order_change(self, e) -> None:
            if not self._suppress_events:
                self.descending = str(e.value or "Descending") == "Descending"
                self.run_applied_search(reset_pagination=True)

        def on_toggle_group(self) -> None:
            self.group_by_length = not self.group_by_length
            self._sync_pill_style(self.btn_group, self.group_by_length)
            self.run_applied_search(reset_pagination=True)

        def on_toggle_used_only(self) -> None:
            if not self._has_used_words_data():
                return
            self.used_only = not self.used_only
            if self.used_only:
                self.hide_used = False
            self._sync_used_filter_controls()
            self.run_applied_search(reset_pagination=True)

        def on_toggle_hide_used(self) -> None:
            if not self._has_used_words_data():
                return
            self.hide_used = not self.hide_used
            if self.hide_used:
                self.used_only = False
            self._sync_used_filter_controls()
            self.run_applied_search(reset_pagination=True)

        def on_toggle_favorites_only(self) -> None:
            self.favorites_only = not self.favorites_only
            self._sync_favorite_style(self.favorites_only)
            self.run_applied_search(reset_pagination=True)

        def _cancel_pending_stat_filter_search(self) -> None:
            self._stat_filter_generation += 1
            if self._stat_filter_task is not None and not self._stat_filter_task.done():
                self._stat_filter_task.cancel()
            self._stat_filter_task = None

        def on_toggle_stat_filter(self, stat_key: str) -> None:
            (self.selected_stat_filters.remove if stat_key in self.selected_stat_filters else self.selected_stat_filters.add)(stat_key)
            if self.sort_mode == "alphabetical":
                self.sort_mode = "value"
            selected = [k for k, _, _, _ in STAT_FILTERS if k in self.selected_stat_filters]
            self.sort_by = "combined_stats" if len(selected) > 1 else (selected[0] if selected else "points")
            self._sync_sort_mode_button()
            self._update_stat_filter_controls()
            self._cancel_pending_stat_filter_search()

            try:
                asyncio.get_running_loop()
            except RuntimeError:
                self.run_applied_search(reset_pagination=True)
                return

            gen = self._stat_filter_generation

            async def _debounced() -> None:
                try:
                    await asyncio.sleep(0.08)
                except asyncio.CancelledError:
                    return
                if gen != self._stat_filter_generation or self.results_container is None or self.results_container.is_deleted or self.results_container.client.is_deleted:
                    return
                self._stat_filter_task = None
                self.run_applied_search(reset_pagination=True)

            self._stat_filter_task = background_tasks.create(_debounced(), name="stat-filter-search")

        def on_find_words(self) -> None:
            self.applied_query = self._snapshot_form()
            self._update_pending_indicator()
            self.run_applied_search(reset_pagination=True)

        def on_reset(self) -> None:
            self._suppress_events = True
            try:
                self.form_letters = self.form_contains = self.form_starts = self.form_ends = ""
                self.form_min_len = self.form_max_len = "ALL"
                self.form_effects = []
                self.form_effect_any = False
                self.form_in_order = self.form_exact_amount = False
                self.selected_kinds = {"TOWER", "HARVESTER", "MOD"}
                self.sort_by, self.sort_mode, self.descending = "points", "value", True
                self.group_by_length = self.show_two_letter_words = self.clever_mode = False
                self.favorites_only = self.used_only = self.hide_used = False
                self.selected_stat_filters.clear()

                for widget in (self.inp_letters, self.inp_contains, self.inp_starts, self.inp_ends):
                    widget.value = ""
                self.sel_min_len.value = self.sel_max_len.value = "ALL"
                self._sync_length_options()
                self._sync_resource_controls()
                self.sel_order.value = "Descending"
                self._sync_kind_filter_controls()
                self._sync_sort_mode_button()
                self._sync_clever_mode_button()
                self._sync_used_filter_controls()
                self._sync_favorite_style(False)
                for btn in (self.btn_group, self.btn_two_letter_words, self.btn_in_order, self.btn_exact):
                    self._sync_pill_style(btn, False)
                self._update_letter_count_label()
            finally:
                self._suppress_events = False

            self.applied_query = self._snapshot_form()
            self._update_pending_indicator()
            self.run_applied_search(reset_pagination=True)

        def on_use_word(self, word: str) -> None:
            js_word = json.dumps(word)
            ui.run_javascript(
                f"(() => {{ const t = {js_word}; if (navigator.clipboard?.writeText) navigator.clipboard.writeText(t).catch(() => {{}}); "
                "else { const a = document.createElement('textarea'); a.value = t; document.body.appendChild(a); a.select(); document.execCommand('copy'); document.body.removeChild(a); } })();"
            )
            if used_word := word.strip().lower():
                self.used_words.add(used_word)
                self.user_data["used_words"] = sorted(self.used_words)
                self._save_user_data("Could not save used word to user data")
                self._sync_used_filter_controls()

            remaining, removed = consume_word_letters(self.form_letters or self.applied_query["available_letters"], word)
            self._suppress_events = True
            try:
                self.form_letters = remaining
                self.inp_letters.value = remaining
                self._update_letter_count_label()
            finally:
                self._suppress_events = False

            self.applied_query["available_letters"] = remaining
            self._update_pending_indicator()
            if removed > 0:
                ui.notify(f"Used {word.upper()} — copied & removed {removed} letters ({len(remaining)} left)", type="positive", position="bottom-right", timeout=2200)
            else:
                ui.notify(f"Copied {word.upper()} to clipboard", type="info", position="bottom-right", timeout=1800)
            self.run_applied_search(reset_pagination=True)

        def on_toggle_word_favorite(self, word: str, heart_btn=None) -> None:
            is_fav = word not in self.favorites
            (self.favorites.add if is_fav else self.favorites.remove)(word)
            self.user_data["favorites"] = sorted(self.favorites)
            self._save_user_data("Could not save user data", mark_unloaded_on_error=True)
            self._update_favorites_banner()
            if self.favorites_only:
                self.run_applied_search(reset_pagination=False)
            elif heart_btn is not None:
                heart_btn.set_text("♥" if is_fav else "♡")
                heart_btn.style(f"color: {'#D93829' if is_fav else '#666666'}; min-width: 24px;")

        # ---- Search & Render ----
        def _cancel_pending_clever_search(self) -> None:
            self._clever_search_generation += 1
            if self._clever_cancel_event is not None:
                self._clever_cancel_event.set()
                self._clever_cancel_event = None
            if self._clever_task is not None and not self._clever_task.done():
                self._clever_task.cancel()
            self._clever_task = None
            self.clever_searching = False

        def _set_combinations(self, combinations: List[Tuple[UnitRecord, ...]], truncated: bool) -> Dict[int, List[Tuple[UnitRecord, ...]]]:
            grouped: Dict[int, List[Tuple[UnitRecord, ...]]] = {}
            for combo in combinations:
                grouped.setdefault(len(combo), []).append(combo)
            self.current_combinations = combinations
            self.combinations_by_word_count = grouped
            self.combinations_truncated = truncated
            return grouped

        def _update_clever_result_count_label(self) -> None:
            if self.lbl_result_count is None:
                return
            n = len(self.current_combinations)
            noun = "combination" if n == 1 else "combinations"
            self.lbl_result_count.set_text(f"{n:,}+ {noun} found (limit reached)" if self.combinations_truncated else f"{n:,} {noun} found")

        def _start_clever_search(self, matches: List[UnitRecord], available_letters: str, include_two_letter: bool, clever_key: Tuple[Any, ...]) -> None:
            gen = self._clever_search_generation
            cancel_event = threading.Event()
            self._clever_cancel_event = cancel_event
            snapshot = list(matches)

            def _apply(combos: List[Tuple[UnitRecord, ...]], truncated: bool) -> None:
                grouped = self._set_combinations(combos, truncated)
                self._cached_clever_key = clever_key
                self._cached_clever_result = (combos, grouped, truncated)
                self._update_clever_result_count_label()
                self._sync_group_collapse_button()
                self._update_favorites_banner()
                self._render_results()

            try:
                asyncio.get_running_loop()
            except RuntimeError:
                _apply(*find_exact_word_combinations(snapshot, available_letters, include_two_letter, cancel_event=cancel_event))
                return

            self.clever_searching = True
            self._set_combinations([], False)
            if self.lbl_result_count is not None:
                self.lbl_result_count.set_text("Searching combinations...")
            self._sync_group_collapse_button()
            self._update_favorites_banner()
            self._render_results()

            async def _worker() -> None:
                try:
                    combos, truncated = await asyncio.to_thread(
                        find_exact_word_combinations, snapshot, available_letters, include_two_letter, cancel_event=cancel_event
                    )
                except asyncio.CancelledError:
                    cancel_event.set()
                    return
                if gen != self._clever_search_generation or not self.clever_mode or self.results_container is None or self.results_container.is_deleted or self.results_container.client.is_deleted:
                    return
                self.clever_searching = False
                self._clever_cancel_event = None
                self._clever_task = None
                _apply(combos, truncated)

            self._clever_task = background_tasks.create(_worker(), name="clever-mode-search")

        def _persist_view_state(self) -> None:
            """Keep letters, kinds and clever mode in browser localStorage, so a tab the phone discarded comes back as it was."""
            state = {
                "letters": self.applied_query.get("available_letters", ""),
                "kinds": sorted(self.selected_kinds),
                "clever": self.clever_mode,
            }
            if not self._view_state_ready or state == self._last_persisted_state:
                return
            self._last_persisted_state = state
            ui.run_javascript(f"try {{ localStorage.setItem({json.dumps(_VIEW_STATE_KEY)}, {json.dumps(json.dumps(state))}); }} catch (e) {{}}")

        async def _restore_view_state(self, client) -> None:
            try:
                await self._apply_saved_view_state(client)
            finally:
                self._view_state_ready = True

        async def _apply_saved_view_state(self, client) -> None:
            try:
                await client.connected(timeout=30)
                raw = await client.run_javascript(f"localStorage.getItem({json.dumps(_VIEW_STATE_KEY)})", timeout=5)
            except Exception:
                return
            if not raw or client.is_deleted:
                return
            try:
                state = json.loads(raw)
            except (TypeError, ValueError):
                return
            letters = str(state.get("letters") or "")
            kinds = {k for k in state.get("kinds") or [] if k in self.kind_buttons}
            clever = bool(state.get("clever"))
            await asyncio.to_thread(DB_LOAD_EVENT.wait)
            if client.is_deleted or self.form_letters:
                return
            with client:
                self._suppress_events = True
                try:
                    self.form_letters = letters
                    self.inp_letters.value = letters
                finally:
                    self._suppress_events = False
                if kinds:
                    self.selected_kinds = kinds
                self.clever_mode = clever
                self._sync_kind_filter_controls()
                self._sync_clever_mode_button()
                self._update_letter_count_label()
                self.applied_query = self._snapshot_form()
                self._update_pending_indicator()
                self.run_applied_search(reset_pagination=True)

        def run_applied_search(self, reset_pagination: bool = True) -> None:
            self._persist_view_state()
            self._cancel_pending_stat_filter_search()
            self._cancel_pending_clever_search()
            q = self.applied_query
            self._refresh_quest_context()

            if not GLOBAL_DB.units:
                self.current_matches = []
                self._set_combinations([], False)
                self.stat_filter_counts = {}
                self.group_visible_limits.clear()
                self._update_stat_filter_controls()
                self.lbl_result_count.set_text("0 combinations found" if self.clever_mode else "0 words loaded")
                self._sync_group_collapse_button()
                self._update_favorites_banner()
                self._render_results()
                return

            clean_rack = any(("a" <= ch.lower() <= "z") or ch in ("?", "*") for ch in q["available_letters"])
            if self.clever_mode and not clean_rack:
                self.current_matches = []
                self._set_combinations([], False)
                self.stat_filter_counts = {}
                self._update_stat_filter_controls()
                if reset_pagination:
                    self._reset_pagination()
                if self.lbl_result_count is not None:
                    self.lbl_result_count.set_text("0 combinations found")
                self._sync_group_collapse_button()
                self._update_favorites_banner()
                self._render_results()
                return

            if self.sort_mode in ("alphabetical", "length", "dps"):
                base_sort_by = self.sort_mode
            else:
                base_sort_by = "points" if self.sort_by == "combined_stats" else self.sort_by
            favorites_key = frozenset(self.favorites) if self.favorites_only else None
            used_key = frozenset(self.used_words) if (self.used_only or self.hide_used) else None
            effective_kinds = {"HARVESTER"} if q["effect_filters"] else self.selected_kinds
            base_key = (
                GLOBAL_DB.revision, q["available_letters"], q["starts_with"], q["ends_with"],
                q["contains"], q["in_order"], q["exact_amount"], q["min_length"], q["max_length"],
                q["effect_filters"], q["effect_any"],
                self.favorites_only, favorites_key, self.used_only, self.hide_used, used_key,
                frozenset(effective_kinds), self.show_two_letter_words,
            )

            if base_key == self._cached_base_key:
                base_matches = self._cached_base_matches
                self.stat_filter_counts = dict(self._cached_stat_counts)
            else:
                base_matches = GLOBAL_DB.search(
                    available_letters=q["available_letters"], starts_with=q["starts_with"], ends_with=q["ends_with"],
                    contains=q["contains"], in_order=q["in_order"], exact_amount=q["exact_amount"],
                    min_length=q["min_length"], max_length=q["max_length"],
                    effect_filters=list(q["effect_filters"]), effect_any=q["effect_any"],
                    favorites_only=self.favorites_only, favorites=self.favorites,
                    used_only=self.used_only, hide_used=self.hide_used, used_words=self.used_words,
                    kind_filters=effective_kinds, include_two_letter_words=self.show_two_letter_words,
                    sort_results=False,
                )
                stat_counts = [0] * len(STAT_FILTERS)
                for rec in base_matches:
                    mask = rec._positive_stat_mask
                    while mask:
                        bit = mask & -mask
                        stat_counts[bit.bit_length() - 1] += 1
                        mask ^= bit
                self.stat_filter_counts = {key: stat_counts[i] for i, (key, _, _, _) in enumerate(STAT_FILTERS)}
                self._cached_base_key = base_key
                self._cached_base_matches = base_matches
                self._cached_stat_counts = dict(self.stat_filter_counts)
                self._cached_max_changes.clear()
                self._cached_sorted_key = None
                self._cached_sorted_matches = []

            # Quests: count words per active quest; QUEST WORDS ONLY keeps just those words.
            active = self._quest_active
            quest_key = (
                base_key, tuple(tuple(sorted(sq.to_json().items())) for sq in self.quests),
                tuple(sorted((k, frozenset(v)) for k, v in self.mystery_hits.items())),
            )
            if quest_key != self._cached_quest_key:
                counts: List[Optional[int]] = [None, None, None]
                hit_n: Dict[int, int] = {}
                if active:
                    for i, _q, _d in active:
                        counts[i] = 0
                    ctx = self._quest_ctx
                    for rec in base_matches:
                        hits = quest_hits(rec, active, ctx)
                        if hits:
                            hit_n[id(rec)] = len(hits)
                            for i in hits:
                                counts[i] += 1
                self._cached_quest_key = quest_key
                self._cached_quest_counts = counts
                self._cached_quest_hits = hit_n
            self.quest_counts = list(self._cached_quest_counts)
            quest_hit_n = self._cached_quest_hits
            self.base_words = {r.word for r in base_matches}
            quest_filtered = bool(active) and self.quest_only
            if quest_filtered:
                base_matches = [r for r in base_matches if id(r) in quest_hit_n]
                stat_counts = [0] * len(STAT_FILTERS)
                for rec in base_matches:
                    mask = rec._positive_stat_mask
                    while mask:
                        bit = mask & -mask
                        stat_counts[bit.bit_length() - 1] += 1
                        mask ^= bit
                self.stat_filter_counts = {key: stat_counts[i] for i, (key, _, _, _) in enumerate(STAT_FILTERS)}
            if quest_filtered or self._max_changes_quest_filtered:
                # Combined-stat scaling depends on which words are in the base list.
                self._cached_max_changes.clear()
            self._max_changes_quest_filtered = quest_filtered
            self._update_quest_count_labels()
            for i, sq in enumerate(self.quests):
                if sq.kind == "DefinitionWord":
                    self._render_mystery_hits(i)
            self._update_stat_filter_controls()

            selected_stats = [key for key, _, _, _ in STAT_FILTERS if key in self.selected_stat_filters]
            if selected_stats:
                req_mask = 0
                for key in selected_stats:
                    req_mask |= STAT_FILTER_BITS[key]
                matches = [rec for rec in base_matches if (rec._positive_stat_mask & req_mask) == req_mask]
                if not self.clever_mode:
                    if len(selected_stats) > 1 and self.sort_by == "combined_stats" and self.sort_mode == "value":
                        self._sort_combined_results(matches, base_matches, selected_stats)
                    else:
                        GLOBAL_DB._sort_results(matches, sort_by=base_sort_by, descending=self.descending, group_by_length=self.group_by_length)
            elif self.clever_mode:
                matches = base_matches
            else:
                sorted_key = (base_key, quest_key if quest_filtered else None, base_sort_by, self.descending, self.group_by_length)
                if sorted_key == self._cached_sorted_key:
                    matches = self._cached_sorted_matches
                else:
                    matches = list(base_matches)
                    GLOBAL_DB._sort_results(matches, sort_by=base_sort_by, descending=self.descending, group_by_length=self.group_by_length)
                    self._cached_sorted_key = sorted_key
                    self._cached_sorted_matches = matches

            # Words that count for more quests first (stable, so the chosen sort holds within each tier).
            if quest_filtered and len(active) > 1 and not self.group_by_length and not self.clever_mode:
                matches = sorted(matches, key=lambda r: -quest_hit_n.get(id(r), 0))

            self.current_matches = matches
            if reset_pagination:
                self._reset_pagination()

            if self.clever_mode:
                clever_key = (base_key, frozenset(self.selected_stat_filters), quest_key if quest_filtered else None)
                if clever_key == self._cached_clever_key and self._cached_clever_result is not None:
                    combos, grouped, truncated = self._cached_clever_result
                    self.current_combinations, self.combinations_by_word_count, self.combinations_truncated = combos, grouped, truncated
                    self._update_clever_result_count_label()
                    self._sync_group_collapse_button()
                    self._update_favorites_banner()
                    self._render_results()
                    return
                self._start_clever_search(matches, q["available_letters"], self.show_two_letter_words, clever_key)
                return

            self._set_combinations([], False)
            n = len(matches)
            self.lbl_result_count.set_text(f"{n:,} {'word' if n == 1 else 'words'} found")
            self._sync_group_collapse_button()
            self._update_favorites_banner()
            self._render_results()

        def _reset_pagination(self) -> None:
            self.visible_limit = PAGE_SIZE
            self.collapsed_lengths.clear()
            self.collapsed_clever_groups.clear()
            self.group_visible_limits.clear()

        def _load_more(self, amount: int = PAGE_SIZE) -> None:
            self.visible_limit += amount
            self._render_results_preserving_scroll()

        def _render_results_preserving_scroll(self) -> None:
            ui.run_javascript(
                "const x = window.scrollX, y = window.scrollY; const r = () => window.scrollTo(x, y); "
                "r(); setTimeout(r, 50); setTimeout(r, 150); setTimeout(r, 350);"
            )
            self._render_results()

        def _render_results(self) -> None:
            self.results_container.clear()
            matches = self.current_matches

            with self.results_container:
                if self.clever_mode:
                    if self.clever_searching:
                        with ui.row().classes("w-full items-center justify-center gap-2 py-10"):
                            ui.spinner(size="sm", color="#795548")
                            ui.label("Searching combinations...").classes("text-sm font-bold").style("color: #595959;")
                        return
                    if not self.current_combinations:
                        with ui.column().classes("w-full items-center py-10"):
                            ui.label("No combinations found.").classes("text-base font-bold").style("color: #595959;")
                            has_rack = any(("a" <= ch.lower() <= "z") or ch in ("?", "*") for ch in self.applied_query["available_letters"])
                            ui.label("No combination uses every available letter." if has_rack else "Enter available letters and click FIND WORDS.").classes("text-sm").style("color: #777777;")
                        return
                    self._render_clever_results()
                    return

                if not matches:
                    with ui.column().classes("w-full items-center py-10"):
                        ui.label("No matching words found.").classes("text-base font-bold").style("color: #595959;")
                        ui.label("Type letters above and click FIND WORDS, or adjust your filters.").classes("text-sm").style("color: #777777;")
                    return

                if self.sort_mode == "dps":
                    active_stat = "dps"
                else:
                    active_stat = self.sort_by if (self.sort_mode == "value" and self.sort_by not in ("points", "combined_stats")) else None
                valid_word = self._find_exact_valid_word(matches)
                if valid_word is not None:
                    ui.label(f"{valid_word.word_upper} is a valid word").classes("text-sm font-bold").style("color: #087007;")
                    self._render_unit_box(valid_word, active_stat)

                remaining_matches = [rec for rec in matches if rec is not valid_word]
                if self.group_by_length:
                    grouped: Dict[int, List[UnitRecord]] = {}
                    for rec in remaining_matches:
                        grouped.setdefault(rec.length, []).append(rec)
                    gc = len(grouped)
                    for length, items in grouped.items():
                        vis = self._group_visible_count(("length", length), len(items), gc)
                        self._render_collapsible_group(
                            "length", length, f"{length} LETTER WORDS", vis, len(items),
                            lambda slice_items=items[:vis]: [self._render_unit_box(r, active_stat) for r in slice_items],
                        )
                    self._render_grouped_pagination_footer()
                    return

                visible = remaining_matches[: self.visible_limit - (1 if valid_word is not None else 0)]
                with ui.column().classes("w-full gap-1.5"):
                    for rec in visible:
                        self._render_unit_box(rec, active_stat)

                remaining = len(matches) - len(visible) - (1 if valid_word is not None else 0)
                if remaining > 0:
                    with ui.row().classes("w-full items-center justify-center gap-3 pt-3 pb-1"):
                        ui.label(f"Showing {len(visible):,} of {len(matches):,} words").classes("text-xs font-bold").style("color: #595959;")
                        ui.button(f"SHOW {min(PAGE_SIZE, remaining)} MORE", on_click=lambda: self._load_more(PAGE_SIZE)).props("unelevated dense").classes("babble-pill px-4")
                        if remaining <= 600:
                            ui.button(f"SHOW ALL ({len(matches):,})", on_click=lambda: self._load_more(remaining)).props("unelevated dense").classes("babble-pill-blue px-4")

        def _render_clever_results(self) -> None:
            if self.combinations_truncated:
                ui.label(
                    f"Showing the first {len(self.current_combinations):,} combinations "
                    "(shortest word counts first). Add more filters to narrow results."
                ).classes("text-xs font-bold pb-1").style("color: #795548;")

            gc = len(self.combinations_by_word_count)
            for wc in sorted(self.combinations_by_word_count):
                combos = self.combinations_by_word_count[wc]
                vis = self._group_visible_count(("clever", wc), len(combos), gc)
                title = f"{wc} {'WORD' if wc == 1 else 'WORDS'} PER COMBINATION"
                self._render_collapsible_group(
                    "clever", wc, title, vis, len(combos),
                    lambda slice_combos=combos[:vis]: [self._render_combination_box(c) for c in slice_combos],
                )
            self._render_grouped_pagination_footer()

        def _render_collapsible_group(
            self, mode: str, group_id: int, title: str, visible_count: int, total_count: int, render_items: Callable[[], Any]
        ) -> None:
            collapsed_set = self.collapsed_clever_groups if mode == "clever" else self.collapsed_lengths
            is_collapsed = group_id in collapsed_set
            with ui.column().classes("w-full gap-1.5 mb-2"):
                header = ui.row().classes("w-full items-center justify-between babble-group-bar")
                with header:
                    with ui.row().classes("items-center gap-2"):
                        arrow_lbl = ui.label("▸" if is_collapsed else "▾").classes("text-sm font-bold").style("color: #222222; width: 12px;")
                        ui.label(title).classes("text-xs font-bold tracking-wide").style("color: #222222;")
                    count_txt = f"{visible_count:,} / {total_count:,}" if visible_count < total_count else f"{total_count:,}"
                    ui.label(count_txt).classes("text-xs font-bold").style("color: #595959;")

                body = ui.column().classes("w-full gap-1.5")
                body.set_visibility(not is_collapsed)
                with body:
                    render_items()
                    if visible_count < total_count:
                        rem = total_count - visible_count
                        ui.button(
                            f"SHOW {min(PAGE_SIZE, rem)} MORE",
                            on_click=lambda _=None, k=(mode, group_id), t=total_count: self._load_more_group(k, t),
                        ).props("unelevated dense").classes("babble-pill px-4 self-center")

                def toggle(_=None):
                    if group_id in collapsed_set:
                        collapsed_set.remove(group_id)
                        body.set_visibility(True)
                        arrow_lbl.set_text("▾")
                    else:
                        collapsed_set.add(group_id)
                        body.set_visibility(False)
                        arrow_lbl.set_text("▸")
                    self._sync_group_collapse_button()

                header.on("click", toggle)

        def _render_word_title(self, rec: UnitRecord, color: str, size_cls: str) -> None:
            ui.html(self._word_title_html(rec, color), sanitize=False, tag="span").classes(size_cls)

        def _render_combination_box(self, combination: Tuple[UnitRecord, ...]) -> None:
            state = {"open": False, "built": False}
            box = ui.column().classes("w-full babble-combo-box gap-0")
            show_used = self._has_used_words_data()

            with box:
                with ui.row().classes("w-full items-center justify-between no-wrap gap-2"):
                    with ui.row().classes("items-center gap-2 flex-wrap min-w-0"):
                        for idx, rec in enumerate(combination):
                            if idx:
                                ui.label("+").classes("text-sm font-bold").style("color: #777777;")
                            meta = KIND_META["CURSED"] if rec.is_cursed else KIND_META.get(rec.kind, KIND_META["TOWER"])
                            with ui.row().classes("items-center gap-1"):
                                self._render_word_title(rec, meta["color"], "text-sm font-bold")
                                ui.label(f"({meta['display']})").classes("text-xs font-bold").style(f"color: {meta['color']};")
                                if show_used and rec.word in self.used_words:
                                    ui.icon("check_circle", size="14px").style("color: #2E7D32;").tooltip("Used before")
                                self._render_quest_flags(rec)

                    with ui.row().classes("items-center gap-1.5 no-wrap shrink-0"):
                        combo_val = sum(r.word_value for r in combination)
                        ui.label(f"{fmt_num(combo_val, 1)} VALUE").classes("babble-pts-tile")
                        chevron_lbl = ui.label("▸").classes("text-xs font-bold").style("color: #595959; width: 10px; text-align: right;")

                details_col = ui.column().classes("w-full gap-2 pt-2.5")
                details_col.set_visibility(False)

            def toggle_open(_e=None):
                state["open"] = not state["open"]
                is_open = state["open"]
                if is_open and not state["built"]:
                    state["built"] = True
                    with details_col:
                        for rec in combination:
                            kind_cls = "babble-unit-box-cursed" if rec.is_cursed else f"babble-unit-box-{rec.kind.lower()}"
                            with ui.column().classes(f"w-full babble-combo-unit {kind_cls} gap-1.5"):
                                self._render_unit_header(rec, include_chevron=False)
                                unit_details = ui.column().classes("w-full gap-1.5 pl-7 pr-0")
                                self._populate_expanded_details(unit_details, rec, align_under_chevron=False)
                details_col.set_visibility(is_open)
                chevron_lbl.set_text("▾" if is_open else "▸")
                box.classes(add="babble-combo-box-open") if is_open else box.classes(remove="babble-combo-box-open")

            box.on("click", toggle_open)

        def _render_unit_header(self, rec: UnitRecord, *, include_chevron: bool, preview_stats: Optional[List[Tuple[str, str, str]]] = None):
            """Shared unit header used by both regular unit cards and expanded Clever Mode cards."""
            meta = KIND_META["CURSED"] if rec.is_cursed else KIND_META.get(rec.kind, KIND_META["TOWER"])
            is_fav = rec.word in self.favorites
            preview_row = None
            chevron_lbl = None

            with ui.row().classes("w-full items-start justify-between no-wrap gap-2"):
                with ui.column().classes("gap-1 flex-grow min-w-0"):
                    with ui.row().classes("items-center gap-1.5 flex-wrap"):
                        heart_btn = (
                            ui.button("♥" if is_fav else "♡")
                            .props("flat dense round size=sm")
                            .style(f"color: {'#FF5604' if is_fav else '#666666'}; min-width: 24px; min-height: 24px; font-size: 15px; padding: 0;")
                        )
                        heart_btn.on("click.stop", lambda _e, w=rec.word, hb=heart_btn: self.on_toggle_word_favorite(w, hb))
                        self._render_word_title(rec, meta["color"], "text-base font-bold leading-tight")
                        ui.label(f"({meta['display']})").classes("text-sm font-bold leading-tight").style(f"color: {meta['color']};")
                        if self._has_used_words_data() and rec.word in self.used_words:
                            ui.icon("check_circle", size="16px").style("color: #2E7D32;").tooltip("Used before")
                        self._render_quest_flags(rec)

                    if preview_stats is not None:
                        preview_row = ui.row().classes("items-center gap-x-2 gap-y-0.5 flex-wrap pl-7")
                        with preview_row:
                            for idx_s, (val_str, lbl_str, tone) in enumerate(preview_stats):
                                if idx_s > 0:
                                    ui.label("·").classes("text-xs").style("color: #777777;")
                                with ui.row().classes("items-baseline gap-1"):
                                    ui.label(val_str).classes(f"text-xs stat-{tone}")
                                    if lbl_str:
                                        ui.label(lbl_str).classes("text-xs").style("color: #111111;")
                    self._render_boost_line(rec)

                with ui.row().classes("items-start gap-2 shrink-0"):
                    with ui.row().classes("items-center gap-1.5 pt-0.5"):
                        use_btn = ui.button("USE").props("unelevated dense").classes("babble-mini-use")
                        use_btn.tooltip("Copy word, remove its letters from Available Letters, and refresh")
                        use_btn.on("click.stop", lambda _e, w=rec.word: self.on_use_word(w))

                        def_url = build_definition_url(self.dictionary_url, rec.word)
                        def_btn = ui.button("DEFINITION").props(f'unelevated dense href="{def_url}" target="_blank"').classes("babble-mini-use")
                        def_btn.tooltip(f"Open definition for '{rec.word}'")
                        def_btn.on("click.stop", lambda _e: None)

                    with ui.column().classes("items-end gap-1"):
                        val_text = f"{fmt_num(rec.word_value, 1)} VALUE"
                        if include_chevron:
                            with ui.row().classes("items-center gap-1.5 no-wrap"):
                                ui.label(val_text).classes("babble-pts-tile")
                                chevron_lbl = ui.label("▸").classes("text-xs font-bold").style("color: #595959; width: 10px; text-align: right;")
                            ui.label(f"{rec.length} letters").classes("text-xs font-medium pr-3.5").style("color: #666666; line-height: 1;")
                        else:
                            ui.label(val_text).classes("babble-pts-tile")
                            ui.label(f"{rec.length} letters").classes("text-xs font-medium").style("color: #666666; line-height: 1;")

            return preview_row, chevron_lbl

        def _word_title_html(self, rec: UnitRecord, color: str) -> str:
            resolved = self.active_upgrades_resolved
            if not resolved or not any(ch in resolved for ch in rec.word):
                return f'<span style="color:{color};">{html.escape(rec.word_upper)}</span>'
            cat = GLOBAL_DB.upgrade_catalog
            parts: List[str] = []
            for ch in rec.word_upper:
                upg = resolved.get(ch.lower())
                if upg is None:
                    parts.append(html.escape(ch))
                    continue
                bkey, tier, val = upg
                tinfo = cat.get_tier_info(tier) if cat else DEFAULT_TIERS.get(tier, DEFAULT_TIERS[1])
                val_str = cat.format_buff_value(bkey, val) if cat else f"+{fmt_num(val, 2)}"
                blbl = cat.get_buff_label(bkey) if cat else pretty_name(bkey)
                tip = html.escape(f"{ch}: {tinfo['name']} {blbl} ({val_str})", quote=True)
                parts.append(
                    f'<span class="babble-word-upgraded-ch" '
                    f'style="background:{tinfo["color"]};border-color:{tinfo["border"]};" '
                    f'title="{tip}">{html.escape(ch)}</span>'
                )
            return f'<span style="color:{color};">{"".join(parts)}</span>'

        def _unit_header_html(self, rec: UnitRecord, preview_stats: List[Tuple[str, str, str]]) -> str:
            """Collapsed result card as one HTML string. Far cheaper than one component per label."""
            esc = html.escape
            meta = KIND_META["CURSED"] if rec.is_cursed else KIND_META.get(rec.kind, KIND_META["TOWER"])
            word_js = esc(json.dumps(rec.word), quote=True)
            is_fav = rec.word in self.favorites
            heart = (
                f'<button type="button" class="babble-card-heart" data-heart="{esc(rec.word, quote=True)}" '
                f'style="color:{"#FF5604" if is_fav else "#666666"};" '
                f"onclick=\"event.stopPropagation(); emitEvent('babble_card', {{a: 'fav', w: {word_js}}})\">"
                f'{"♥" if is_fav else "♡"}</button>'
            )
            title_bits = [
                heart,
                f'<span class="text-base font-bold leading-tight">{self._word_title_html(rec, meta["color"])}</span>',
                f'<span class="text-sm font-bold leading-tight" style="color:{meta["color"]};">({esc(meta["display"])})</span>',
            ]
            if self._has_used_words_data() and rec.word in self.used_words:
                title_bits.append('<span class="babble-card-used" title="Used before">✔</span>')
            for i, q, d in self._quest_active:
                self._quest_ctx["slot"] = i
                if not d.test(rec, q, self._quest_ctx):
                    continue
                extra = d.flag_fn(rec, q) if d.flag_fn else ""
                text = f"{SLOT_TAGS[i]} {extra}".strip()
                title_bits.append(
                    f'<span class="babble-qflag" style="background:{SLOT_COLORS[i][0]};" title="{esc(d.title(q), quote=True)}">{esc(text)}</span>'
                )

            stats_html = ""
            if preview_stats:
                items = []
                for val_str, lbl_str, tone in preview_stats:
                    lbl = f' <span style="color:#111111;">{esc(lbl_str)}</span>' if lbl_str else ""
                    items.append(f'<span class="text-xs"><span class="stat-{tone}">{esc(val_str)}</span>{lbl}</span>')
                sep = ' <span style="color:#777777;">·</span> '
                stats_html = f'<div class="babble-card-preview">{sep.join(items)}</div>'

            boost_html = ""
            if items_b := boosts_for(rec.kind, self.quest_boosts):
                noun = "tower" if rec.kind == "TOWER" else "harvester"
                boost_html = (
                    f'<div class="text-xs font-bold pl-7" style="color:#B8860B;" '
                    f'title="Global upgrades from major quests (apply to every {noun})">'
                    f'★ {esc(" · ".join(boost_text(k, v) for k, v in items_b))}</div>'
                )

            def_url = esc(build_definition_url(self.dictionary_url, rec.word), quote=True)
            actions = (
                f'<button type="button" class="babble-mini-use babble-card-btn" title="Copy word, remove its letters from Available Letters, and refresh" '
                f"onclick=\"event.stopPropagation(); emitEvent('babble_card', {{a: 'use', w: {word_js}}})\">USE</button>"
                f'<a class="babble-mini-use babble-card-btn" href="{def_url}" target="_blank" rel="noopener" '
                f'title="Open definition" onclick="event.stopPropagation()">DEFINITION</a>'
            )
            right = (
                f'<div class="babble-card-right"><div class="babble-card-actions">{actions}</div>'
                f'<div class="babble-card-value"><span class="babble-pts-tile">{fmt_num(rec.word_value, 1)} VALUE</span>'
                f'<span class="babble-card-chevron">▸</span></div>'
                f'<div class="babble-card-len">{rec.length} letters</div></div>'
            )
            return (
                f'<div class="babble-card-head"><div class="babble-card-main">'
                f'<div class="babble-card-title">{"".join(title_bits)}</div>'
                f'{stats_html}{boost_html}</div>{right}</div>'
            )

        def on_card_event(self, e) -> None:
            args = e.args if isinstance(e.args, dict) else {}
            word = str(args.get("w") or "")
            if not word:
                return
            if args.get("a") == "use":
                self.on_use_word(word)
            elif args.get("a") == "fav":
                self.on_toggle_word_favorite(word)
                if not self.favorites_only:
                    is_fav = word in self.favorites
                    ui.run_javascript(
                        f"document.querySelectorAll('[data-heart=' + CSS.escape({json.dumps(word)}) + ']').forEach(b => "
                        f"{{ b.textContent = {json.dumps('♥' if is_fav else '♡')}; b.style.color = {json.dumps('#FF5604' if is_fav else '#666666')}; }});"
                    )

        def _render_unit_box(self, rec: UnitRecord, active_stat: Optional[str]) -> None:
            state = {"open": False, "built": False}
            kind_cls = "babble-unit-box-cursed" if rec.is_cursed else f"babble-unit-box-{rec.kind.lower()}"
            box = ui.column().classes(f"w-full babble-unit-box {kind_cls} gap-0")

            with box:
                ui.html(self._unit_header_html(rec, rec.get_preview_stats(active_stat)), sanitize=False).classes("w-full")
                details_col = None

            def toggle_open(_e=None):
                nonlocal details_col
                state["open"] = not state["open"]
                is_open = state["open"]
                if is_open and not state["built"]:
                    state["built"] = True
                    with box:
                        details_col = ui.column().classes("w-full gap-1.5 pt-2 pl-7 pr-2")
                    self._populate_expanded_details(details_col, rec)
                if details_col is not None:
                    details_col.set_visibility(is_open)
                box.classes(add="babble-unit-box-open") if is_open else box.classes(remove="babble-unit-box-open")

            box.on("click", toggle_open)

        def _populate_expanded_details(self, container, rec: UnitRecord, *, align_under_chevron: bool = True) -> None:
            diff_pad = "pr-1.5" if align_under_chevron else ""

            def _render_difficulty_badge() -> None:
                if not rec.difficulty:
                    return
                color = DIFFICULTY_COLORS.get(rec.difficulty, "#111111")
                with ui.row().classes(f"items-baseline gap-1 no-wrap shrink-0 {diff_pad}"):
                    ui.label("Difficulty:").classes("text-xs").style("color: #595959;")
                    ui.label(rec.difficulty).classes("text-xs font-bold").style(f"color: {color};")

            with container:
                if rec.kind == "TOWER":
                    if rec.specials or rec.difficulty:
                        with ui.row().classes("w-full items-start justify-between gap-2 no-wrap"):
                            with ui.column().classes("gap-0.5 min-w-0"):
                                for name, val in rec.specials:
                                    with ui.row().classes("items-baseline gap-1.5"):
                                        ui.label(f"+{fmt_num(val, 2)}").classes("text-sm stat-pos")
                                        ui.label(pretty_name(name)).classes("text-sm").style("color: #000000;")
                                        if name == "crit":
                                            ui.label(f"({format_crit_summary(val)})").classes("text-sm").style("color: #000000;")
                            _render_difficulty_badge()

                    if rec.is_cursed and rec.curse_effects:
                        ui.separator().style("background-color: #C4C4C4; margin: 4px 0;")
                        ui.label("Possible Curse Effects").classes("babble-field-lbl")
                        with ui.column().classes("gap-0.5"):
                            for effect in rec.curse_effects:
                                ui.label(pretty_name(effect)).classes("text-sm").style("color: #000000;")

                    ui.separator().style("background-color: #C4C4C4; margin: 4px 0;")
                    ui.label("TOWER STATS").classes("babble-field-lbl")
                    self._render_stat_grid([
                        ("Damage", fmt_num(rec.damage, 2), self._cmp_tone(rec.damage, TOWER_DEFAULTS["damage"])),
                        ("DPS", fmt_num(rec.dps, 2), self._cmp_tone(rec.dps, TOWER_DEFAULTS["dps"])),
                        ("Attack Speed", f"{fmt_num(rec.attack_speed, 2)} ({fmt_num(rec.attacks_per_second, 2)}/sec)", self._cmp_tone(rec.attack_speed, TOWER_DEFAULTS["attackSpeed"])),
                        ("Range", fmt_num(rec.range, 2), self._cmp_tone(rec.range, TOWER_DEFAULTS["range"])),
                        ("HP", fmt_num(rec.health, 1), self._cmp_tone(rec.health, TOWER_DEFAULTS["health"])),
                        ("Armor", fmt_num(rec.armor, 2), self._cmp_tone(rec.armor, TOWER_DEFAULTS["armor"])),
                    ])

                elif rec.kind == "HARVESTER":
                    if rec.harvest_resources or rec.specials or rec.difficulty:
                        with ui.row().classes("w-full items-start justify-between gap-2 no-wrap"):
                            with ui.column().classes("gap-0.5 min-w-0"):
                                if rec.harvest_resources:
                                    with ui.row().classes("items-center gap-4 flex-wrap pb-1"):
                                        for res in rec.harvest_resources:
                                            letter, fg, rbg = RESOURCE_COLORS.get(res, ("?", "#111111", "#CCCCCC"))
                                            with ui.row().classes("items-center gap-1.5"):
                                                ui.label(letter).classes("babble-res-dot").style(f"background-color: {rbg}; color: {fg};")
                                                ui.label(f"Resource {res.title()}").classes("text-sm font-bold").style("color: #111111;")
                                for name, val in rec.specials:
                                    with ui.row().classes("items-baseline gap-1.5"):
                                        ui.label(f"+{fmt_num(val, 2)}").classes("text-sm stat-pos")
                                        ui.label(pretty_name(name)).classes("text-sm").style("color: #000000;")
                            _render_difficulty_badge()

                    ui.separator().style("background-color: #C4C4C4; margin: 4px 0;")
                    ui.label("HARVESTER STATS").classes("babble-field-lbl")
                    arm_val = rec.armor if rec.armor is not None else 0.0
                    self._render_stat_grid([
                        ("Harvest Amount", fmt_num(rec.harvest_amount, 2), self._cmp_tone(rec.harvest_amount, HARVESTER_DEFAULTS["harvestAmount"])),
                        ("Harvest Speed", f"{fmt_num(rec.harvest_speed, 2)}/s ({fmt_num(rec.harvest_interval, 3)}s)", self._cmp_tone(rec.harvest_speed, 1.0 / 3.2)),
                        ("Harvest Rate", f"{fmt_num(rec.harvest_rate, 2)}/s", self._cmp_tone(rec.harvest_rate, 2.0 / 3.2)),
                        ("Range", fmt_num(rec.harvest_range, 2), self._cmp_tone(rec.harvest_range, HARVESTER_DEFAULTS["harvestRange"])),
                        ("Resource Types", str(rec.harvest_types or 0), "pos" if (rec.harvest_types or 0) > 1 else "neutral"),
                        ("HP", fmt_num(rec.health, 1), self._cmp_tone(rec.health, HARVESTER_DEFAULTS["health"])),
                        ("Armor", fmt_num(arm_val, 2), "pos" if arm_val > 0.01 else "neutral"),
                    ])

                else:  # MOD
                    if not rec.deltas:
                        ui.label("No modifier effects defined.").classes("text-sm").style("color: #666666;")
                    else:
                        for stat, op, val in rec.deltas:
                            with ui.row().classes("items-baseline gap-1.5"):
                                val_lbl = (
                                    f"×{fmt_num(val, 3)}"
                                    if op == "mult"
                                    else (f"-{fmt_num(val, 2)}s" if op == "reduce" else f"+{fmt_num(val, 2)}")
                                )
                                ui.label(val_lbl).classes("text-sm stat-pos")
                                ui.label(pretty_name(stat)).classes("text-sm").style("color: #000000;")
                                if op:
                                    ui.label(f"({'add' if op.lower() == 'grant' else op})").classes("text-xs").style("color: #666666;")
                                if stat == "crit":
                                    ui.label(f"({format_crit_summary(val)})").classes("text-sm").style("color: #000000;")

                if rec._has_letter_upgrade and self.active_upgrades_resolved:
                    self._render_word_upgrade_breakdown(rec)

                self._render_semantic_bonuses(rec)

        def _render_word_upgrade_breakdown(self, rec: UnitRecord) -> None:
            resolved = self.active_upgrades_resolved
            cat = GLOBAL_DB.upgrade_catalog
            hits: List[Tuple[str, int, str, int, float]] = []
            seen: Set[str] = set()
            for ch in rec.word:
                if ch in seen or ch not in resolved:
                    continue
                seen.add(ch)
                bkey, tier, val = resolved[ch]
                cnt = rec.word.count(ch)
                hits.append((ch.upper(), cnt, bkey, tier, val * cnt))
            if not hits:
                return
            ui.separator().style("background-color: #C4C4C4; margin: 4px 0;")
            ui.label("LETTER UPGRADES APPLIED").classes("babble-field-lbl")
            with ui.row().classes("w-full items-center gap-1.5 flex-wrap"):
                for ch_up, cnt, bkey, tier, total_val in hits:
                    tinfo = cat.get_tier_info(tier) if cat else DEFAULT_TIERS.get(tier, DEFAULT_TIERS[1])
                    val_str = cat.format_buff_value(bkey, total_val) if cat else f"+{fmt_num(total_val, 2)}"
                    blbl = cat.get_buff_label(bkey) if cat else pretty_name(bkey)
                    cnt_txt = f" ×{cnt}" if cnt > 1 else ""
                    with ui.element("span").classes("babble-upg-summary-chip").style(
                        f"background:{tinfo['color']}; border-color:{tinfo['border']}; cursor: default;"
                    ):
                        ui.label(f"{ch_up}{cnt_txt}: {val_str} {blbl}").classes("text-xs font-bold")

        def _render_semantic_bonuses(self, rec: UnitRecord) -> None:
            sem_idx = GLOBAL_DB.semantic_index
            if sem_idx is None or not sem_idx.loaded:
                return

            is_mod = rec.kind == "MOD"
            ui.separator().style("background-color: #C4C4C4; margin: 4px 0;")

            section = ui.column().classes("w-full gap-1.5")
            section.on("click.stop", lambda _e: None)

            state: Dict[str, Any] = {
                "filter": "",
                "limit": SEMANTIC_PAGE_SIZE,
                "matches": [],
                "ready": True,
            }

            with section:
                header_row = ui.row().classes("w-full items-center justify-between gap-2 flex-wrap")
                with header_row:
                    title_lbl = ui.label("SEMANTIC BONUSES (0 TOTAL)").classes("babble-field-lbl")
                    controls_row = ui.row().classes("items-center gap-1.5 no-wrap")

                chips_box = ui.column().classes("w-full gap-1.5")

            def _partner_color(word: str) -> str:
                partner = GLOBAL_DB.by_word.get(word)
                if partner is not None:
                    meta = KIND_META["CURSED"] if partner.is_cursed else KIND_META.get(partner.kind, KIND_META["TOWER"])
                    return meta["color"]
                return KIND_META["TOWER"]["color"] if is_mod else KIND_META["MOD"]["color"]

            def _refresh_list() -> None:
                if chips_box.is_deleted or chips_box.client.is_deleted:
                    return
                all_matches: List[Tuple[str, int]] = state["matches"]
                ready: bool = state["ready"]
                q = state["filter"].strip().lower()

                filtered = [item for item in all_matches if q in item[0]] if q else all_matches

                if not ready:
                    title_lbl.set_text("SEMANTIC BONUSES (INDEXING...)")
                else:
                    title_lbl.set_text(f"SEMANTIC BONUSES ({len(all_matches):,} TOTAL)")

                chips_box.clear()
                with chips_box:
                    if not ready:
                        with ui.row().classes("items-center gap-2 py-1"):
                            ui.spinner(size="xs", color="#5E35B1")
                            ui.label("Indexing semantic bonuses in background...").classes("text-xs").style("color: #595959;")
                    if not filtered:
                        if ready:
                            msg = "No matching semantic bonuses." if q else "No semantic bonuses for this word."
                            ui.label(msg).classes("text-xs").style("color: #666666;")
                        return

                    visible = filtered[: state["limit"]]
                    with ui.row().classes("w-full items-center gap-1.5 flex-wrap babble-sem-list"):
                        for partner_word, pct in visible:
                            color = _partner_color(partner_word)
                            with ui.element("span").classes("babble-sem-chip").style(f"border-color: {color};"):
                                ui.label(partner_word.upper()).style(f"color: {color};")
                                ui.label(f"+{pct}%").classes("babble-sem-pct")

                    rem = len(filtered) - len(visible)
                    if rem > 0:
                        with ui.row().classes("w-full items-center justify-between gap-2"):
                            ui.label(f"Showing {len(visible):,} of {len(filtered):,}").classes("text-xs").style("color: #595959;")
                            more_btn = ui.button(f"SHOW {min(SEMANTIC_PAGE_SIZE, rem)} MORE").props("unelevated dense").classes("babble-pill px-3 text-xs")
                            more_btn.on("click.stop", lambda _e: _show_more())

            def _show_more() -> None:
                state["limit"] += SEMANTIC_PAGE_SIZE
                _refresh_list()

            def _load_matches() -> None:
                matches, ready = GLOBAL_DB.get_semantic_bonuses(rec)
                state["matches"] = matches
                state["ready"] = ready

            _load_matches()

            with controls_row:
                filter_inp = (
                    ui.input(
                        placeholder="SEARCH",
                        on_change=lambda e: (
                            state.update({"filter": str(e.value or ""), "limit": SEMANTIC_PAGE_SIZE}),
                            _refresh_list(),
                        ),
                    )
                    .props("outlined dense clearable")
                    .classes("babble-input w-44")
                    .style("font-size: 11px;")
                )
                filter_inp.on("click.stop", lambda _e: None)

            controls_row.set_visibility(bool(state["matches"]) or not state["ready"])
            _refresh_list()

            if not state["ready"]:
                async def _wait_thresholds() -> None:
                    await asyncio.to_thread(sem_idx._thresholds_ready.wait)
                    if chips_box.is_deleted or chips_box.client.is_deleted:
                        return
                    _load_matches()
                    controls_row.set_visibility(bool(state["matches"]))
                    _refresh_list()

                background_tasks.create(_wait_thresholds(), name=f"semantic-wait-{rec.word}")

        @staticmethod
        def _render_stat_grid(items: List[Tuple[str, str, str]]) -> None:
            with ui.element("div").classes("w-full grid grid-cols-2 gap-x-6 gap-y-1 pt-0.5"):
                for lbl, val, tone in items:
                    with ui.row().classes("items-baseline gap-1.5 no-wrap"):
                        ui.label(f"{lbl}:").classes("text-xs").style("color: #595959;")
                        ui.label(val).classes(f"text-xs stat-{tone}")

        @staticmethod
        def _cmp_tone(val: Optional[float], default: float) -> str:
            if val is None:
                return "neutral"
            return "pos" if val > default + 0.01 else ("neg" if val < default - 0.01 else "neutral")

        # ---- Letter Upgrades Dialog & Logic ----
        def _sync_upgrades_button(self) -> None:
            if self.btn_upgrades is None:
                return
            count = len(self.active_upgrades_resolved)
            self.btn_upgrades.set_text(f"UPGRADES ({count})" if count else "UPGRADES")

        def _apply_letter_upgrades(self, *, refresh_search: bool = True) -> None:
            cat = GLOBAL_DB.upgrade_catalog
            if cat is None or not cat.loaded:
                self.active_upgrades_resolved = {}
                GLOBAL_DB.apply_letter_upgrades({})
            else:
                valid_sel: Dict[str, Tuple[str, int]] = {}
                for ch, (bkey, tier) in self.letter_upgrades.items():
                    avail = cat.get_available_tiers(ch, bkey)
                    if not avail:
                        continue
                    use_tier = tier if tier in avail else avail[0]
                    if cat.get_value(ch, bkey, use_tier) is not None:
                        valid_sel[ch] = (bkey, use_tier)
                self.letter_upgrades = valid_sel
                self.active_upgrades_resolved = cat.resolve_active_upgrades(valid_sel)
                GLOBAL_DB.apply_letter_upgrades(self.active_upgrades_resolved)
            self._sync_upgrades_button()
            if refresh_search:
                self.run_applied_search(reset_pagination=False)

        def _select_upgrade_letter(self, ch: str) -> None:
            self.selected_upgrade_letter = ch
            self._refresh_upgrades_dialog()

        def _set_letter_upgrade(self, ch: str, buff_key: str) -> None:
            cat = GLOBAL_DB.upgrade_catalog
            if cat is None or not cat.loaded:
                return
            avail = cat.get_available_tiers(ch, buff_key)
            if not avail:
                return
            prev = self.letter_upgrades.get(ch)
            if prev is not None and prev[0] == buff_key and prev[1] in avail:
                return
            self.letter_upgrades[ch] = (buff_key, avail[0])
            self._apply_letter_upgrades(refresh_search=True)
            self._refresh_upgrades_dialog()

        def _step_letter_tier(self, ch: str, delta: int) -> None:
            cat = GLOBAL_DB.upgrade_catalog
            cur = self.letter_upgrades.get(ch)
            if cat is None or cur is None:
                return
            bkey, tier = cur
            avail = cat.get_available_tiers(ch, bkey)
            if not avail:
                return
            idx = avail.index(tier) if tier in avail else 0
            nxt = idx + delta
            if nxt < 0:
                self.letter_upgrades.pop(ch, None)
            elif nxt < len(avail):
                self.letter_upgrades[ch] = (bkey, avail[nxt])
            else:
                return
            self._apply_letter_upgrades(refresh_search=True)
            self._refresh_upgrades_dialog()

        def _remove_letter_upgrade(self, ch: str) -> None:
            if ch in self.letter_upgrades:
                self.letter_upgrades.pop(ch, None)
                self._apply_letter_upgrades(refresh_search=True)
                self._refresh_upgrades_dialog()

        def _clear_all_letter_upgrades(self) -> None:
            if not self.letter_upgrades:
                return
            self.letter_upgrades.clear()
            self._apply_letter_upgrades(refresh_search=True)
            self._refresh_upgrades_dialog()

        def _open_upgrades_dialog(self) -> None:
            if self.upgrades_dialog is None:
                return
            self._refresh_upgrades_dialog()
            self.upgrades_dialog.open()

        def _build_upgrades_dialog(self) -> None:
            self.upgrades_dialog = ui.dialog()
            with self.upgrades_dialog, ui.card().classes("w-[820px] max-w-full gap-3").style(
                "background: #F4F4F4; border: 1px solid #B7B7B7;"
            ):
                with ui.row().classes("w-full items-center justify-between gap-2"):
                    with ui.column().classes("gap-0.5"):
                        ui.label("LETTER UPGRADES").classes("text-sm font-bold").style("color: #222222;")
                        ui.label(
                            "Click any letter tile to choose its upgrade. Use + and - to switch between available tiers (Silver, Gold, Diamond)."
                        ).classes("text-xs").style("color: #595959;")
                    with ui.row().classes("items-center gap-1.5"):
                        for tid in (1, 2, 3):
                            tinfo = DEFAULT_TIERS[tid]
                            with ui.element("span").classes("babble-upg-summary-chip").style(
                                f"background:{tinfo['color']}; border-color:{tinfo['border']}; cursor: default; font-size: 10px;"
                            ):
                                ui.label(tinfo["name"])

                self.upgrades_grid_container = ui.element("div").classes("w-full")
                ui.separator().style("background-color: #C4C4C4;")
                self.upgrades_picker_container = ui.column().classes("w-full gap-2")
                ui.separator().style("background-color: #C4C4C4;")
                with ui.row().classes("w-full items-center justify-between gap-2 flex-wrap"):
                    self.upgrades_summary_container = ui.row().classes("items-center gap-1.5 flex-wrap flex-grow")
                    with ui.row().classes("items-center gap-2 shrink-0"):
                        ui.button("CLEAR ALL", on_click=self._clear_all_letter_upgrades).props("unelevated dense").classes("babble-pill px-3 text-xs")
                        ui.button("CLOSE", on_click=self.upgrades_dialog.close).props("unelevated dense").classes("babble-pill-blue px-4 text-xs")

        def _refresh_upgrades_dialog(self) -> None:
            if (
                self.upgrades_grid_container is None
                or self.upgrades_picker_container is None
                or self.upgrades_summary_container is None
            ):
                return
            cat = GLOBAL_DB.upgrade_catalog
            self.upgrades_grid_container.clear()
            self.upgrades_picker_container.clear()
            self.upgrades_summary_container.clear()

            if cat is None or not cat.loaded:
                with self.upgrades_grid_container:
                    ui.label(
                        "Upgrade data is not loaded. Link the game folder or load upgrades.json in Options."
                    ).classes("text-xs font-bold py-4").style("color: #B71C1C;")
                return

            with self.upgrades_grid_container:
                with ui.element("div").classes("babble-letter-grid"):
                    for ch in _ALPHABET:
                        cur = self.letter_upgrades.get(ch)
                        pts = (cat.letters.get(ch) or {}).get("scrabble", SCRABBLE_POINTS.get(ch.lower(), 1))
                        is_selected = self.selected_upgrade_letter == ch

                        with ui.element("div").classes("babble-letter-slot"):
                            # Top '+' slot
                            with ui.element("div").classes("babble-tier-slot"):
                                if cur is not None:
                                    bkey, tier = cur
                                    avail = cat.get_available_tiers(ch, bkey)
                                    idx = avail.index(tier) if tier in avail else 0
                                    can_up = idx + 1 < len(avail)
                                    btn_plus = ui.button(
                                        "+",
                                        on_click=lambda _e, c=ch: self._step_letter_tier(c, 1),
                                    ).props("unelevated dense").classes("babble-tier-btn")
                                    if not can_up:
                                        btn_plus.props("disable")
                                        btn_plus.tooltip("Already at max tier for this upgrade")
                                    else:
                                        nxt_name = cat.get_tier_info(avail[idx + 1])["name"]
                                        btn_plus.tooltip(f"Upgrade {ch} to {nxt_name}")

                            # Center Scrabble-style letter tile
                            tile_cls = "babble-letter-tile" + (" babble-letter-tile-selected" if is_selected else "")
                            tile_style = ""
                            tip = f"Click to select an upgrade for {ch}"
                            if cur is not None:
                                bkey, tier = cur
                                tinfo = cat.get_tier_info(tier)
                                val = cat.get_value(ch, bkey, tier) or 0.0
                                val_txt = cat.format_buff_value(bkey, val)
                                blbl = cat.get_buff_label(bkey)
                                tile_style = f"background: {tinfo['color']}; border-color: {tinfo['border']};"
                                tip = f"{ch}: {tinfo['name']} {blbl} ({val_txt}) — click to change"

                            tile = ui.element("div").classes(tile_cls).style(tile_style)
                            tile.on("click", lambda _e, c=ch: self._select_upgrade_letter(c))
                            tile.tooltip(tip)
                            with tile:
                                ui.label(ch).classes("babble-letter-char")
                                ui.label(str(pts)).classes("babble-letter-pts")

                            # Bottom '-' slot
                            with ui.element("div").classes("babble-tier-slot"):
                                if cur is not None:
                                    bkey, tier = cur
                                    avail = cat.get_available_tiers(ch, bkey)
                                    idx = avail.index(tier) if tier in avail else 0
                                    btn_minus = ui.button(
                                        "−",
                                        on_click=lambda _e, c=ch: self._step_letter_tier(c, -1),
                                    ).props("unelevated dense").classes("babble-tier-btn")
                                    if idx > 0:
                                        prev_name = cat.get_tier_info(avail[idx - 1])["name"]
                                        btn_minus.tooltip(f"Downgrade {ch} to {prev_name}")
                                    else:
                                        btn_minus.tooltip(f"Remove upgrade from {ch}")

            with self.upgrades_picker_container:
                sel_ch = self.selected_upgrade_letter
                if not sel_ch:
                    ui.label("Click any letter tile above to select its upgrade type.").classes("text-xs").style("color: #595959;")
                else:
                    cur = self.letter_upgrades.get(sel_ch)
                    with ui.row().classes("w-full items-center justify-between gap-2 flex-wrap"):
                        with ui.row().classes("items-center gap-2"):
                            ui.label(f'SELECT UPGRADE FOR "{sel_ch}"').classes("babble-field-lbl")
                            if cur is not None:
                                bkey, tier = cur
                                tinfo = cat.get_tier_info(tier)
                                val = cat.get_value(sel_ch, bkey, tier) or 0.0
                                with ui.element("span").classes("babble-upg-summary-chip").style(
                                    f"background:{tinfo['color']}; border-color:{tinfo['border']}; cursor: default;"
                                ):
                                    ui.label(f"{tinfo['name']} {cat.get_buff_label(bkey)} ({cat.format_buff_value(bkey, val)})")
                        if cur is not None:
                            ui.button(
                                "REMOVE UPGRADE",
                                on_click=lambda _e, c=sel_ch: self._remove_letter_upgrade(c),
                            ).props("unelevated dense").classes("babble-pill px-3 text-xs")

                    with ui.element("div").classes("babble-upgrade-grid"):
                        for bmeta in cat.buff_types:
                            bkey = bmeta["key"]
                            blbl = bmeta["label"]
                            avail = cat.get_available_tiers(sel_ch, bkey)
                            vals_txt = " / ".join(
                                cat.format_buff_value(bkey, v)
                                for t in avail
                                if (v := cat.get_value(sel_ch, bkey, t)) is not None
                            )
                            if len(avail) == 1:
                                vals_txt = f"{vals_txt} ({cat.get_tier_info(avail[0])['name']} only)"
                            is_active = cur is not None and cur[0] == bkey
                            choice_cls = "babble-upgrade-choice" + (" babble-upgrade-choice-active" if is_active else "")
                            choice = ui.element("div").classes(choice_cls)
                            choice.on("click", lambda _e, c=sel_ch, bk=bkey: self._set_letter_upgrade(c, bk))
                            with choice:
                                ui.label(blbl).classes("text-xs font-bold leading-tight").style("color: #111111;")
                                ui.label(vals_txt).classes("text-[11px] font-bold leading-tight").style("color: #087007;")

            with self.upgrades_summary_container:
                if not self.letter_upgrades:
                    ui.label("No letter upgrades active.").classes("text-xs").style("color: #666666;")
                else:
                    for ch in sorted(self.letter_upgrades):
                        bkey, tier = self.letter_upgrades[ch]
                        tinfo = cat.get_tier_info(tier)
                        val = cat.get_value(ch, bkey, tier) or 0.0
                        chip = ui.element("span").classes("babble-upg-summary-chip").style(
                            f"background:{tinfo['color']}; border-color:{tinfo['border']};"
                        )
                        chip.on("click", lambda _e, c=ch: self._select_upgrade_letter(c))
                        with chip:
                            ui.label(f"{ch}: {cat.format_buff_value(bkey, val)} {cat.get_buff_label(bkey)}")

        # ---- Settings Dialog & Uploads ----
        def _set_settings_file_status(self, key: str, size_bytes: Optional[int], loaded: bool) -> None:
            if loaded and size_bytes is not None:
                text = format_file_size(size_bytes)
            else:
                loaded, text = False, "File not loaded"
            self.settings_file_status[key] = (text, loaded)
            if (label := self.settings_file_labels.get(key)) is not None:
                label.set_text(text)
                label.style(f"background-color: {'#2E7D32' if loaded else '#B71C1C'} !important;")
            if (upload := self.settings_upload_boxes.get(key)) is not None:
                upload.classes(remove="babble-file-loaded babble-file-not-loaded", add="babble-file-loaded" if loaded else "babble-file-not-loaded")
            self._update_main_file_status()

        def _file_load_summary(self) -> Tuple[str, bool]:
            missing = [_FILE_SUMMARY_LABELS[k] for k, (_, ok) in self.settings_file_status.items() if not ok]
            return ("All files loaded", True) if not missing else (f"Missing: {', '.join(missing)}", False)

        def _update_main_file_status(self) -> None:
            if self.lbl_file_status is not None:
                text, loaded = self._file_load_summary()
                self.lbl_file_status.set_text(text)
                self.lbl_file_status.style(f"color: {'#2E7D32' if loaded else '#B71C1C'} !important;")

        def _sync_db_file_statuses(self) -> None:
            self._set_settings_file_status("units", GLOBAL_DB.source_size_bytes, bool(GLOBAL_DB.source_path and GLOBAL_DB._base_records))
            self._set_settings_file_status(
                "cursed", GLOBAL_DB.extra_source_size_bytes,
                bool(GLOBAL_DB.extra_source_path and any(r.is_cursed for r in GLOBAL_DB._extra_records)),
            )
            self._set_settings_file_status("blacklist", GLOBAL_DB.blacklist_size_bytes, GLOBAL_DB.blacklist_loaded)
            self._set_settings_file_status(
                "semantic",
                GLOBAL_DB.semantic_source_size_bytes,
                bool(GLOBAL_DB.semantic_index and GLOBAL_DB.semantic_index.loaded),
            )
            self._set_settings_file_status(
                "upgrades",
                GLOBAL_DB.upgrades_source_size_bytes,
                bool(GLOBAL_DB.upgrade_catalog and GLOBAL_DB.upgrade_catalog.loaded),
            )
            self._sync_game_folder_status()

        def _sync_used_words_from_disk(self) -> None:
            """Refresh in-memory user_data/used_words after linking or background dictionary sync."""
            if self.user_data_path.is_file():
                try:
                    loaded = load_user_data_json(self.user_data_path)
                    self.user_data = loaded
                    self.favorites = set(loaded["favorites"])
                    self.used_words = set(loaded.get("used_words", []))
                    self.dictionary_url = normalize_dictionary_url(
                        loaded.get("dictionary_url", DEFAULT_DICTIONARY_URL)
                    )
                    self.game_folder = clean_folder_path(loaded.get("game_folder", ""))
                    self.user_data_size_bytes = self.user_data_path.stat().st_size
                    self.user_data_loaded = True
                    self._set_settings_file_status("user_data", self.user_data_size_bytes, True)
                    self._sync_used_filter_controls()
                    return
                except (OSError, UnicodeDecodeError, json.JSONDecodeError, ValueError):
                    pass
            if GLOBAL_DB.last_synced_dictionary_words is not None:
                self.used_words = set(GLOBAL_DB.last_synced_dictionary_words)
                self.user_data["used_words"] = sorted(self.used_words)
                self._sync_used_filter_controls()

        def _sync_game_folder_status(self) -> None:
            if self.lbl_game_folder_status is None:
                return
            linked = bool(GLOBAL_DB.linked_game_folder)
            if linked:
                self.lbl_game_folder_status.set_text("Linked to game files")
                self.lbl_game_folder_status.style("background-color: #2E7D32 !important;")
            else:
                self.lbl_game_folder_status.set_text("Not linked")
                self.lbl_game_folder_status.style("background-color: #757575 !important;")

        def _build_settings_dialog(self) -> None:
            self.settings_dialog = ui.dialog()
            sizes = {
                "units": GLOBAL_DB.source_size_bytes,
                "cursed": GLOBAL_DB.extra_source_size_bytes,
                "blacklist": GLOBAL_DB.blacklist_size_bytes,
                "semantic": GLOBAL_DB.semantic_source_size_bytes,
                "upgrades": GLOBAL_DB.upgrades_source_size_bytes,
                "user_data": self.user_data_size_bytes,
            }
            loaders = [
                ("units", "UNITS JSON", r"The file that contains most of the games words and their stats. This is found inside the game files in Towers of Babble\TowersOfBabble_Data\StreamingAssets.", ".json", self._handle_units_upload),
                ("cursed", "CURSED WORDS (JSON / TXT)", r"Extracted automatically when linking the game folder, or upload cursed_words.txt from StreamingAssets or a cursed_words.json file manually. (optional)", ".json,.txt", self._handle_cursed_upload),
                ("blacklist", "BLACKLIST TXT", r"The file that contains the words the developer has blacklisted and therefore do not exist inside the game. This is found inside the game files in Towers of Babble\TowersOfBabble_Data\StreamingAssets. (optional, but will show invalid words in search result)", ".txt", self._handle_blacklist_upload),
                ("semantic", "SEMANTIC JSON", "Contains semantic bonus pairings between mods and towers/harvesters. Extracted automatically from resources.assets when linking the game folder, or loaded from game_data/semantic.json offline. (optional)", ".json", self._handle_semantic_upload),
                ("upgrades", "UPGRADES JSON", "Contains per-letter upgrade types, tiers, and stat bonuses. Extracted automatically from balance.json and Assembly-CSharp.dll when linking the game folder, or loaded from game_data/upgrades.json offline. (optional)", ".json", self._handle_upgrades_upload),
                ("user_data", "USER DATA JSON", "A file for storing your data. Currently stores favorite words, used words and custom settings (such as your dictionary link). Should be missing if this is the first time you have opened the program, will be made when you favorite/use a word or save settings.", ".json", self._handle_user_data_upload),
            ]

            with self.settings_dialog, ui.card().classes("w-[760px] max-w-full").style("background: #F4F4F4; border: 1px solid #B7B7B7;"):
                ui.label("OPTIONS").classes("text-sm font-bold").style("color: #222222;")
                ui.label("Link the game folder for automatic updates, or load individual files below.").classes("text-xs").style("color: #595959;")

                with ui.column().classes("w-full gap-1"):
                    with ui.row().classes("w-full items-center justify-between gap-2"):
                        ui.label("GAME FOLDER (AUTO-EXTRACT)").classes("text-xs font-bold").style("color: #222222;")
                        self.lbl_game_folder_status = ui.label("Not linked").classes("babble-file-status text-xs")
                    ui.label(
                        r"Select or paste your Towers of Babble install folder (e.g. C:\Program Files (x86)\Steam\steamapps\common\Towers of Babble). "
                        "Automatically loads units.json, blacklist.txt, cursed towers, semantic bonuses, letter upgrades, and syncs your in-game word dictionary into user_data.json on startup."
                    ).classes("text-xs leading-relaxed").style("color: #595959;")
                    with ui.row().classes("w-full items-center gap-2 no-wrap"):
                        self.inp_game_folder = ui.input(
                            value=self.game_folder,
                            placeholder=r"C:\Program Files (x86)\Steam\steamapps\common\Towers of Babble",
                        ).props("outlined dense").classes("flex-grow babble-input")
                        self.inp_game_folder.on("keydown.enter", lambda _e: background_tasks.create(self._link_game_folder()))
                        ui.button("BROWSE", on_click=self._browse_game_folder).props("unelevated dense").classes("babble-pill px-3 h-9 text-xs")
                        ui.button("LINK", on_click=lambda: self._link_game_folder()).props("unelevated dense").classes("babble-pill-blue px-4 h-9 text-xs")
                        ui.button("UNLINK", on_click=self._unlink_game_folder).props("unelevated dense").classes("babble-pill px-3 h-9 text-xs")
                    self._sync_game_folder_status()
                ui.separator().style("background-color: #C4C4C4;")

                for key, title, desc, accept, handler in loaders:
                    with ui.column().classes("w-full gap-1"):
                        ui.label(title).classes("text-xs font-bold").style("color: #222222;")
                        ui.label(desc).classes("text-xs leading-relaxed").style("color: #595959;")
                        with ui.row().classes("w-full items-center justify-between gap-2 flex-wrap"):
                            status_text, loaded = self.settings_file_status[key]
                            status_lbl = ui.label(status_text).classes("babble-file-status text-xs").style(f"background-color: {'#2E7D32' if loaded else '#B71C1C'} !important;")
                            self.settings_file_labels[key] = status_lbl
                            upload = ui.upload(label="LOAD", auto_upload=True, max_file_size=100_000_000, on_upload=handler).props(f'accept="{accept}" flat bordered').classes("w-40 babble-file-upload")
                            self.settings_upload_boxes[key] = upload
                            self._set_settings_file_status(key, sizes[key], loaded)
                    ui.separator().style("background-color: #C4C4C4;")

                with ui.column().classes("w-full gap-1"):
                    ui.label("DICTIONARY LINK").classes("text-xs font-bold").style("color: #222222;")
                    ui.label(
                        "Paste the query link of any dictionary website you want the DEFINITION button to use. "
                        "The searched word is added to the end of the link (or replaces {word} if included). "
                        "Leave blank or click DEFAULT to use OneLook (https://onelook.com/?w=). "
                        "Other examples: https://www.merriam-webster.com/dictionary/ or https://en.wiktionary.org/wiki/."
                    ).classes("text-xs leading-relaxed").style("color: #595959;")
                    with ui.row().classes("w-full items-center gap-2 no-wrap"):
                        self.inp_dictionary_url = ui.input(value=self.dictionary_url, placeholder=DEFAULT_DICTIONARY_URL).props("outlined dense").classes("flex-grow babble-input")
                        self.inp_dictionary_url.on("keydown.enter", lambda _e: self._save_dictionary_url())
                        ui.button("SAVE", on_click=self._save_dictionary_url).props("unelevated dense").classes("babble-pill-blue px-4 h-9 text-xs")
                        ui.button("DEFAULT", on_click=self._reset_dictionary_url).props("unelevated dense").classes("babble-pill px-3 h-9 text-xs")
                ui.separator().style("background-color: #C4C4C4;")

                with ui.row().classes("w-full justify-end mt-2"):
                    ui.button("CLOSE", on_click=self.settings_dialog.close).props("unelevated dense").classes("babble-pill px-4")

        async def _browse_game_folder(self) -> None:
            selected: Optional[str] = None
            initial_dir = self.game_folder or r"C:\Program Files (x86)\Steam\steamapps\common"
            if app.native.main_window is not None:
                try:
                    import webview
                    dialog_type = getattr(getattr(webview, "FileDialog", None), "FOLDER", 20)
                    result = await app.native.main_window.create_file_dialog(dialog_type=dialog_type, directory=initial_dir)
                    if result:
                        selected = result[0] if isinstance(result, (list, tuple)) else str(result)
                except Exception as exc:
                    ui.notify(f"Could not open folder picker: {exc}", type="negative")
                    return
            else:
                def _tk_pick() -> str:
                    import tkinter as tk
                    from tkinter import filedialog
                    root = tk.Tk()
                    root.withdraw()
                    try:
                        return filedialog.askdirectory(initialdir=initial_dir, title="Select Towers of Babble Folder") or ""
                    finally:
                        root.destroy()
                try:
                    selected = await asyncio.to_thread(_tk_pick)
                except Exception as exc:
                    ui.notify(f"Could not open folder picker: {exc}", type="negative")
                    return

            if selected:
                if self.inp_game_folder is not None:
                    self.inp_game_folder.value = selected
                await self._link_game_folder(selected)

        async def _link_game_folder(self, raw_path: Optional[str] = None) -> None:
            candidate = clean_folder_path(
                raw_path if raw_path is not None else (self.inp_game_folder.value if self.inp_game_folder is not None else "")
            )
            if not candidate:
                ui.notify("Enter or browse to the Towers of Babble folder first.", type="warning")
                return
            try:
                linked_root = await asyncio.to_thread(GLOBAL_DB.load_from_game_folder, candidate)
            except (OSError, UnicodeDecodeError, json.JSONDecodeError, KeyError, TypeError, ValueError) as exc:
                ui.notify(f"Could not link game folder: {exc}", type="negative")
                return

            self.game_folder = linked_root
            self.user_data["game_folder"] = linked_root
            if GLOBAL_DB.last_synced_dictionary_words is not None:
                self.used_words = set(GLOBAL_DB.last_synced_dictionary_words)
                self.user_data["used_words"] = sorted(self.used_words)
            if self.inp_game_folder is not None:
                self.inp_game_folder.value = linked_root
            self._save_user_data("Could not save linked game folder")
            self._sync_used_filter_controls()
            self._sync_db_file_statuses()
            self._refresh_after_file_change()
            cursed_n = sum(1 for r in GLOBAL_DB._extra_records if r.is_cursed)
            synced_note = (
                f", {len(self.used_words):,} dictionary words synced"
                if GLOBAL_DB.last_synced_dictionary_words is not None
                else ""
            )
            ui.notify(
                f"Linked game folder: {len(GLOBAL_DB.units):,} units, {cursed_n:,} cursed towers, {len(GLOBAL_DB.blacklisted_words):,} blacklisted{synced_note}",
                type="positive",
                position="bottom-right",
                timeout=3500,
            )

        async def _unlink_game_folder(self) -> None:
            self.game_folder = ""
            self.user_data["game_folder"] = ""
            if self.inp_game_folder is not None:
                self.inp_game_folder.value = ""
            self._save_user_data("Could not clear linked game folder")
            await asyncio.to_thread(autoload_database, use_linked_game_folder=False)
            self._sync_db_file_statuses()
            self._refresh_after_file_change()
            ui.notify("Unlinked game folder (using local game_data folder)", type="info", position="bottom-right", timeout=2200)

        def _persist_dictionary_url(self, raw_url: str, notify_msg: str) -> None:
            normalized = normalize_dictionary_url(raw_url)
            self.dictionary_url = normalized
            self.user_data["dictionary_url"] = normalized
            if self.inp_dictionary_url is not None:
                self.inp_dictionary_url.value = normalized
            self._save_user_data("Could not save dictionary link")
            self._render_results()
            ui.notify(notify_msg, type="positive", position="bottom-right", timeout=2200)

        def _save_dictionary_url(self) -> None:
            raw = str(self.inp_dictionary_url.value or "") if self.inp_dictionary_url is not None else DEFAULT_DICTIONARY_URL
            normalized = normalize_dictionary_url(raw)
            self._persist_dictionary_url(normalized, f"Dictionary link saved: {normalized}")

        def _reset_dictionary_url(self) -> None:
            self._persist_dictionary_url(DEFAULT_DICTIONARY_URL, f"Dictionary link reset to default ({DEFAULT_DICTIONARY_URL})")

        def _refresh_after_file_change(self) -> None:
            if self.letter_upgrades:
                self._apply_letter_upgrades(refresh_search=False)
            self._refresh_dynamic_dropdowns()
            self.applied_query = self._snapshot_form()
            self._update_pending_indicator()
            self.run_applied_search(reset_pagination=True)

        def _run_upload(self, key: str, e, error_label: str, loader: Callable[[bytes], Tuple[bool, str]]) -> None:
            try:
                raw_bytes = e.content.read()
                loaded, message = loader(raw_bytes)
            except (OSError, UnicodeDecodeError, json.JSONDecodeError, KeyError, TypeError, ValueError) as exc:
                self._set_settings_file_status(key, None, False)
                e.sender.reset()
                ui.notify(f"Could not load {error_label}: {exc}", type="negative")
                return
            self._set_settings_file_status(key, len(raw_bytes), loaded)
            e.sender.reset()
            self._refresh_after_file_change()
            ui.notify(message, type="positive")

        def _handle_units_upload(self, e) -> None:
            def _load(raw: bytes) -> Tuple[bool, str]:
                data = json.loads(raw.decode("utf-8"))
                validate_units_json(data)
                count = GLOBAL_DB.load_data(data, source_label=e.name, source_size_bytes=len(raw))
                return bool(GLOBAL_DB._base_records), f"Loaded {count:,} units from {e.name}"
            self._run_upload("units", e, "units JSON", _load)

        def _handle_cursed_upload(self, e) -> None:
            def _load(raw: bytes) -> Tuple[bool, str]:
                text = raw.decode("utf-8")
                if e.name.lower().endswith(".txt"):
                    data = build_cursed_units_from_text(text)
                else:
                    data = json.loads(text)
                validate_units_json(data, require_cursed=True)
                count = GLOBAL_DB.load_extra_data(data, source_label=e.name, source_size_bytes=len(raw))
                return any(r.is_cursed for r in GLOBAL_DB._extra_records), f"Loaded {count:,} cursed words from {e.name}"
            self._run_upload("cursed", e, "cursed words", _load)

        def _handle_blacklist_upload(self, e) -> None:
            def _load(raw: bytes) -> Tuple[bool, str]:
                count = GLOBAL_DB.load_blacklist_data(raw.decode("utf-8"), source_size_bytes=len(raw))
                return GLOBAL_DB.blacklist_loaded, f"Loaded blacklist with {len(GLOBAL_DB.blacklisted_words):,} entries; {count:,} units remain"
            self._run_upload("blacklist", e, "blacklist", _load)

        def _handle_semantic_upload(self, e) -> None:
            def _load(raw: bytes) -> Tuple[bool, str]:
                data = json.loads(raw.decode("utf-8"))
                idx = GLOBAL_DB.load_semantic_data(data, source_label=e.name, source_size_bytes=len(raw))
                return idx.loaded, f"Loaded semantic data ({len(idx.host_words):,} hosts, {len(idx.pairs_by_host):,} curated entries) from {e.name}"
            self._run_upload("semantic", e, "semantic JSON", _load)

        def _handle_upgrades_upload(self, e) -> None:
            def _load(raw: bytes) -> Tuple[bool, str]:
                data = json.loads(raw.decode("utf-8"))
                cat = GLOBAL_DB.load_upgrades_data(data, source_label=e.name, source_size_bytes=len(raw))
                return cat.loaded, f"Loaded letter upgrades ({len(cat.letters)} letters, {len(cat.buff_types)} upgrade types) from {e.name}"
            self._run_upload("upgrades", e, "upgrades JSON", _load)

        def _handle_user_data_upload(self, e) -> None:
            def _load(raw: bytes) -> Tuple[bool, str]:
                data = normalize_user_data(json.loads(raw.decode("utf-8")))
                self.user_data = data
                self.favorites = set(data["favorites"])
                self.used_words = set(data.get("used_words", []))
                self.dictionary_url = data["dictionary_url"]
                if self.inp_dictionary_url is not None:
                    self.inp_dictionary_url.value = self.dictionary_url
                self.game_folder = clean_folder_path(data.get("game_folder", ""))
                if self.inp_game_folder is not None:
                    self.inp_game_folder.value = self.game_folder
                if self.game_folder:
                    try:
                        GLOBAL_DB.load_from_game_folder(self.game_folder)
                        if GLOBAL_DB.last_synced_dictionary_words is not None:
                            self.used_words = set(GLOBAL_DB.last_synced_dictionary_words)
                            self.user_data["used_words"] = sorted(self.used_words)
                        self._sync_db_file_statuses()
                    except (OSError, UnicodeDecodeError, json.JSONDecodeError, KeyError, TypeError, ValueError):
                        pass
                self.user_data_size_bytes = len(raw)
                self.user_data_loaded = True
                self._sync_used_filter_controls()
                return True, f"Loaded user data with {len(self.favorites):,} favorites and {len(self.used_words):,} used words from {e.name}"
            self._run_upload("user_data", e, "user data JSON", _load)

        # ---- Main Page Layout ----
        def build(self) -> None:
            ui.add_head_html(get_custom_css())
            self._build_settings_dialog()
            self._build_upgrades_dialog()
            self._build_quest_dialog()

            with ui.column().classes("w-full babble-shell gap-3"):
                # Header
                with ui.row().classes("w-full items-center justify-between gap-2 no-wrap babble-header"):
                    with ui.column().classes("gap-0.5 min-w-0"):
                        with ui.row().classes("items-baseline gap-x-2 gap-y-0"):
                            ui.label("TOWERS OF BABBLE").classes("text-2xl font-bold tracking-tight").style("color: #FF5604;")
                            ui.label("WORD FINDER").classes("text-xl font-bold tracking-tight").style("color: #595959;")
                        ui.label("Enter available letters, then click FIND WORDS! Made by Levi. Version 4.").classes("text-xs babble-subtitle").style("color: #595959;")

                    with ui.column().classes("items-end gap-1"):
                        ui.button(icon="settings", on_click=self.settings_dialog.open).props("flat round dense").style("width: 36px; height: 36px; color: #595959;").tooltip("Options and data files")
                        status_txt, files_loaded = self._file_load_summary()
                        self.lbl_file_status = ui.label(status_txt).classes("text-xs text-right").style(f"color: {'#2E7D32' if files_loaded else '#B71C1C'};")

                ui.separator().style("background-color: #B7B7B7; height: 2px;")

                # Controls Panel
                with ui.column().classes("w-full babble-panel gap-3"):
                    # Row 1: Available Letters + Find Words + Reset
                    with ui.column().classes("w-full gap-1"):
                        with ui.row().classes("w-full items-center gap-2 flex-wrap"):
                            ui.label("AVAILABLE LETTERS").classes("babble-field-lbl")
                            self.lbl_fav_count = ui.label("").classes("text-xs font-bold").style("color: #D93829;")
                            self.lbl_fav_count.set_visibility(False)
                            self.lbl_curse_count = ui.label("").classes("text-xs font-bold").style("color: #6E13BE;")
                            self.lbl_curse_count.set_visibility(False)
                            self.lbl_quest_counts_row = ui.row().classes("items-center gap-2")
                            self.lbl_letter_count = ui.label("0 letters (browsing all)").classes("text-xs ml-auto").style("color: #666666;")

                        with ui.element("div").classes("w-full babble-letters-row"):
                            self.inp_letters = (
                                ui.input(placeholder="Letters, e.g. ABCDEFG  (? = wildcard)", on_change=self.on_letters_change)
                                .props('outlined autocapitalize=characters autocorrect=off autocomplete=off spellcheck=false enterkeyhint=search')
                                .classes("babble-input babble-uppercase babble-letters-input")
                            )
                            self.inp_letters.on("keydown.enter", lambda _e: self.on_find_words())
                            with ui.element("div").classes("babble-letters-btns"):
                                ui.button("FIND WORDS", on_click=self.on_find_words).props("unelevated no-wrap").classes("babble-pill-blue babble-find-btn")
                                ui.button("RESET", on_click=self.on_reset).props("unelevated no-wrap").classes("babble-pill babble-pill-blue-border babble-reset-btn")

                    # Primary toggles: kinds + clever mode
                    with ui.row().classes("w-full items-center gap-1.5 babble-primary-toggles"):
                        for kind, label in (("TOWER", "TOWERS"), ("HARVESTER", "HARVESTERS"), ("MOD", "MODS")):
                            self.kind_buttons[kind] = ui.button(label, on_click=lambda _e, k=kind: self.on_toggle_kind(k)).props("unelevated dense no-caps no-wrap").classes("babble-pill px-3 h-9 text-xs")
                        self._sync_kind_filter_controls()
                        self.btn_clever_mode = ui.button("CLEVER MODE", on_click=self.on_toggle_clever_mode).props("unelevated dense no-caps no-wrap").classes("babble-pill px-3 h-9 text-xs")
                        self.btn_clever_mode.tooltip("Show word combinations that use every available letter exactly.")
                        self._sync_clever_mode_button()

                    self.lbl_pending = ui.label("").classes("text-xs font-bold").style("color: #FF5604;")
                    self.lbl_pending.set_visibility(False)

                    # Secondary controls: collapsed by default
                    self.more_options = ui.expansion("MORE OPTIONS", value=False).props("dense dense-toggle switch-toggle-side").classes("w-full babble-more")
                    with self.more_options, ui.column().classes("w-full gap-3 pt-2"):

                        # Sort, Order, Upgrades
                        with ui.row().classes("w-full items-end justify-between gap-2 flex-wrap"):
                            with ui.row().classes("items-center gap-2 flex-wrap"):
                                with ui.column().classes("gap-1"):
                                    ui.label("SORT BY").classes("babble-field-lbl")
                                    self.sel_sort = ui.select(options=SORT_MODE_OPTIONS, value=self.sort_mode, on_change=self.on_sort_mode_change).props("outlined dense options-dense").classes("babble-input w-40")
                                self._sync_sort_mode_button()

                                with ui.column().classes("gap-1"):
                                    ui.label("ORDER").classes("babble-field-lbl")
                                    self.sel_order = ui.select(options=["Descending", "Ascending"], value="Descending", on_change=self.on_order_change).props("outlined dense options-dense").classes("babble-input w-40")

                            self.btn_upgrades = ui.button("UPGRADES", on_click=self._open_upgrades_dialog).props("unelevated").classes("babble-pill-blue-dark px-4 h-10")
                            self.btn_upgrades.tooltip("Configure upgraded letters and tiers")
                            self._sync_upgrades_button()

                        # Row 3: Mode & Used/Favorites Toggles
                        with ui.row().classes("w-full items-center justify-between gap-2 flex-wrap"):
                            with ui.row().classes("items-center gap-2 flex-wrap"):
                                self.btn_group = ui.button("GROUP BY LENGTH", on_click=self.on_toggle_group).props("unelevated dense").classes("babble-pill px-3 h-9 text-xs")
                                self.btn_collapse_groups = ui.button("COLLAPSE GROUPS", on_click=self.on_toggle_all_groups).props("unelevated dense no-caps").classes("babble-pill px-3 h-9 text-xs")
                                self.btn_collapse_groups.tooltip("Collapse or expand all grouped results")
                                self.btn_collapse_groups.set_visibility(False)
                                self._sync_pill_style(self.btn_collapse_groups, False)

                                self.btn_two_letter_words = ui.button("2-LETTER WORDS", on_click=self.on_toggle_two_letter_words).props("unelevated dense no-caps").classes("babble-pill px-3 h-9 text-xs")
                                self.btn_two_letter_words.tooltip("Toggle whether 2-letter words appear in results")
                                self._sync_pill_style(self.btn_group, False)
                                self._sync_pill_style(self.btn_two_letter_words, self.show_two_letter_words)

                            with ui.row().classes("items-center gap-2 flex-wrap"):
                                self.btn_hide_used = ui.button("HIDE USED", on_click=self.on_toggle_hide_used).props("unelevated dense").classes("babble-pill px-3 h-9 text-xs")
                                self.btn_hide_used.tooltip("Filter out words you have used before")
                                self.btn_used_only = ui.button("✓ USED", on_click=self.on_toggle_used_only).props("unelevated dense").classes("babble-pill px-3 h-9 text-xs")
                                self.btn_used_only.tooltip("Show only words you have used before")
                                self._sync_used_filter_controls()

                                self.btn_favorites = ui.button("♥ FAVORITES", on_click=self.on_toggle_favorites_only).props("unelevated dense").classes("babble-pill px-4 h-9 text-xs")
                                self._sync_favorite_style(False)

                        ui.separator().style("background-color: #C8C8C8;")

                        # Row 4: Contains + In Order + Exact Amount
                        with ui.column().classes("w-full gap-1"):
                            self._field_label("CONTAINS", "contains")
                            with ui.row().classes("w-full items-center gap-2 no-wrap"):
                                self.inp_contains = ui.input(placeholder="Letters that must appear in the word…", on_change=lambda e: self._set_deferred_field("form_contains", str(e.value or ""))).props("outlined dense").classes("flex-grow babble-input babble-uppercase")
                                self.inp_contains.on("keydown.enter", lambda _e: self.on_find_words())
                                self.btn_in_order = ui.button("IN ORDER", on_click=self.on_toggle_in_order).props("unelevated dense").classes("babble-pill px-3 h-9 text-xs")
                                self.btn_exact = ui.button("EXACT AMOUNT", on_click=self.on_toggle_exact_amount).props("unelevated dense").classes("babble-pill px-3 h-9 text-xs")
                                self._sync_pill_style(self.btn_in_order, False)
                                self._sync_pill_style(self.btn_exact, False)

                        # Row 5: Starts / Ends / Length / Effect
                        with ui.element("div").classes("w-full grid grid-cols-1 sm:grid-cols-4 gap-2"):
                            with ui.column().classes("gap-1"):
                                self._field_label("STARTS", "starts")
                                self.inp_starts = ui.input(placeholder="Prefix…", on_change=lambda e: self._set_deferred_field("form_starts", str(e.value or ""))).props("outlined dense").classes("w-full babble-input babble-uppercase")
                                self.inp_starts.on("keydown.enter", lambda _e: self.on_find_words())
                            with ui.column().classes("gap-1"):
                                self._field_label("ENDS", "ends")
                                self.inp_ends = ui.input(placeholder="Suffix…", on_change=lambda e: self._set_deferred_field("form_ends", str(e.value or ""))).props("outlined dense").classes("w-full babble-input babble-uppercase")
                                self.inp_ends.on("keydown.enter", lambda _e: self.on_find_words())
                            with ui.column().classes("gap-1"):
                                ui.label("LENGTH").classes("babble-field-lbl")
                                with ui.row().classes("w-full items-center gap-1 no-wrap"):
                                    self.sel_min_len = ui.select(options=self._get_length_options(), value="ALL", on_change=lambda e: self.on_length_change("min", e)).props("outlined dense options-dense").classes("flex-1 min-w-0 babble-input")
                                    self.sel_min_len.tooltip("Minimum length")
                                    ui.label("to").classes("text-xs").style("color: #595959;")
                                    self.sel_max_len = ui.select(options=self._get_length_options(), value="ALL", on_change=lambda e: self.on_length_change("max", e)).props("outlined dense options-dense").classes("flex-1 min-w-0 babble-input")
                                    self.sel_max_len.tooltip("Maximum length")
                            with ui.column().classes("gap-1"):
                                ui.label("RESOURCE").classes("babble-field-lbl")
                                with ui.row().classes("w-full items-center gap-1 no-wrap"):
                                    for effect, label in RESOURCE_FILTER_OPTIONS.items():
                                        if not effect:
                                            continue
                                        self.resource_buttons[effect] = ui.button(label.upper(), on_click=lambda _e, ef=effect: self.on_toggle_resource(ef)).props("unelevated dense no-caps").classes("babble-pill flex-1 min-w-0 px-1 h-9 text-xs")
                                self.btn_effect_mode = ui.button("MATCH ALL", on_click=self.on_toggle_effect_mode).props("unelevated dense no-caps").classes("babble-pill px-2 h-7 text-xs self-start")
                                self.btn_effect_mode.tooltip("ALL: harvesters must gather every selected resource. ANY: at least one of them.")
                                self._sync_resource_controls()

                        # Quests Panel
                        self._build_quest_panel()

                # Results Panel
                with ui.column().classes("w-full babble-panel gap-2"):
                    with ui.row().classes("w-full items-center justify-between gap-2 pb-1"):
                        ui.label("RESULTS").classes("babble-field-lbl")
                        self.lbl_result_count = ui.label("0 words found").classes("ml-auto text-xs font-bold whitespace-nowrap").style("color: #595959;")
                    with ui.expansion("STAT FILTERS", value=False).props("dense dense-toggle switch-toggle-side").classes("w-full babble-more"):
                        self.stat_filter_container = ui.row().classes("w-full items-center gap-1 flex-wrap pt-1")
                    self._build_stat_filter_controls()
                    ui.separator().style("background-color: #C8C8C8;")
                    self.results_container = ui.column().classes("w-full gap-1.5")

            ui.on("babble_card", self.on_card_event)
            background_tasks.create(self._restore_view_state(ui.context.client), name="babble-restore-view-state")
            ui.context.client.on_delete(lambda: (self._cancel_pending_stat_filter_search(), self._cancel_pending_clever_search()))

            if not is_autoload_started() or DB_LOAD_EVENT.is_set():
                if GLOBAL_DB.last_synced_dictionary_words is not None:
                    self._sync_used_words_from_disk()
                self._sync_db_file_statuses()
                self.run_applied_search(reset_pagination=True)
            else:
                self.lbl_result_count.set_text("Loading word database...")
                with self.results_container:
                    with ui.row().classes("w-full items-center justify-center gap-2 py-10"):
                        ui.spinner(size="sm", color="#FF5604")
                        ui.label("Loading word database...").classes("text-sm font-bold").style("color: #595959;")

                async def _finish_initial_load() -> None:
                    await asyncio.to_thread(DB_LOAD_EVENT.wait)
                    if self.results_container is None or self.results_container.is_deleted or self.results_container.client.is_deleted:
                        return
                    if GLOBAL_DB.last_synced_dictionary_words is not None:
                        self._sync_used_words_from_disk()
                    self._sync_db_file_statuses()
                    self._refresh_dynamic_dropdowns()
                    self.run_applied_search(reset_pagination=True)

                background_tasks.create(_finish_initial_load(), name="babble-finish-initial-load")

    @ui.page("/")
    def index_page():
        FinderSession().build()

    return ui
