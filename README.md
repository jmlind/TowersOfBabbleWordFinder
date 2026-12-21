# Towers of Babble Word Finder
This is a word finder inspired by similar programs for Scrabble, but specifically adapted to the game Towers of Babble by Everybody House Games. As the game explains the game uses a variant of the US Scrabble Dictionary, so to match the games dictionary I extracted the words directly from the game files. The normal Towers, Mods and Harvesters are all located in a file called units.json placed inside the TowersOfBabble_Data\StreamingAssets. The cursed words were harder to find, as they are only listed in a document called cursed_words.txt without any stats. I had an AI extract the data and make a json file with the stats. Most of the program was written with AI, only fine-tuning, correction and styling was done by me.

### The program has the following features:
- Find words by available letters
- Find words starting or / and ending with specific letters
- Find words containing specific letters, in order or out of order and with specific amount
- Combine any of the above
- Sort words by stats, type, group and filter
- Save favorite words and find them easily

## Compiling
In releases you will find the exe, but if you would like to compile it yourself you are welcome to do so. The program is written in Rust. Install Rust from https://rustup.rs, then run this in the repository folder:
```
cargo build --release
```
The program is made at `target/release/TowersOfBabbleWordFinder.exe` (no `.exe` on Linux and macOS). It is a single file: the word data in `game_data`, the font and the icon are built into it, so you do not need to copy any other files next to it. A `game_data` folder placed next to the exe is still used first, if one is there.

On Windows, build with the default MSVC toolchain: it links everything into the exe. (A build for the `x86_64-pc-windows-gnu` target also needs `WebView2Loader.dll` next to the exe.) The window uses Microsoft Edge WebView2, which is part of Windows 10 and 11. On Linux, building the window needs the WebKitGTK development packages (for example `libwebkit2gtk-4.1-dev libgtk-3-dev libxdo-dev` on Debian and Ubuntu).

Build options:
- `cargo build --release --no-default-features --features embed-data` builds without the window. It always runs as a web server (see below) and needs no WebView or GTK.
- Leave out `embed-data` (`--no-default-features --features desktop`) for a smaller exe that reads the word data only from the `game_data` folder or the linked game folder.

## Web server mode
Run the program with `--server` to use it from a browser, for example from a phone on the same network:
```
TowersOfBabbleWordFinder.exe --server
```
It listens on `0.0.0.0:8080`. Set the `HOST` and `PORT` environment variables to change that.

## Open Source
This is my first time publishing a repository publically and I am still in the process of learning. If you see anything wrong you are welcome to suggest/edit. I want this to be open source and I am very open to new features and bug fixes. The only thing is that I want it to match my design goals for the program, which are:
- Runs locally and does not connect to the internet, with the exception of an (optional) dictionary definition of words upon requesting it. (currently a button that opens a link, though I want to look into a different approach.)
- Simple to use, but not lacking in ability to do advanced searches.
- Functional code. I do not mind code being written by AI, as long as it works and does not slow the program down or make it unusable. This is not a big or important project and is just something I personally wanted while playing the game. Though if it can be beneficial to other people, great!
