"""CSS theme and lazy embedded font loading."""

import base64
import sys
from pathlib import Path
from typing import Optional

from .storage import resolve_app_directory

_CUSTOM_CSS_BODY = """
  body { background-color: #DDDDDD !important; font-family: "Plus Jakarta Sans", "Outfit", Arial, -apple-system, BlinkMacSystemFont, "Segoe UI", sans-serif !important; color: #111111; margin: 0; }
  .babble-shell { max-width: 920px; margin: 0 auto; padding: 16px 18px 28px 18px; }
  .babble-panel { background: #F4F4F4; border: 1px solid #B7B7B7; border-radius: 10px; padding: 14px 16px; }
  .babble-pill, .babble-pill-blue, .babble-pill-blue-dark, .babble-favorite-btn { border-radius: 9999px !important; font-weight: 700 !important; letter-spacing: 0.02em; box-shadow: none !important; transition: background-color 0.14s ease, border-color 0.14s ease; }
  .babble-pill { border: 2px solid #939393 !important; background: #DCDCDC !important; color: #111111 !important; }
  .babble-pill:hover { background: #CECECE !important; }
  .babble-pill-blue-border { border: 2px solid #6BA3D1 !important; }
  .babble-pill-blue { border: 2px solid #6BA3D1 !important; background: #88C9FE !important; color: #111111 !important; }
  .babble-pill-blue:hover { background: #72BDFB !important; }
  .babble-pill-blue-dark { border: 2px solid #4A8AC2 !important; background: #5DAFF7 !important; color: #111111 !important; }
  .babble-pill-blue-dark:hover { background: #48A0F2 !important; }
  .babble-favorite-btn { border: 2px solid #FF5604 !important; background: #FF5604 !important; color: #FFFFFF !important; }
  .babble-favorite-btn:hover { background: #E64D00 !important; }
  .babble-mini-use { border-radius: 9999px !important; border: 1.5px solid #6BA3D1 !important; background: #88C9FE !important; color: #111111 !important; font-weight: 700 !important; font-size: 11px !important; min-height: 24px !important; padding: 0 11px !important; box-shadow: none !important; }
  .babble-mini-use:hover { background: #72BDFB !important; }
  .babble-input .q-field__control { background: #F4F4F4 !important; border-radius: 7px !important; }
  .babble-file-status { display: inline-flex; min-width: 108px; justify-content: center; border-radius: 5px; padding: 5px 8px; color: #FFFFFF !important; font-weight: 700; white-space: nowrap; }
  .babble-file-upload .q-uploader__subtitle, .babble-file-upload .q-uploader__list, .babble-file-upload .q-uploader .q-linear-progress { display: none !important; }
  .babble-file-upload .q-uploader__header { min-height: 42px !important; }
  .babble-file-upload.babble-file-loaded .q-uploader__header { background: #2E7D32 !important; color: #FFFFFF !important; }
  .babble-file-upload.babble-file-not-loaded .q-uploader__header { background: #B71C1C !important; color: #FFFFFF !important; }
  .babble-uppercase input { text-transform: uppercase !important; font-weight: 700 !important; letter-spacing: 0.06em; }
  .babble-group-bar { background: #F4F4F4; border: 1px solid #B0B0B0; border-radius: 7px; padding: 6px 12px; cursor: pointer; user-select: none; transition: background-color 0.12s ease; }
  .babble-group-bar:hover { background: #C9C9C9; }
  .babble-unit-box, .babble-combo-box, .babble-combo-unit { background: #F4F4F4; border: 1px solid #BDBDBD; border-radius: 8px; padding: 9px 12px; }
  .babble-unit-box, .babble-combo-box { cursor: pointer; transition: background-color 0.12s ease, border-color 0.12s ease; }
  .babble-unit-box:hover, .babble-combo-box:hover { background: #EAEAEA; }
  .babble-unit-box-open, .babble-combo-box-open { background: #F4F4F4 !important; border: 1.5px solid #8A8A8A !important; }
  .babble-unit-box-tower { border: 1px solid #FF5604 !important; }
  .babble-unit-box-mod { border: 1px solid #e858a8 !important; }
  .babble-unit-box-cursed { border: 1px solid #6e13be !important; }
  .babble-unit-box-harvester { border: 1px solid #1E7D32 !important; }
  .babble-unit-box-open.babble-unit-box-tower { border: 1.5px solid #FF5604 !important; }
  .babble-unit-box-open.babble-unit-box-mod { border: 1.5px solid #e858a8 !important; }
  .babble-unit-box-open.babble-unit-box-cursed { border: 1.5px solid #6e13be !important; }
  .babble-unit-box-open.babble-unit-box-harvester { border: 1.5px solid #1E7D32 !important; }
  .babble-pts-tile { background: #F4F4F4; border: 1px solid #B8AD7E; border-radius: 4px; padding: 1px 7px; font-size: 11px; font-weight: 700; color: #111111; line-height: 1.35; box-shadow: 0 1px 0 rgba(0,0,0,0.12); white-space: nowrap; }
  .q-btn.babble-stat-filter { border: 2px solid transparent !important; border-radius: 4px !important; box-shadow: none !important; font-size: 10px !important; font-weight: 700 !important; letter-spacing: 0.02em; min-height: 24px !important; padding: 0 6px !important; }
  .q-btn.babble-stat-filter .babble-stat-filter-count { background: #FFFFFF !important; color: #222222 !important; border-radius: 3px; font-size: 9px; font-weight: 800; line-height: 1.2; margin-right: 4px; padding: 1px 4px; }
  .q-btn.babble-stat-filter .babble-stat-filter-label { white-space: nowrap; }
  .babble-field-lbl { font-size: 11px; font-weight: 700; color: #595959; letter-spacing: 0.04em; text-transform: uppercase; }
  .babble-qflag { font-size: 10px; font-weight: 800; letter-spacing: 0.04em; border-radius: 4px; padding: 1px 6px; color: #FFFFFF; white-space: nowrap; line-height: 1.4; }
  .babble-qslot { background: #FFFFFF; border: 1px solid #D0D0D0; border-radius: 8px; padding: 8px 10px; }
  .babble-qslot-done { background: #F1F8E9; }
  .babble-reward-box { background: #FFF8E1; border: 1px solid #FFD54F; border-radius: 6px; padding: 8px; }
  .babble-boost-chip { background: #FFF8E1; border: 1px solid #FFD54F; border-radius: 999px; padding: 0 4px 0 10px; font-size: 12px; font-weight: 700; color: #7A5B00; }
  .babble-qhit { justify-content: flex-start !important; text-align: left; font-size: 12px; color: #111111 !important; border-radius: 6px; }
  .babble-qhit .q-btn__content { justify-content: flex-start; text-align: left; display: block; }
  .babble-qhit-on { background: #E3F2FD !important; }
  .babble-q-help { background: #DCDCDC !important; color: #111111 !important; min-width: 20px !important; min-height: 20px !important; font-weight: 800; }
  .babble-quest-dialog { max-width: 900px; width: 92vw; }
  .babble-quest-table { width: 100%; border-collapse: collapse; font-size: 13px; }
  .babble-quest-table th, .babble-quest-table td { border-bottom: 1px solid #E0E0E0; padding: 4px 6px; text-align: left; vertical-align: top; }
  .babble-quest-table th { font-size: 11px; color: #595959; text-transform: uppercase; }
  .babble-quest-table .num { text-align: right; white-space: nowrap; }
  .babble-quest-table .yes { color: #2E7D32; font-weight: 700; white-space: nowrap; }
  .babble-quest-table .no { color: #8A8A8A; white-space: nowrap; }
  .babble-help-icon { font-size: 15px; color: #8A8A8A; cursor: help; }
  .babble-help-icon:hover { color: #1565C0; }
  .babble-help-tip { white-space: pre-wrap; font-size: 12px; line-height: 1.45; max-width: 440px; font-family: ui-monospace, Consolas, monospace; }
  .stat-pos { color: #087007; font-weight: 700; }
  .stat-neg { color: #B83227; font-weight: 700; }
  .stat-neutral { color: #111111; font-weight: 700; }
  .babble-res-dot { width: 18px; height: 18px; border-radius: 9999px; display: inline-flex; align-items: center; justify-content: center; font-size: 10px; font-weight: 700; }
  .babble-sem-list { max-height: 168px; overflow-y: auto; background: #ECECEC; border: 1px solid #C8C8C8; border-radius: 6px; padding: 6px 8px; }
  .babble-sem-chip { display: inline-flex; align-items: center; gap: 4px; background: #F8F8F8; border: 1px solid #C6C6C6; border-radius: 9999px; padding: 1px 8px; font-size: 11px; font-weight: 700; line-height: 1.45; white-space: nowrap; }
  .babble-sem-pct { font-size: 10px; font-weight: 700; color: #5E35B1; }
  .babble-letters-row { display: flex; align-items: center; gap: 8px; }
  .babble-letters-input { flex: 1 1 auto; min-width: 0; }
  .babble-letters-input input { font-size: 20px !important; }
  .babble-letters-btns { display: flex; gap: 8px; flex: 0 0 auto; }
  .babble-find-btn, .babble-reset-btn { height: 48px; white-space: nowrap; }
  .babble-find-btn { padding: 0 20px !important; }
  .babble-reset-btn { padding: 0 14px !important; }
  .babble-more .q-item { padding: 4px 0 !important; min-height: 32px !important; }
  .babble-more .q-item__section--avatar { min-width: 0 !important; padding-right: 6px !important; }
  .babble-letters-input input::placeholder { font-size: 15px; font-weight: 500; letter-spacing: 0; text-transform: none; }
  .babble-more .q-item__label { font-size: 11px; font-weight: 700; color: #595959; letter-spacing: 0.04em; }
  .babble-card-head { display: flex; align-items: flex-start; justify-content: space-between; gap: 8px; width: 100%; }
  .babble-card-main { display: flex; flex-direction: column; gap: 4px; flex: 1 1 auto; min-width: 0; }
  .babble-card-title { display: flex; align-items: center; flex-wrap: wrap; gap: 6px; }
  .babble-card-heart { background: none; border: 0; padding: 0; min-width: 24px; min-height: 24px; font-size: 15px; line-height: 1; cursor: pointer; }
  .babble-card-used { color: #2E7D32; font-size: 14px; }
  .babble-card-preview { padding-left: 28px; line-height: 1.4; }
  .babble-unit-box-open .babble-card-preview { display: none; }
  .babble-card-right { display: flex; flex-direction: column; align-items: flex-end; gap: 4px; flex: 0 0 auto; }
  .babble-card-actions { display: flex; align-items: center; gap: 6px; padding-top: 2px; }
  .babble-card-btn { display: inline-flex; align-items: center; cursor: pointer; text-decoration: none; }
  .babble-card-value { display: flex; align-items: center; gap: 6px; }
  .babble-card-chevron { font-size: 12px; font-weight: 700; color: #595959; width: 10px; text-align: right; display: inline-block; transition: transform 0.12s ease; }
  .babble-unit-box-open .babble-card-chevron { transform: rotate(90deg); }
  .babble-card-len { font-size: 12px; font-weight: 500; color: #666666; line-height: 1; padding-right: 16px; }
  @media (max-width: 600px) {
    .babble-shell { padding: 10px 8px 24px 8px; }
    .babble-panel { padding: 10px; }
    .babble-header .text-2xl { font-size: 20px; line-height: 1.2; }
    .babble-header .text-xl { font-size: 16px; line-height: 1.2; }
    .babble-subtitle { display: none; }
    .babble-letters-row { flex-direction: column; align-items: stretch; }
    .babble-letters-input .q-field__control { height: 56px !important; }
    .babble-letters-input input { font-size: 22px !important; }
    .babble-find-btn { flex: 1 1 auto; }
    .babble-primary-toggles .q-btn { flex: 1 1 auto; min-width: 0; padding: 0 8px !important; }
    .q-btn { white-space: nowrap; }
    .babble-card-head { flex-wrap: wrap; }
    .babble-card-right { flex-direction: row; flex-wrap: wrap; align-items: center; gap: 6px 8px; width: 100%; padding-left: 28px; }
    .babble-card-value { order: 1; }
    .babble-card-len { order: 2; padding-right: 0; white-space: nowrap; }
    .babble-card-actions { order: 3; margin-left: auto; padding-top: 0; }
  }
  .babble-letter-grid { display: grid; grid-template-columns: repeat(13, minmax(0, 1fr)); gap: 6px; width: 100%; }
  @media (max-width: 720px) { .babble-letter-grid { grid-template-columns: repeat(7, minmax(0, 1fr)); } }
  .babble-letter-slot { display: flex; flex-direction: column; align-items: center; gap: 2px; }
  .babble-tier-slot { width: 46px; height: 19px; display: flex; align-items: center; justify-content: center; }
  .babble-tier-btn { width: 46px !important; height: 19px !important; min-height: 19px !important; min-width: 46px !important; padding: 0 !important; border-radius: 4px !important; font-size: 13px !important; font-weight: 800 !important; line-height: 1 !important; border: 1.5px solid #8A8A8A !important; background: #E4E4E4 !important; color: #111111 !important; box-shadow: none !important; }
  .babble-tier-btn:hover:not(:disabled) { background: #D2D2D2 !important; }
  .babble-letter-tile { width: 46px; height: 46px; position: relative; display: flex; align-items: center; justify-content: center; border-radius: 3px; background: linear-gradient(180deg, #EFE6BA 0%, #DFD39B 100%); border: 1.5px solid #B6A96E; box-shadow: inset 1px 1px 0 rgba(255,255,255,0.72), inset -1px -1px 0 rgba(0,0,0,0.14), 0 2px 3px rgba(0,0,0,0.22); cursor: pointer; user-select: none; transition: transform 0.1s ease, box-shadow 0.12s ease; }
  .babble-letter-tile:hover { transform: translateY(-1px); box-shadow: inset 1px 1px 0 rgba(255,255,255,0.8), 0 3px 5px rgba(0,0,0,0.26); }
  .babble-letter-tile-selected { outline: 2.5px solid #1565C0; outline-offset: 1px; }
  .babble-letter-char { font-size: 22px; font-weight: 800; color: #000000; line-height: 1; }
  .babble-letter-pts { position: absolute; right: 3px; bottom: 1px; font-size: 9px; font-weight: 700; color: #111111; line-height: 1; }
  .babble-upgrade-grid { display: grid; grid-template-columns: repeat(4, minmax(0, 1fr)); gap: 6px; width: 100%; max-height: 250px; overflow-y: auto; padding: 2px; }
  @media (max-width: 680px) { .babble-upgrade-grid { grid-template-columns: repeat(2, minmax(0, 1fr)); } }
  .babble-upgrade-choice { display: flex; flex-direction: column; align-items: flex-start; gap: 1px; padding: 6px 8px; border-radius: 6px; border: 1.5px solid #BDBDBD; background: #FFFFFF; cursor: pointer; user-select: none; transition: background-color 0.12s ease, border-color 0.12s ease; }
  .babble-upgrade-choice:hover { background: #EAF4FF; border-color: #6BA3D1; }
  .babble-upgrade-choice-active { background: #DCEEFF; border-color: #1565C0; }
  .babble-word-upgraded-ch { display: inline-block; border-radius: 3px; padding: 0 2px; margin: 0 0.5px; line-height: 1.15; border: 1px solid; color: #111111; }
  .babble-upg-summary-chip { display: inline-flex; align-items: center; gap: 4px; border-radius: 4px; padding: 2px 7px; font-size: 11px; font-weight: 700; color: #111111; border: 1.5px solid; cursor: pointer; user-select: none; }
  ::-webkit-scrollbar { width: 10px; height: 10px; }
  ::-webkit-scrollbar-track { background: #D2D2D2; border-radius: 5px; }
  ::-webkit-scrollbar-thumb { background: #9A9A9A; border-radius: 5px; }
  ::-webkit-scrollbar-thumb:hover { background: #7D7D7D; }
</style>
"""

_CUSTOM_CSS_CACHE: Optional[str] = None


def find_outfit_font() -> Optional[Path]:
    candidates = [resolve_app_directory() / "outfit_font.ttf"]
    if getattr(sys, "frozen", False):
        bundled = getattr(sys, "_MEIPASS", None)
        if bundled:
            candidates.append(Path(bundled) / "outfit_font.ttf")
    candidates.append(Path.cwd() / "outfit_font.ttf")
    return next((c for c in candidates if c.is_file()), None)


def build_font_css() -> str:
    parts = ['@import url("https://fonts.googleapis.com/css2?family=Plus+Jakarta+Sans:wght@700&display=swap");']
    font_path = find_outfit_font()
    if font_path is not None:
        try:
            encoded = base64.b64encode(font_path.read_bytes()).decode("ascii")
            parts.append(
                '@font-face {font-family: "Outfit"; font-style: normal; font-weight: 700; '
                f'font-display: swap; src: url("data:font/ttf;base64,{encoded}") format("truetype");}}'
            )
        except (OSError, PermissionError):
            pass
    return "\n".join(parts)


def get_custom_css() -> str:
    global _CUSTOM_CSS_CACHE
    if _CUSTOM_CSS_CACHE is None:
        _CUSTOM_CSS_CACHE = "<style>\n" + build_font_css() + _CUSTOM_CSS_BODY
    return _CUSTOM_CSS_CACHE
