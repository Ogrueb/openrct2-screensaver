//! The drawing page's small HTTP server: the page, the state, the renders, and the saves.

use std::io::{BufRead, BufReader, Read, Write};
use std::net::{TcpListener, TcpStream};
use std::path::PathBuf;
use std::sync::{Arc, Mutex};
use std::time::Duration;

use serde_json::{json, Value};

use crate::drawn::{clean_view, DrawnView};
use crate::renders::Renders;
use crate::state::PageState;
use crate::store::{as_value, Store};
use crate::text::{int_of, int_text};
use crate::{Error, Result};

/// What the handlers share.
pub struct Shared {
    pub state: Mutex<PageState>,
    pub renders: Arc<Renders>,
    pub store: Store,
    /// The page served at `/`.
    pub page: PathBuf,
}

struct Reply {
    code: u16,
    kind: &'static str,
    body: Vec<u8>,
}

const JSON: &str = "application/json";

fn json_reply(code: u16, body: &Value) -> Reply {
    Reply { code, kind: JSON, body: serde_json::to_vec(body).unwrap_or_default() }
}

fn failure(code: u16, message: impl std::fmt::Display) -> Reply {
    json_reply(code, &json!({"error": message.to_string()}))
}

fn reason(code: u16) -> &'static str {
    match code {
        200 => "OK",
        400 => "Bad Request",
        403 => "Forbidden",
        404 => "Not Found",
        501 => "Not Implemented",
        _ => "Internal Server Error",
    }
}

struct Request {
    method: String,
    target: String,
    headers: Vec<(String, String)>,
    body: Vec<u8>,
}

impl Request {
    fn header(&self, name: &str) -> Option<&str> {
        self.headers.iter().find(|(k, _)| k.eq_ignore_ascii_case(name)).map(|(_, v)| v.as_str())
    }
}

fn read_request(stream: &TcpStream) -> Option<Request> {
    let mut reader = BufReader::new(stream);
    let mut line = String::new();
    reader.read_line(&mut line).ok()?;
    let mut words = line.split_whitespace();
    let (method, target) = (words.next()?.to_owned(), words.next()?.to_owned());
    let mut headers = Vec::new();
    loop {
        let mut header = String::new();
        reader.read_line(&mut header).ok()?;
        let header = header.trim_end_matches(['\r', '\n']);
        if header.is_empty() {
            break;
        }
        let (name, value) = header.split_once(':')?;
        headers.push((name.trim().to_owned(), value.trim().to_owned()));
    }
    let length = headers
        .iter()
        .find(|(k, _)| k.eq_ignore_ascii_case("content-length"))
        .and_then(|(_, v)| v.parse::<usize>().ok())
        .unwrap_or(0)
        .min(64 << 20);
    let mut body = vec![0u8; length];
    reader.read_exact(&mut body).ok()?;
    Some(Request { method, target, headers, body })
}

fn percent_decode(text: &str) -> String {
    let bytes = text.as_bytes();
    let mut out = Vec::with_capacity(bytes.len());
    let mut i = 0;
    while i < bytes.len() {
        match bytes[i] {
            b'+' => out.push(b' '),
            b'%' if i + 2 < bytes.len() && bytes[i + 1].is_ascii_hexdigit() && bytes[i + 2].is_ascii_hexdigit() => {
                let hex = std::str::from_utf8(&bytes[i + 1..i + 3]).unwrap_or("00");
                out.push(u8::from_str_radix(hex, 16).unwrap_or(0));
                i += 2;
            }
            other => out.push(other),
        }
        i += 1;
    }
    String::from_utf8_lossy(&out).into_owned()
}

/// The first value of each query key (blank values are left out, as `parse_qs` does).
fn query_value(query: &str, key: &str) -> Option<String> {
    query
        .split('&')
        .filter_map(|pair| pair.split_once('='))
        .map(|(k, v)| (percent_decode(k), percent_decode(v)))
        .find(|(k, v)| k == key && !v.is_empty())
        .map(|(_, v)| v)
}

fn required(query: &str, key: &str) -> Result<String> {
    query_value(query, key).ok_or_else(|| Error::value(format!("'{key}'")))
}

/// A park number from the page, which Python indexes with: negative numbers count from the end.
fn park_index(count: usize, text: &str) -> Result<usize> {
    let i = int_text(text)?;
    if i < 0 || i as u64 >= count as u64 {
        return Err(Error::value(format!("no park {i}")));
    }
    Ok(i as usize)
}

fn get(shared: &Shared, target: &str) -> Reply {
    let (path, query) = match target.split('#').next().unwrap_or("").split_once('?') {
        Some((p, q)) => (p, q),
        None => (target.split('#').next().unwrap_or(""), ""),
    };
    let answer = || -> Result<Reply> {
        Ok(match path {
            "/" => match std::fs::read(&shared.page) {
                Ok(body) => Reply { code: 200, kind: "text/html; charset=utf-8", body },
                Err(e) => failure(500, e),
            },
            "/api/state" => {
                let state = shared.state.lock().unwrap_or_else(|e| e.into_inner());
                json_reply(200, &serde_json::to_value(&*state)?)
            }
            "/api/render" | "/image" => {
                let i = park_index(shared.renders.count(), &required(query, "park")?)?;
                let rotation = int_text(&required(query, "rotation")?)? & 3;
                let found = shared.renders.get(i, rotation);
                if path == "/api/render" {
                    match found {
                        Some((plan, _)) => json_reply(200, &serde_json::to_value(&plan)?),
                        None => failure(400, "the park has no content box"),
                    }
                } else {
                    match found.and_then(|(_, file)| file).map(std::fs::read) {
                        Some(Ok(body)) => Reply { code: 200, kind: "image/png", body },
                        Some(Err(e)) => return Err(e.into()),
                        None => failure(404, "render failed"),
                    }
                }
            }
            _ => failure(404, "not found"),
        })
    };
    answer().unwrap_or_else(|e| failure(400, e))
}

fn post(shared: &Shared, request: &Request) -> Reply {
    // only the page itself may write: a page on another site can't set this header without a CORS preflight,
    // which this server never answers
    if request.header("X-Draw-Views") != Some("1") {
        return failure(403, "forbidden");
    }
    let answer = || -> Result<Reply> {
        let body: Value = if request.body.is_empty() { json!({}) } else { serde_json::from_slice(&request.body)? };
        let number = int_of(body.get("park").ok_or_else(|| Error::value("'park'"))?)?;
        let mut state = shared.state.lock().unwrap_or_else(|e| e.into_inner());
        let count = state.parks.len() as i64;
        let index = if number < 0 { number + count } else { number };
        if index < 0 || index >= count {
            return Err(Error::value("list index out of range"));
        }
        let park = &mut state.parks[index as usize];
        Ok(match request.target.as_str() {
            "/api/save" => {
                let items = body.get("views").ok_or_else(|| Error::value("'views'"))?.as_array().ok_or_else(|| Error::value("'views' is not a list"))?;
                let views: Vec<DrawnView> = items.iter().map(clean_view).collect::<Result<_>>()?;
                if views.is_empty() {
                    shared.store.reset(&park.key)?;
                } else {
                    shared.store.save(&park.key, &views)?;
                }
                park.views = as_value(&views);
                park.saved = !views.is_empty();
                json_reply(200, &json!({"ok": true, "saved": !views.is_empty()}))
            }
            "/api/reset" => {
                shared.store.reset(&park.key)?;
                park.views = park.generated.clone();
                park.saved = false;
                json_reply(200, &json!({"ok": true, "views": park.views}))
            }
            _ => failure(404, "not found"),
        })
    };
    answer().unwrap_or_else(|e| failure(400, e))
}

fn handle(shared: &Shared, mut stream: TcpStream) {
    let _ = stream.set_read_timeout(Some(Duration::from_secs(10)));
    let Some(request) = read_request(&stream) else {
        return;
    };
    let reply = match request.method.as_str() {
        "GET" => get(shared, &request.target),
        "POST" => post(shared, &request),
        other => failure(501, format!("Unsupported method ({other:?})")),
    };
    let head = format!(
        "HTTP/1.1 {} {}\r\nContent-Type: {}\r\nContent-Length: {}\r\nCache-Control: no-store\r\nConnection: close\r\n\r\n",
        reply.code,
        reason(reply.code),
        reply.kind,
        reply.body.len()
    );
    let _ = stream.write_all(head.as_bytes());
    let _ = stream.write_all(&reply.body);
    let _ = stream.flush();
}

/// Serves until the process ends, one thread per connection.
pub fn serve(listener: &TcpListener, shared: &Arc<Shared>) {
    for stream in listener.incoming().flatten() {
        let shared = Arc::clone(shared);
        std::thread::spawn(move || handle(&shared, stream));
    }
}
