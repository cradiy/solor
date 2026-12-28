use anyhow::{Context, Result};
use percent_encoding::percent_decode_str;
use solor_base::Instant;
use std::{
    fs::File,
    io::{self, Read, Write},
    net::{Ipv4Addr, TcpListener, TcpStream},
    path::{Path, PathBuf},
    sync::{
        Arc,
        atomic::{AtomicBool, AtomicUsize, Ordering},
    },
    thread,
    time::Duration,
};

const MAX_CONNECTIONS: usize = 32;
const HEADER_LIMIT: usize = 8192;
const IO_TIMEOUT: Duration = Duration::from_secs(3);
pub(crate) const DEFAULT_PORT: u16 = 8000;

pub(crate) fn serve(root: &Path, port: u16, open_browser: bool) -> Result<()> {
    let listener = bind(port).context("binding Web server")?;
    let address = listener.local_addr()?;
    let stop = Arc::new(AtomicBool::new(false));
    let stop_signal = stop.clone();
    ctrlc::set_handler(move || {
        stop_signal.store(true, Ordering::Release);
        let _ = TcpStream::connect_timeout(&address, Duration::from_millis(250));
    })
    .context("setting up Web server shutdown")?;

    let url = format!("http://{address}/");
    println!("{url}");
    io::stdout().flush()?;
    eprintln!("Serving Solor Web. Press Ctrl+C to stop.");
    if open_browser && let Err(error) = open::that_detached(&url) {
        eprintln!("Could not open the browser: {error}. Open {url} manually.");
    }

    let active = AtomicUsize::new(0);
    let stop = stop.as_ref();
    thread::scope(|scope| {
        for stream in listener.incoming() {
            if stop.load(Ordering::Acquire) {
                break;
            }
            let stream = stream.context("accepting a browser connection")?;
            if active.load(Ordering::Acquire) >= MAX_CONNECTIONS {
                continue;
            }
            active.fetch_add(1, Ordering::Relaxed);
            let permit = ConnectionPermit(&active);
            thread::Builder::new()
                .name("solor-http".into())
                .spawn_scoped(scope, move || {
                    let _permit = permit;
                    let _ = respond(stream, root, stop);
                })
                .context("starting a Web connection handler")?;
        }
        drop(listener);
        Ok(())
    })
}

fn bind(port: u16) -> io::Result<TcpListener> {
    match TcpListener::bind((Ipv4Addr::LOCALHOST, port)) {
        Err(error) if error.kind() == io::ErrorKind::AddrInUse => {
            TcpListener::bind((Ipv4Addr::LOCALHOST, 0))
        }
        result => result,
    }
}

struct ConnectionPermit<'a>(&'a AtomicUsize);

impl Drop for ConnectionPermit<'_> {
    fn drop(&mut self) {
        self.0.fetch_sub(1, Ordering::Release);
    }
}

fn respond(mut stream: TcpStream, root: &Path, stop: &AtomicBool) -> io::Result<()> {
    stream.set_write_timeout(Some(IO_TIMEOUT))?;
    let deadline = Instant::now() + IO_TIMEOUT;
    let mut bytes = [0; HEADER_LIMIT];
    let mut length = 0;
    while !stop.load(Ordering::Acquire) {
        if length == bytes.len() {
            return empty(&mut stream, "431 Request Header Fields Too Large");
        }
        let remaining = deadline.saturating_duration_since(Instant::now());
        if remaining.is_zero() {
            return Ok(());
        }
        stream.set_read_timeout(Some(remaining))?;
        let count = stream.read(&mut bytes[length..])?;
        if count == 0 {
            return Ok(());
        }
        length += count;
        let mut headers = [httparse::EMPTY_HEADER; 64];
        let mut request = httparse::Request::new(&mut headers);
        match request.parse(&bytes[..length]) {
            Ok(httparse::Status::Complete(_)) => {
                return serve_file(&mut stream, root, request.method, request.path, stop);
            }
            Ok(httparse::Status::Partial) => {}
            Err(_) => return empty(&mut stream, "400 Bad Request"),
        }
    }
    Ok(())
}

fn serve_file(
    stream: &mut TcpStream,
    root: &Path,
    method: Option<&str>,
    target: Option<&str>,
    stop: &AtomicBool,
) -> io::Result<()> {
    if !matches!(method, Some("GET" | "HEAD")) {
        return empty(stream, "405 Method Not Allowed");
    }
    let Some(relative) = target.and_then(static_path) else {
        return empty(stream, "400 Bad Request");
    };
    let path = root.join(relative);
    if !path.is_file() {
        return empty(stream, "404 Not Found");
    }
    let mut file = File::open(&path)?;
    write!(
        stream,
        "HTTP/1.1 200 OK\r\nContent-Type: {}\r\nContent-Length: {}\r\nCache-Control: no-store\r\nX-Content-Type-Options: nosniff\r\nConnection: close\r\n\r\n",
        content_type(&path),
        file.metadata()?.len()
    )?;
    if method == Some("GET") {
        let mut buffer = [0; 64 * 1024];
        while !stop.load(Ordering::Acquire) {
            let count = file.read(&mut buffer)?;
            if count == 0 {
                break;
            }
            stream.write_all(&buffer[..count])?;
        }
    }
    Ok(())
}

fn empty(stream: &mut TcpStream, status: &str) -> io::Result<()> {
    write!(
        stream,
        "HTTP/1.1 {status}\r\nContent-Length: 0\r\nConnection: close\r\n\r\n"
    )
}

fn static_path(target: &str) -> Option<PathBuf> {
    let target = target.split('?').next()?.strip_prefix('/')?;
    if target.is_empty() {
        return Some(PathBuf::from("index.html"));
    }
    let mut path = PathBuf::new();
    for part in target.split('/') {
        let component = percent_decode_str(part).decode_utf8().ok()?;
        if component.is_empty()
            || matches!(component.as_ref(), "." | "..")
            || component.contains(['/', '\\', '\0', ':'])
            || (cfg!(windows) && component.ends_with(['.', ' ']))
        {
            return None;
        }
        path.push(component.as_ref());
    }
    Some(path)
}

#[cfg(test)]
#[path = "../tests/unit/server.rs"]
mod tests;

fn content_type(path: &Path) -> &'static str {
    match path.extension().and_then(|extension| extension.to_str()) {
        Some("html") => "text/html; charset=utf-8",
        Some("js" | "mjs") => "text/javascript; charset=utf-8",
        Some("wasm") => "application/wasm",
        Some("css") => "text/css; charset=utf-8",
        Some("json") => "application/json",
        Some("svg") => "image/svg+xml",
        Some("png") => "image/png",
        Some("ico") => "image/x-icon",
        Some("jpg" | "jpeg") => "image/jpeg",
        Some("webp") => "image/webp",
        Some("woff2") => "font/woff2",
        _ => "application/octet-stream",
    }
}
