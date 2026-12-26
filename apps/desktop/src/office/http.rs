//! Minimal loopback HTTP static server for the local ONLYOFFICE editor bundle.
//! Serves only 127.0.0.1 on an ephemeral port so no document bytes leave the machine.

use std::fs;
use std::io::{BufRead, BufReader, Write};
use std::net::{TcpListener, TcpStream};
use std::path::{Path, PathBuf};

pub struct Server {
    pub port: u16,
}

fn mime(path: &Path) -> &'static str {
    match path.extension().and_then(|e| e.to_str()).unwrap_or("").to_ascii_lowercase().as_str() {
        "html" | "htm" => "text/html; charset=utf-8",
        "js" | "mjs" => "application/javascript; charset=utf-8",
        "css" => "text/css; charset=utf-8",
        "wasm" => "application/wasm",
        "json" => "application/json; charset=utf-8",
        "svg" => "image/svg+xml",
        "png" => "image/png",
        "jpg" | "jpeg" => "image/jpeg",
        "gif" => "image/gif",
        "ico" => "image/x-icon",
        "woff" => "font/woff",
        "woff2" => "font/woff2",
        "ttf" => "font/ttf",
        "otf" => "font/otf",
        "txt" => "text/plain; charset=utf-8",
        "xml" => "application/xml; charset=utf-8",
        "bin" | "dat" => "application/octet-stream",
        _ => "application/octet-stream",
    }
}

fn decode(s: &str) -> String {
    let bytes = s.as_bytes();
    let mut out = Vec::with_capacity(bytes.len());
    let mut i = 0;
    while i < bytes.len() {
        if bytes[i] == b'%' && i + 2 < bytes.len() {
            if let Ok(hex) = std::str::from_utf8(&bytes[i + 1..i + 3])
                && let Ok(v) = u8::from_str_radix(hex, 16)
            {
                out.push(v);
                i += 3;
                continue;
            }
        }
        out.push(bytes[i]);
        i += 1;
    }
    String::from_utf8_lossy(&out).into_owned()
}

fn handle(mut stream: TcpStream, root: &Path) {
    let mut line = String::new();
    let Ok(clone) = stream.try_clone() else { return };
    let mut r = BufReader::new(clone);
    if r.read_line(&mut line).is_err() { return; }
    // Drain headers.
    loop {
        let mut h = String::new();
        if r.read_line(&mut h).is_err() || h == "\r\n" || h.is_empty() { break; }
    }
    let path = line.split_whitespace().nth(1).unwrap_or("/").split('?').next().unwrap_or("/");
    let rel = decode(path).trim_start_matches('/').to_string();
    if rel == "host.html" {
        const HOST_HTML: &[u8] = include_bytes!("../../assets/office/host.html");
        let head = b"HTTP/1.1 200 OK\r\nContent-Type: text/html; charset=utf-8\r\nContent-Length: ";
        let _ = stream.write_all(head);
        let _ = stream.write_all(HOST_HTML.len().to_string().as_bytes());
        let _ = stream.write_all(b"\r\nConnection: close\r\n\r\n");
        let _ = stream.write_all(HOST_HTML);
        return;
    }
    let full = match fs::canonicalize(root.join(&rel)) {
        Ok(p) if p.starts_with(root) || p == root => p,
        _ => {
            crate::office::diag(&format!("404 {rel}"));
            let _ = stream.write_all(b"HTTP/1.1 404 Not Found\r\nContent-Length: 0\r\n\r\n");
            return;
        }
    };
    let data = if full.is_dir() {
        fs::read(full.join("index.html")).ok()
    } else if cacheable(&full) {
        cached(&full)
    } else {
        fs::read(&full).ok()
    };
    match data {
        Some(bytes) => {
            let head = format!(
                "HTTP/1.1 200 OK\r\nContent-Type: {}\r\nContent-Length: {}\r\nAccess-Control-Allow-Origin: *\r\nCache-Control: public, max-age=3600\r\nConnection: close\r\n\r\n",
                mime(&full), bytes.len()
            );
            let _ = stream.write_all(head.as_bytes());
            let _ = stream.write_all(&bytes);
        }
        None => {
            crate::office::diag(&format!("404 read {rel}"));
            let _ = stream.write_all(b"HTTP/1.1 404 Not Found\r\nContent-Length: 0\r\n\r\n");
        }
    }
}

/// The text assets a tab asks for most, kept in memory.
///
/// The editor asks for its scripts, its stylesheets and its fonts on every
/// open, and each of those was read from the disk again for every request:
/// opening a second tab read the same tens of megabytes a second time. The
/// text files are held here; the fonts and the wasm stay on the disk, where
/// the browser's own cache picks them up.
const MEM_CACHE_BUDGET: usize = 24 * 1024 * 1024;

/// Whether a file is one of the text assets worth holding in memory.
fn cacheable(path: &Path) -> bool {
    matches!(
        path.extension().and_then(|e| e.to_str()).unwrap_or("").to_ascii_lowercase().as_str(),
        "html" | "htm" | "js" | "mjs" | "css" | "json" | "svg" | "map"
    )
}

fn cached(path: &Path) -> Option<Vec<u8>> {
    static CACHE: std::sync::OnceLock<std::sync::Mutex<(std::collections::HashMap<PathBuf, Vec<u8>>, usize)>> =
        std::sync::OnceLock::new();
    let cache = CACHE.get_or_init(|| std::sync::Mutex::new((std::collections::HashMap::new(), 0)));
    let key = path.to_path_buf();
    if let Ok(map) = cache.lock() {
        if let Some(bytes) = map.0.get(&key) { return Some(bytes.clone()); }
    }
    let bytes = fs::read(path).ok()?;
    if let Ok(mut map) = cache.lock() {
        // Within the budget, and not already there under another name.
        if map.1 + bytes.len() <= MEM_CACHE_BUDGET && !map.0.contains_key(&key) {
            map.1 += bytes.len();
            map.0.insert(key, bytes.clone());
        }
    }
    Some(bytes)
}

pub fn serve(root: PathBuf) -> Option<Server> {
    let listener = TcpListener::bind("127.0.0.1:0").ok()?;
    let port = listener.local_addr().ok()?.port();
    let root = fs::canonicalize(root).ok()?;
    std::thread::Builder::new().name("office-http".into()).spawn(move || {
        for stream in listener.incoming().flatten() {
            let root = root.clone();
            let _ = std::thread::Builder::new().spawn(move || handle(stream, &root));
        }
    }).ok()?;
    Some(Server { port })
}
