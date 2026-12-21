//! Small HTTP server: serves the page and the JSON API.

use crate::api;
use crate::app::App;
use serde_json::{json, Value};
use std::io::Read;
use std::sync::Arc;
use tiny_http::{Header, Method, Request, Response, Server};

const INDEX_HTML: &str = include_str!("web/index.html");
const APP_JS: &str = include_str!("web/app.js");
const APP_CSS: &str = include_str!("web/app.css");
const FONT: &[u8] = include_bytes!("../outfit_font.ttf");
const ICON: &[u8] = include_bytes!("../icon.ico");

/// Largest upload accepted (units.json is about 40 MB).
const MAX_BODY: u64 = 200 * 1024 * 1024;

fn header(name: &str, value: &str) -> Header {
    Header::from_bytes(name.as_bytes(), value.as_bytes()).expect("valid header")
}

fn send(req: Request, status: u16, ctype: &str, body: Vec<u8>, cache: bool) {
    let mut resp = Response::from_data(body).with_status_code(status).with_header(header("Content-Type", ctype));
    resp = resp.with_header(header("Cache-Control", if cache { "max-age=86400" } else { "no-store" }));
    let _ = req.respond(resp);
}

fn send_json(req: Request, v: &Value) {
    send(req, 200, "application/json; charset=utf-8", serde_json::to_vec(v).unwrap_or_default(), false);
}

fn split_url(url: &str) -> (&str, Vec<(String, String)>) {
    let (path, query) = url.split_once('?').unwrap_or((url, ""));
    let params = query
        .split('&')
        .filter(|s| !s.is_empty())
        .map(|kv| {
            let (k, v) = kv.split_once('=').unwrap_or((kv, ""));
            (percent_decode(k), percent_decode(v))
        })
        .collect();
    (path, params)
}

pub fn percent_decode(s: &str) -> String {
    let b = s.as_bytes();
    let mut out = Vec::with_capacity(b.len());
    let mut i = 0;
    while i < b.len() {
        match b[i] {
            b'+' => out.push(b' '),
            b'%' if i + 2 < b.len() => {
                match u8::from_str_radix(std::str::from_utf8(&b[i + 1..i + 3]).unwrap_or("zz"), 16) {
                    Ok(v) => {
                        out.push(v);
                        i += 2;
                    }
                    Err(_) => out.push(b'%'),
                }
            }
            c => out.push(c),
        }
        i += 1;
    }
    String::from_utf8_lossy(&out).into_owned()
}

fn param<'a>(params: &'a [(String, String)], key: &str) -> &'a str {
    params.iter().find(|(k, _)| k == key).map(|(_, v)| v.as_str()).unwrap_or("")
}

fn read_body(req: &mut Request) -> Result<Vec<u8>, String> {
    let mut body = Vec::new();
    req.as_reader().take(MAX_BODY + 1).read_to_end(&mut body).map_err(|e| e.to_string())?;
    if body.len() as u64 > MAX_BODY {
        return Err("File is too large.".into());
    }
    Ok(body)
}

fn body_json(req: &mut Request) -> Result<Value, String> {
    let body = read_body(req)?;
    if body.is_empty() {
        return Ok(json!({}));
    }
    serde_json::from_slice(&body).map_err(|e| e.to_string())
}

fn handle(app: &Arc<App>, mut req: Request) {
    let url = req.url().to_string();
    let (path, params) = split_url(&url);
    let method = req.method().clone();
    match (&method, path) {
        (Method::Get, "/") | (Method::Get, "/index.html") => {
            send(req, 200, "text/html; charset=utf-8", INDEX_HTML.as_bytes().to_vec(), false)
        }
        (Method::Get, "/app.js") => send(req, 200, "text/javascript; charset=utf-8", APP_JS.as_bytes().to_vec(), false),
        (Method::Get, "/app.css") => send(req, 200, "text/css; charset=utf-8", APP_CSS.as_bytes().to_vec(), false),
        (Method::Get, "/outfit.ttf") => send(req, 200, "font/ttf", FONT.to_vec(), true),
        (Method::Get, "/favicon.ico") => send(req, 200, "image/x-icon", ICON.to_vec(), true),
        (Method::Get, "/api/meta") => send_json(req, &api::meta()),
        (Method::Get, "/api/state") => send_json(req, &api::state(app)),
        (Method::Post, p) if p.starts_with("/api/") => {
            if p == "/api/upload" {
                let key = param(&params, "key").to_string();
                let name = param(&params, "name").to_string();
                let v = match read_body(&mut req) {
                    Ok(body) => api::upload(app, &key, &name, &body),
                    Err(e) => json!({"error": format!("Could not read upload: {e}")}),
                };
                return send_json(req, &v);
            }
            let body = match body_json(&mut req) {
                Ok(b) => b,
                Err(e) => return send_json(req, &json!({"error": format!("Bad request: {e}")})),
            };
            let v = match p {
                "/api/search" => match serde_json::from_value::<api::SearchRequest>(body.clone()) {
                    Ok(r) => api::search(app, &r),
                    Err(e) => json!({"error": format!("Bad search: {e}")}),
                },
                "/api/word" => {
                    let w = body.get("w").and_then(Value::as_str).unwrap_or("");
                    let user = body.get("user").cloned().map(serde_json::from_value).and_then(Result::ok).unwrap_or_default();
                    api::word_details(app, w, &user)
                }
                "/api/upgrades" => match body.get("selections").and_then(Value::as_object) {
                    Some(sel) => api::set_upgrades(app, sel),
                    None => api::set_upgrades(app, &serde_json::Map::new()),
                },
                _ => return send(req, 404, "text/plain", b"Not found".to_vec(), false),
            };
            send_json(req, &v)
        }
        _ => send(req, 404, "text/plain", b"Not found".to_vec(), false),
    }
}

/// Bind the server and serve requests on worker threads. Returns the bound port.
pub fn start(app: Arc<App>, host: &str, port: u16) -> Result<u16, String> {
    let server = Server::http((host, port)).map_err(|e| format!("Could not start server on {host}:{port}: {e}"))?;
    let bound = server.server_addr().to_ip().map(|a| a.port()).unwrap_or(port);
    let server = Arc::new(server);
    let workers = std::thread::available_parallelism().map(|n| n.get()).unwrap_or(4).clamp(4, 16);
    for _ in 0..workers {
        let server = Arc::clone(&server);
        let app = Arc::clone(&app);
        std::thread::spawn(move || {
            for req in server.incoming_requests() {
                handle(&app, req);
            }
        });
    }
    Ok(bound)
}

#[cfg(test)]
mod tests {
    use super::percent_decode;

    #[test]
    fn decode() {
        assert_eq!(percent_decode("a%20b+c"), "a b c");
        assert_eq!(percent_decode("C%3A%5CGames"), "C:\\Games");
        assert_eq!(percent_decode("100%"), "100%");
        assert_eq!(percent_decode("%e2%98%a0"), "☠");
    }
}
