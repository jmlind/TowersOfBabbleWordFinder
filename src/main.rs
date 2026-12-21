// A word finding program made especially for the game Towers of Babble made by Everybody House Games.
// units.json was taken directly from the game files, while cursed_words.json was decompiled by AI.
#![cfg_attr(all(windows, feature = "desktop", not(debug_assertions)), windows_subsystem = "windows")]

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

fn run_server() -> Result<(), String> {
    #[cfg(windows)]
    win::attach_console();
    let host = std::env::var("HOST").ok().filter(|h| !h.is_empty()).unwrap_or_else(|| "0.0.0.0".into());
    let port = match std::env::var("PORT").ok().filter(|p| !p.is_empty()) {
        Some(p) => p.parse::<u16>().map_err(|_| format!("Invalid PORT value: {p}"))?,
        None => 8080,
    };
    let app = app::App::new(false);
    app.start_autoload();
    let port = server::start(Arc::clone(&app), &host, port)?;
    let shown = if host == "0.0.0.0" { "localhost" } else { host.as_str() };
    eprintln!("Serving {APP_TITLE} on http://{shown}:{port}/");
    loop {
        std::thread::park();
    }
}

#[cfg(feature = "desktop")]
fn run_desktop() -> Result<(), String> {
    use tao::dpi::LogicalSize;
    use tao::event::{Event, WindowEvent};
    use tao::event_loop::{ControlFlow, EventLoop};
    use tao::window::WindowBuilder;
    use wry::{NewWindowResponse, WebViewBuilder};

    let app = app::App::new(true);
    app.start_autoload();
    let port = server::start(Arc::clone(&app), "127.0.0.1", 0)?;
    let origin = format!("http://127.0.0.1:{port}");

    let event_loop = EventLoop::new();
    let window = WindowBuilder::new()
        .with_title(APP_TITLE)
        .with_inner_size(LogicalSize::new(980.0, 860.0))
        .with_min_inner_size(LogicalSize::new(980.0, 860.0))
        .with_background_color((0xDD, 0xDD, 0xDD, 0xFF))
        .with_window_icon(window_icon())
        .build(&event_loop)
        .map_err(|e| format!("Could not open window: {e}"))?;
    #[cfg(windows)]
    {
        use tao::platform::windows::WindowExtWindows;
        win::style_titlebar(window.hwnd());
    }

    let local = origin.clone();
    let builder = WebViewBuilder::new()
        .with_url(format!("{origin}/"))
        .with_background_color((0xDD, 0xDD, 0xDD, 0xFF))
        .with_new_window_req_handler(|url, _features| {
            open_external(&url);
            NewWindowResponse::Deny
        })
        .with_navigation_handler(move |url| {
            if url.starts_with(&local) || url.starts_with("about:") || url.starts_with("data:") {
                return true;
            }
            open_external(&url);
            false
        });
    #[cfg(any(target_os = "linux", target_os = "dragonfly", target_os = "freebsd", target_os = "netbsd", target_os = "openbsd"))]
    let webview = {
        use tao::platform::unix::WindowExtUnix;
        use wry::WebViewBuilderExtUnix;
        let vbox = window.default_vbox().ok_or("Could not create the window layout.")?;
        builder.build_gtk(vbox)
    };
    #[cfg(not(any(target_os = "linux", target_os = "dragonfly", target_os = "freebsd", target_os = "netbsd", target_os = "openbsd")))]
    let webview = builder.build(&window);
    let webview = webview.map_err(|e| format!("Could not start the web view: {e}"))?;

    event_loop.run(move |event, _, control_flow| {
        *control_flow = ControlFlow::Wait;
        let _keep = &webview;
        if let Event::WindowEvent { event: WindowEvent::CloseRequested, .. } = event {
            *control_flow = ControlFlow::Exit;
        }
    })
}

#[cfg(feature = "desktop")]
fn open_external(url: &str) {
    if url.starts_with("https://") || url.starts_with("http://") {
        let _ = open::that_detached(url);
    }
}

/// Window icon from the 256x256 32-bit image stored in icon.ico.
#[cfg(feature = "desktop")]
fn window_icon() -> Option<tao::window::Icon> {
    let ico: &[u8] = include_bytes!("../icon.ico");
    let rd32 = |b: &[u8], o: usize| u32::from_le_bytes([b[o], b[o + 1], b[o + 2], b[o + 3]]);
    let rd16 = |b: &[u8], o: usize| u16::from_le_bytes([b[o], b[o + 1]]);
    if ico.len() < 22 || rd16(ico, 4) == 0 {
        return None;
    }
    let offset = rd32(ico, 18) as usize;
    let dib = ico.get(offset..)?;
    if dib.len() < 40 || rd32(dib, 0) != 40 || rd16(dib, 14) != 32 {
        return None;
    }
    let w = rd32(dib, 4) as usize;
    let h = (rd32(dib, 8) / 2) as usize;
    let pixels = dib.get(40..40 + w * h * 4)?;
    let mut rgba = vec![0u8; w * h * 4];
    for y in 0..h {
        let src = &pixels[(h - 1 - y) * w * 4..(h - y) * w * 4];
        let dst = &mut rgba[y * w * 4..(y + 1) * w * 4];
        for x in 0..w {
            dst[x * 4] = src[x * 4 + 2];
            dst[x * 4 + 1] = src[x * 4 + 1];
            dst[x * 4 + 2] = src[x * 4];
            dst[x * 4 + 3] = src[x * 4 + 3];
        }
    }
    tao::window::Icon::from_rgba(rgba, w as u32, h as u32).ok()
}

#[cfg(windows)]
mod win {
    use windows_sys::Win32::Graphics::Dwm::DwmSetWindowAttribute;
    use windows_sys::Win32::System::Console::{AttachConsole, ATTACH_PARENT_PROCESS};
    use windows_sys::Win32::UI::WindowsAndMessaging::{MessageBoxW, MB_ICONERROR};

    const DWMWA_USE_IMMERSIVE_DARK_MODE: u32 = 20;
    const DWMWA_CAPTION_COLOR: u32 = 35;
    const DWMWA_TEXT_COLOR: u32 = 36;

    fn wide(s: &str) -> Vec<u16> {
        s.encode_utf16().chain(std::iter::once(0)).collect()
    }

    /// Light gray titlebar with dark text (Windows 11; ignored on older versions).
    #[allow(dead_code)]
    pub fn style_titlebar(hwnd: isize) {
        let set = |attr: u32, val: u32| unsafe {
            DwmSetWindowAttribute(hwnd as _, attr as _, &val as *const u32 as _, 4);
        };
        set(DWMWA_USE_IMMERSIVE_DARK_MODE, 0);
        set(DWMWA_CAPTION_COLOR, 0x00DD_DDDD);
        set(DWMWA_TEXT_COLOR, 0x0011_1111);
    }

    pub fn attach_console() {
        unsafe {
            AttachConsole(ATTACH_PARENT_PROCESS);
        }
    }

    pub fn error_box(title: &str, msg: &str) {
        let (t, m) = (wide(title), wide(msg));
        unsafe {
            MessageBoxW(std::ptr::null_mut(), m.as_ptr(), t.as_ptr(), MB_ICONERROR);
        }
    }
}

fn report_error(msg: &str) {
    eprintln!("{msg}");
    let log = std::env::temp_dir().join("TowersOfBabbleWordFinder_error.log");
    let _ = std::fs::write(&log, format!("{msg}\n"));
    #[cfg(windows)]
    {
        let mut text = format!("Towers of Babble Word Finder failed to start.\n\n{msg}");
        if msg.to_lowercase().contains("web view") {
            text.push_str("\n\nTip: Make sure the Microsoft Edge WebView2 Runtime is installed.");
        }
        text.push_str(&format!("\n\nDetails saved to:\n{}", log.display()));
        win::error_box("Towers of Babble Word Finder — Startup Error", &text);
    }
}

fn main() {
    let server_mode = std::env::args().any(|a| a == "--server") || !cfg!(feature = "desktop");
    let result = if server_mode {
        run_server()
    } else {
        #[cfg(feature = "desktop")]
        {
            run_desktop()
        }
        #[cfg(not(feature = "desktop"))]
        {
            run_server()
        }
    };
    if let Err(e) = result {
        report_error(&e);
        std::process::exit(1);
    }
}
