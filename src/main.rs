// A word finding program made especially for the game Towers of Babble made by Everybody House Games.
// units.json was taken directly from the game files, while cursed_words.json was decompiled by AI.

mod api;
mod app;
mod config;
mod db;
mod extractor;
mod quests;
mod search;
mod semantic;
mod server;
mod solver;
mod storage;
mod unit;
mod upgrades;

use std::sync::Arc;

pub const APP_TITLE: &str = "Towers of Babble — Word Finder";

const USAGE: &str = "Usage: towers-of-babble-word-finder [--game-folder <path>] [--host <addr>] [--port <n>]

Options:
  --game-folder <path>  Towers of Babble install folder to read game data from (env GAME_FOLDER)
  --host <addr>         Address to listen on (env HOST, default 0.0.0.0)
  --port <n>            Port to listen on (env PORT, default 8080)
  -h, --help            Show this help";

struct Options {
    host: String,
    port: u16,
    game_folder: String,
}

fn env(name: &str) -> Option<String> {
    std::env::var(name).ok().filter(|v| !v.trim().is_empty())
}

fn parse_args() -> Result<Options, String> {
    let mut host = env("HOST");
    let mut port = env("PORT");
    let mut folder = env("GAME_FOLDER");
    let mut args = std::env::args().skip(1);
    while let Some(arg) = args.next() {
        let (name, inline) = match arg.split_once('=') {
            Some((n, v)) if n.starts_with("--") => (n.to_string(), Some(v.to_string())),
            _ => (arg.clone(), None),
        };
        let mut value = || inline.clone().or_else(|| args.next()).ok_or(format!("Missing value for {name}\n\n{USAGE}"));
        match name.as_str() {
            "--game-folder" => folder = Some(value()?),
            "--host" => host = Some(value()?),
            "--port" => port = Some(value()?),
            "-h" | "--help" => {
                println!("{USAGE}");
                std::process::exit(0);
            }
            _ => return Err(format!("Unknown argument: {arg}\n\n{USAGE}")),
        }
    }
    let port = match port {
        Some(p) => p.trim().parse::<u16>().map_err(|_| format!("Invalid port: {p}"))?,
        None => 8080,
    };
    Ok(Options {
        host: host.unwrap_or_else(|| "0.0.0.0".into()),
        port,
        game_folder: extractor::clean_folder_path(&folder.unwrap_or_default()),
    })
}

fn run() -> Result<(), String> {
    let opts = parse_args()?;
    let app = app::App::new(opts.game_folder);
    app.start_autoload();
    let port = server::start(Arc::clone(&app), &opts.host, opts.port)?;
    let shown = if opts.host == "0.0.0.0" { "localhost" } else { opts.host.as_str() };
    eprintln!("Serving {APP_TITLE} on http://{shown}:{port}/");
    loop {
        std::thread::park();
    }
}

fn main() {
    if let Err(e) = run() {
        eprintln!("{e}");
        std::process::exit(1);
    }
}
