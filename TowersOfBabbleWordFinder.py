# A Word Finding program made especially for the game Towers of Babble made by Everybody House Games.
# units.json was taken directly from the game files, while cursed_words.json was decompiled by AI.
# Mostly written by AI, I (Levi) simply fixed formatting, functionality and other small things.

import multiprocessing
import os
import sys
import traceback

from wordfinder.database import GLOBAL_DB, autoload_database, start_autoload_in_background
from wordfinder.native_window import (
    TITLEBAR_BG_HEX,
    find_available_server_address,
    init_native_titlebar,
    install_frozen_crash_handler,
    report_startup_error,
    unblock_bundled_dlls,
)
from wordfinder.solver import find_exact_word_combinations
from wordfinder.ui_app import build_nicegui_app


def run_server() -> None:
    from nicegui import app

    ui = build_nicegui_app()
    app.on_startup(start_autoload_in_background)
    host = os.environ.get("HOST") or "0.0.0.0"
    port = int(os.environ.get("PORT") or 8080)
    ui.run(
        title="Towers of Babble — Word Finder",
        host=host,
        port=port,
        # Phones drop the websocket while the screen is off. Keep the session alive so
        # unlocking reconnects to it instead of reloading the page and losing state.
        reconnect_timeout=3600,
        reload=False,
        native=False,
        show=False,
        show_welcome_message=False,
    )


def main() -> None:
    if "--server" in sys.argv:
        run_server()
        return
    unblock_bundled_dlls()
    from nicegui import app

    ui = build_nicegui_app()
    app.on_startup(start_autoload_in_background)
    app.native.window_args["min_size"] = (980, 860)
    app.native.window_args["background_color"] = TITLEBAR_BG_HEX
    app.native.start_args["func"] = init_native_titlebar

    host, port = find_available_server_address()
    ui.run(
        title="Towers of Babble — Word Finder",
        host=host,
        port=port,
        reload=False,
        native=True,
        window_size=(980, 860),
        show_welcome_message=False,
    )


if __name__ == "__main__":
    install_frozen_crash_handler()
    multiprocessing.freeze_support()
    try:
        main()
    except Exception:
        if getattr(sys, "frozen", False):
            report_startup_error(traceback.format_exc())
            sys.exit(1)
        raise
