# Towers of Babble Word Finder
This is a word finder inspired by similar programs for Scrabble, but specifically adapted to the game Towers of Babble by Everybody House Games. As the game explains the game uses a variant of the US Scrabble Dictionary, so to match the games dictionary I extracted the words directly from the game files. The normal Towers, Mods and Harvesters are all located in a file called units.json placed inside the TowersOfBabble_Data\StreamingAssets. The cursed words were harder to find, as they are only listed in a document called cursed_words.txt without any stats. I had an AI extract the data and make a json file with the stats. Most of the program was written with AI, only fine-tuning, correction and styling was done by me.

### The program has the following features:
- Find words by available letters
- Find words starting or / and ending with specific letters
- Find words containing specific letters, in order or out of order and with specific amount
- Combine any of the above
- Sort words by stats, type, group and filter
- Save favorite words and find them easily
- Click a word to use it: it is copied, marked as used, and its letters are removed from your available letters

## Compiling
The program is a small web server written in Rust. Install Rust from https://rustup.rs, then run this in the repository folder:
```
cargo build --release
```
The program is made at `target/release/TowersOfBabbleWordFinder`. It is a single file: the word data in `game_data`, the page, the font and the icon are built into it, so you do not need to copy any other files next to it. A `game_data` folder placed next to the program is still used first, if one is there.

Leave out `embed-data` (`cargo build --release --no-default-features`) for a smaller program that reads the word data only from the `game_data` folder or the game folder.

### With Nix
The repository has a Nix flake (flakes must be enabled):
```
nix build             # builds result/bin/TowersOfBabbleWordFinder
nix run . -- --port 8080
nix develop           # shell with cargo, rustc, clippy, rustfmt and rust-analyzer
nix flake check       # builds the program and runs its tests
```

## Running
```
TowersOfBabbleWordFinder [--game-folder <path>] [--host <addr>] [--port <n>]
```
Then open `http://localhost:8080/` in a browser, or the server's address from a phone on the same network.

- `--host` / `HOST`: address to listen on (default `0.0.0.0`).
- `--port` / `PORT`: port to listen on (default `8080`).
- `--game-folder` / `GAME_FOLDER`: Towers of Babble install folder. When set, the server reads units.json, blacklist.txt, cursed towers, semantic bonuses and letter upgrades from the game, and marks words from the in-game dictionary as used. If the folder cannot be loaded, the server uses the bundled `game_data`.

Favorites, used words, quests and the dictionary link are saved in each browser (localStorage). The server keeps no user data. Files loaded from the options menu and letter upgrades apply to everyone using the server.

## Open Source
This is my first time publishing a repository publically and I am still in the process of learning. If you see anything wrong you are welcome to suggest/edit. I want this to be open source and I am very open to new features and bug fixes. The only thing is that I want it to match my design goals for the program, which are:
- Runs locally and does not connect to the internet, with the exception of an (optional) dictionary definition of words upon requesting it. (currently a button that opens a link, though I want to look into a different approach.)
- Simple to use, but not lacking in ability to do advanced searches.
- Functional code. I do not mind code being written by AI, as long as it works and does not slow the program down or make it unusable. This is not a big or important project and is just something I personally wanted while playing the game. Though if it can be beneficial to other people, great!
