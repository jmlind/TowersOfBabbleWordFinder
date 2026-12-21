//! Build script: compresses `game_data` into the executable (feature `embed-data`)
//! and adds the program icon to Windows builds.

use std::env;
use std::fs;
use std::io::Write;
use std::path::PathBuf;

const EMBEDDED_FILES: &[&str] = &[
    "units.json",
    "cursed_words.json",
    "semantic.json",
    "upgrades.json",
    "blacklist.txt",
    "mystery_defs.json",
];

fn main() {
    let out_dir = PathBuf::from(env::var("OUT_DIR").expect("OUT_DIR"));
    let manifest_dir = PathBuf::from(env::var("CARGO_MANIFEST_DIR").expect("CARGO_MANIFEST_DIR"));
    let embed = env::var_os("CARGO_FEATURE_EMBED_DATA").is_some();

    println!("cargo:rerun-if-changed=build.rs");
    let mut table = String::from("pub static EMBEDDED: &[(&str, &[u8])] = &[\n");
    for name in EMBEDDED_FILES {
        let src = manifest_dir.join("game_data").join(name);
        println!("cargo:rerun-if-changed={}", src.display());
        if !embed || !src.is_file() {
            continue;
        }
        let raw = fs::read(&src).expect("read game_data file");
        let mut enc = flate2::write::DeflateEncoder::new(Vec::new(), flate2::Compression::best());
        enc.write_all(&raw).expect("compress");
        let packed = enc.finish().expect("compress");
        let dest = out_dir.join(format!("{name}.deflate"));
        fs::write(&dest, packed).expect("write compressed file");
        table.push_str(&format!(
            "    ({name:?}, include_bytes!(concat!(env!(\"OUT_DIR\"), \"/{name}.deflate\"))),\n"
        ));
    }
    table.push_str("];\n");
    fs::write(out_dir.join("embedded.rs"), table).expect("write embedded.rs");

    if env::var("CARGO_CFG_TARGET_OS").as_deref() == Ok("windows") {
        println!("cargo:rerun-if-changed=icon.ico");
        let mut res = winresource::WindowsResource::new();
        res.set_icon("icon.ico");
        res.set("ProductName", "Towers of Babble Word Finder");
        res.set("FileDescription", "Towers of Babble Word Finder");
        if let Err(err) = res.compile() {
            println!("cargo:warning=Could not embed the Windows icon: {err}");
        }
    }
}
