//! A page for phones on the same Wi-Fi: send a link to this PC, then save the
//! finished file to the phone. Off until the user turns it on. Every request
//! needs the secret code that is part of the address.

use std::fs::File;
use std::io::{BufRead, BufReader, Read, Seek, SeekFrom, Write};
use std::net::{IpAddr, TcpListener, TcpStream, UdpSocket};
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::mpsc::{self, Receiver, Sender};
use std::sync::{Arc, Mutex};
use std::thread;
use std::time::Duration;

pub const PORT: u16 = 47620;
const MOST_HEADER: u64 = 8 * 1024;
const MOST_BODY: usize = 4 * 1024;
const MOST_CONNECTIONS: usize = 16;

/// One download asked for by a phone, as the page shows it.
#[derive(Clone, PartialEq)]
pub struct Entry {
    pub id: u64,
    pub name: String,
    pub status: String,
    /// From 0 to 100.
    pub percent: u32,
    /// The finished file. Folders cannot be sent.
    pub path: Option<PathBuf>,
}

pub struct Order {
    pub link: String,
    pub audio: bool,
}

struct Shared {
    code: String,
    entries: Mutex<Vec<Entry>>,
    orders: Sender<Order>,
    wake: Box<dyn Fn() + Send + Sync>,
    open: AtomicUsize,
    stopped: AtomicBool,
}

/// The running page. Dropping it closes the door again.
pub struct Phone {
    pub orders: Receiver<Order>,
    shared: Arc<Shared>,
    port: u16,
}

impl Phone {
    /// `wake` is called when a phone asks for something.
    pub fn start(port: u16, wake: impl Fn() + Send + Sync + 'static) -> Result<Self, String> {
        Self::listen("0.0.0.0", port, wake)
    }

    fn listen(on: &str, port: u16, wake: impl Fn() + Send + Sync + 'static) -> Result<Self, String> {
        let listener = TcpListener::bind((on, port))
            .map_err(|e| format!("Could not open the phone page:\n{e}"))?;
        let port = listener.local_addr().map_err(|e| e.to_string())?.port();
        let mut secret = [0u8; 12];
        getrandom::fill(&mut secret).map_err(|e| e.to_string())?;
        let (sender, orders) = mpsc::channel();
        let shared = Arc::new(Shared {
            code: secret.iter().map(|byte| format!("{byte:02x}")).collect(),
            entries: Mutex::new(Vec::new()),
            orders: sender,
            wake: Box::new(wake),
            open: AtomicUsize::new(0),
            stopped: AtomicBool::new(false),
        });
        let door = shared.clone();
        thread::spawn(move || {
            for stream in listener.incoming().flatten() {
                if door.stopped.load(Ordering::Relaxed) {
                    break;
                }
                // Only devices on the home network.
                if !stream.peer_addr().is_ok_and(|peer| is_local(peer.ip())) {
                    continue;
                }
                if door.open.fetch_add(1, Ordering::Relaxed) >= MOST_CONNECTIONS {
                    door.open.fetch_sub(1, Ordering::Relaxed);
                    continue;
                }
                let shared = door.clone();
                thread::spawn(move || {
                    let _ = answer(stream, &shared);
                    shared.open.fetch_sub(1, Ordering::Relaxed);
                });
            }
        });
        Ok(Self { orders, shared, port })
    }

    /// The address to open on the phone. None without a network.
    pub fn address(&self) -> Option<String> {
        // Connecting a UDP socket sends nothing; it only picks the network used.
        let socket = UdpSocket::bind("0.0.0.0:0").ok()?;
        socket.connect("8.8.8.8:80").ok()?;
        let ip = socket.local_addr().ok()?.ip();
        is_local(ip).then(|| self.address_on(ip))
    }

    fn address_on(&self, ip: IpAddr) -> String {
        format!("http://{ip}:{}/?k={}", self.port, self.shared.code)
    }

    /// Gives the page the newest state of its downloads.
    pub fn show(&self, entries: Vec<Entry>) {
        if let Ok(mut held) = self.shared.entries.lock() {
            *held = entries;
        }
    }
}

impl Drop for Phone {
    fn drop(&mut self) {
        self.shared.stopped.store(true, Ordering::Relaxed);
        // Wakes the waiting thread, so that it notices and closes the port.
        let _ = TcpStream::connect_timeout(&([127, 0, 0, 1], self.port).into(), Duration::from_secs(1));
    }
}

fn is_local(ip: IpAddr) -> bool {
    match ip {
        IpAddr::V4(ip) => ip.is_private() || ip.is_loopback() || ip.is_link_local(),
        IpAddr::V6(ip) => ip.is_loopback(),
    }
}

fn reply(stream: &mut TcpStream, status: &str, kind: &str, body: &[u8]) -> std::io::Result<()> {
    write!(
        stream,
        "HTTP/1.1 {status}\r\nContent-Type: {kind}\r\nContent-Length: {}\r\nCache-Control: no-store\r\n\
         X-Content-Type-Options: nosniff\r\nReferrer-Policy: no-referrer\r\nConnection: close\r\n\r\n",
        body.len()
    )?;
    stream.write_all(body)
}

fn plain(stream: &mut TcpStream, status: &str, message: &str) -> std::io::Result<()> {
    reply(stream, status, "text/plain; charset=utf-8", message.as_bytes())
}

fn answer(mut stream: TcpStream, shared: &Shared) -> std::io::Result<()> {
    stream.set_read_timeout(Some(Duration::from_secs(10)))?;
    stream.set_write_timeout(Some(Duration::from_secs(60)))?;
    let mut reader = BufReader::new(stream.try_clone()?);
    let mut head = (&mut reader).take(MOST_HEADER);
    let mut first = String::new();
    head.read_line(&mut first)?;
    let (mut length, mut range) = (0usize, None);
    loop {
        let mut line = String::new();
        if head.read_line(&mut line)? == 0 {
            return Ok(());
        }
        if line.trim().is_empty() {
            break;
        }
        let line = line.to_ascii_lowercase();
        if let Some(value) = line.strip_prefix("content-length:") {
            length = value.trim().parse().unwrap_or(usize::MAX);
        } else if let Some(value) = line.strip_prefix("range: bytes=") {
            let (from, to) = value.trim().split_once('-').unwrap_or(("", ""));
            range = from.parse::<u64>().ok().map(|from| (from, to.parse::<u64>().ok()));
        }
    }

    let mut words = first.split_whitespace();
    let (method, target) = (words.next().unwrap_or(""), words.next().unwrap_or(""));
    let (path, query) = target.split_once('?').unwrap_or((target, ""));
    let value = |name: &str| {
        query.split('&').find_map(|pair| pair.strip_prefix(name)?.strip_prefix('='))
    };
    if value("k") != Some(shared.code.as_str()) {
        return plain(&mut stream, "403 Forbidden", "Scan the code in Tessa Downloader again.");
    }
    match (method, path) {
        ("GET", "/") => reply(&mut stream, "200 OK", "text/html; charset=utf-8", PAGE.as_bytes()),
        ("GET", "/list") => {
            let json = list_json(&shared.entries.lock().map(|e| e.clone()).unwrap_or_default());
            reply(&mut stream, "200 OK", "application/json", json.as_bytes())
        }
        ("POST", "/add") => {
            if length > MOST_BODY {
                return plain(&mut stream, "413 Payload Too Large", "That link is too long.");
            }
            let mut body = vec![0; length];
            reader.read_exact(&mut body)?;
            match order(&String::from_utf8_lossy(&body)) {
                Some(order) => {
                    let _ = shared.orders.send(order);
                    (shared.wake)();
                    plain(&mut stream, "200 OK", "Sent to your PC.")
                }
                None => plain(&mut stream, "400 Bad Request", "That is not a web or magnet link."),
            }
        }
        ("GET", "/file") => {
            // Only a number is taken from the phone, never a path.
            let id = value("id").and_then(|id| id.parse::<u64>().ok());
            let file = shared.entries.lock().ok().and_then(|entries| {
                entries.iter().find(|entry| Some(entry.id) == id)?.path.clone()
            });
            match file {
                Some(file) => send_file(&mut stream, &file, range),
                None => plain(&mut stream, "404 Not Found", "That file is not ready."),
            }
        }
        _ => plain(&mut stream, "404 Not Found", "Nothing here."),
    }
}

/// Two lines: "video" or "audio", then the link. Files on the PC are refused.
fn order(body: &str) -> Option<Order> {
    let (kind, link) = body.split_once('\n')?;
    let link = link.trim();
    let remote = ["http://", "https://", "magnet:?"]
        .iter()
        .any(|start| link.to_ascii_lowercase().starts_with(start));
    let clean = !link.chars().any(|c| c.is_control() || c.is_whitespace());
    (remote && clean && crate::engine::is_supported(link))
        .then(|| Order { link: link.to_string(), audio: kind.trim() == "audio" })
}

fn json_text(text: &str) -> String {
    let mut out = String::from("\"");
    for c in text.chars() {
        match c {
            '"' | '\\' => {
                out.push('\\');
                out.push(c);
            }
            c if c.is_control() || c == '<' => out.push_str(&format!("\\u{:04x}", c as u32)),
            c => out.push(c),
        }
    }
    out.push('"');
    out
}

fn list_json(entries: &[Entry]) -> String {
    let rows: Vec<String> = entries
        .iter()
        .map(|entry| {
            format!(
                "{{\"id\":{},\"name\":{},\"status\":{},\"percent\":{},\"ready\":{}}}",
                entry.id,
                json_text(&entry.name),
                json_text(&entry.status),
                entry.percent,
                entry.path.is_some()
            )
        })
        .collect();
    format!("[{}]", rows.join(","))
}

fn content_type(ending: &str) -> &'static str {
    match ending.to_ascii_lowercase().as_str() {
        "mp4" | "m4v" => "video/mp4",
        "mov" => "video/quicktime",
        "webm" => "video/webm",
        "mp3" => "audio/mpeg",
        "m4a" => "audio/mp4",
        "jpg" | "jpeg" => "image/jpeg",
        "png" => "image/png",
        "gif" => "image/gif",
        "webp" => "image/webp",
        "pdf" => "application/pdf",
        _ => "application/octet-stream",
    }
}

fn send_file(
    stream: &mut TcpStream,
    path: &std::path::Path,
    range: Option<(u64, Option<u64>)>,
) -> std::io::Result<()> {
    let Ok(mut file) = File::open(path) else {
        return plain(stream, "404 Not Found", "That file has been moved or deleted.");
    };
    let size = file.metadata()?.len();
    let name = path.file_name().unwrap_or_default().to_string_lossy();
    let encoded: String = name
        .bytes()
        .map(|b| match b {
            b if b.is_ascii_alphanumeric() || b"-._".contains(&b) => (b as char).to_string(),
            b => format!("%{b:02X}"),
        })
        .collect();
    let kind = content_type(&path.extension().unwrap_or_default().to_string_lossy());
    // Phones ask for parts of a video in order to play it.
    let (status, from, to, extra) = match range {
        Some((from, to)) if from < size => {
            let to = to.unwrap_or(size - 1).min(size - 1).max(from);
            let extra = format!("Content-Range: bytes {from}-{to}/{size}\r\n");
            ("206 Partial Content", from, to + 1, extra)
        }
        _ => ("200 OK", 0, size, String::new()),
    };
    write!(
        stream,
        "HTTP/1.1 {status}\r\nContent-Type: {kind}\r\nContent-Length: {}\r\n{extra}Accept-Ranges: bytes\r\n\
         Content-Disposition: attachment; filename*=UTF-8''{encoded}\r\nX-Content-Type-Options: nosniff\r\n\
         Connection: close\r\n\r\n",
        to - from
    )?;
    file.seek(SeekFrom::Start(from))?;
    std::io::copy(&mut file.take(to - from), stream)?;
    Ok(())
}

const PAGE: &str = r##"<!doctype html>
<html lang="en">
<head>
<meta charset="utf-8">
<meta name="viewport" content="width=device-width, initial-scale=1">
<title>Tessa Downloader</title>
<style>
  body { margin: 0; padding: 20px; background: #111217; color: #e8e8ee; font: 16px system-ui, sans-serif; }
  h1 { font-size: 20px; }
  input, select, button { box-sizing: border-box; width: 100%; padding: 14px; margin-bottom: 10px;
    border-radius: 10px; border: 1px solid #34364a; background: #1c1d26; color: inherit; font: inherit; }
  button { background: #6366f1; border: 0; font-weight: 600; }
  #said { min-height: 22px; color: #9a9bb0; }
  .row { border: 1px solid #2a2c3b; border-radius: 10px; padding: 12px; margin-bottom: 10px; word-break: break-word; }
  .row small { color: #9a9bb0; }
  .row a { display: block; text-align: center; margin-top: 10px; padding: 12px; border-radius: 8px;
    background: #16a34a; color: #fff; text-decoration: none; font-weight: 600; }
</style>
</head>
<body>
<h1>Tessa Downloader</h1>
<form id="form">
  <input id="link" type="url" placeholder="Paste your link here" autocomplete="off" required>
  <select id="kind"><option value="video">Video (MP4)</option><option value="audio">Audio (MP3)</option></select>
  <button>Download</button>
</form>
<p id="said"></p>
<div id="list"></div>
<script>
  const key = new URLSearchParams(location.search).get("k");
  const said = document.getElementById("said");
  document.getElementById("form").onsubmit = async event => {
    event.preventDefault();
    const link = document.getElementById("link");
    const body = document.getElementById("kind").value + "\n" + link.value.trim();
    try {
      const answer = await fetch("/add?k=" + key, { method: "POST", body });
      said.textContent = await answer.text();
      if (answer.ok) link.value = "";
    } catch { said.textContent = "Cannot reach the PC."; }
  };
  let shown = "";
  async function refresh() {
    try {
      const text = await (await fetch("/list?k=" + key)).text();
      if (text !== shown) {
        const rows = JSON.parse(text).reverse().map(item => {
          const row = document.createElement("div");
          row.className = "row";
          const name = document.createElement("div");
          name.textContent = item.name;
          const state = document.createElement("small");
          state.textContent = item.status + (item.status === "Downloading" ? " " + item.percent + "%" : "");
          row.append(name, state);
          if (item.ready) {
            const save = document.createElement("a");
            save.href = "/file?k=" + key + "&id=" + item.id;
            save.textContent = "Save to phone";
            row.append(save);
          }
          return row;
        });
        document.getElementById("list").replaceChildren(...rows);
        shown = text;
      }
    } catch {}
    setTimeout(refresh, 2000);
  }
  refresh();
</script>
</body>
</html>
"##;

#[cfg(test)]
mod tests {
    use super::*;

    fn ask(port: u16, request: String) -> String {
        let mut stream = TcpStream::connect(("127.0.0.1", port)).unwrap();
        stream.write_all(request.as_bytes()).unwrap();
        let mut answer = Vec::new();
        stream.read_to_end(&mut answer).unwrap();
        String::from_utf8_lossy(&answer).into_owned()
    }

    fn get(port: u16, target: &str) -> String {
        ask(port, format!("GET {target} HTTP/1.1\r\n\r\n"))
    }

    fn post(port: u16, target: &str, body: &str) -> String {
        ask(port, format!("POST {target} HTTP/1.1\r\nContent-Length: {}\r\n\r\n{body}", body.len()))
    }

    #[test]
    fn only_the_secret_address_gets_in() {
        let phone = Phone::listen("127.0.0.1", 0, || {}).unwrap();
        let (port, code) = (phone.port, phone.shared.code.clone());
        assert_eq!(code.len(), 24);
        for target in ["/", "/?k=", "/?k=wrong", "/list", "/file?id=1"] {
            assert!(get(port, target).starts_with("HTTP/1.1 403"), "{target}");
        }
        assert!(post(port, "/add", "video\nhttps://youtu.be/a").starts_with("HTTP/1.1 403"));
        assert!(phone.orders.try_recv().is_err());
        assert!(get(port, &format!("/?k={code}")).contains("Paste your link here"));
    }

    #[test]
    fn takes_links_but_never_files_on_the_pc() {
        let phone = Phone::listen("127.0.0.1", 0, || {}).unwrap();
        let add = format!("/add?k={}", phone.shared.code);
        for bad in [r"C:\secret.torrent", "file:///C:/x", "not a link", "ftp://files.test/a"] {
            let answer = post(phone.port, &add, &format!("video\n{bad}"));
            assert!(answer.starts_with("HTTP/1.1 400"), "{bad}");
        }
        assert!(post(phone.port, &add, "audio\nhttps://youtu.be/a").starts_with("HTTP/1.1 200"));
        let order = phone.orders.try_recv().unwrap();
        assert!(order.audio && order.link == "https://youtu.be/a");
        assert!(phone.orders.try_recv().is_err());
    }

    #[test]
    fn lists_and_sends_finished_files() {
        let phone = Phone::listen("127.0.0.1", 0, || {}).unwrap();
        let file = std::env::temp_dir().join(format!("tessa-phone-{}.mp4", std::process::id()));
        std::fs::write(&file, "0123456789").unwrap();
        let entry = |id, path| Entry { id, name: "A \"<b>\"".into(), status: "Completed".into(), percent: 100, path };
        phone.show(vec![entry(1, Some(file.clone())), entry(2, None)]);

        let code = &phone.shared.code;
        let list = get(phone.port, &format!("/list?k={code}"));
        assert!(list.contains(r#""name":"A \"\u003cb>\"""#) && list.contains(r#""ready":true"#), "{list}");

        let whole = get(phone.port, &format!("/file?k={code}&id=1"));
        assert!(whole.contains("video/mp4") && whole.contains("attachment") && whole.ends_with("\r\n\r\n0123456789"));
        let part = ask(phone.port, format!("GET /file?k={code}&id=1 HTTP/1.1\r\nRange: bytes=2-4\r\n\r\n"));
        assert!(part.starts_with("HTTP/1.1 206") && part.ends_with("\r\n\r\n234"), "{part}");
        for missing in ["2", "3", "../x"] {
            let answer = get(phone.port, &format!("/file?k={code}&id={missing}"));
            assert!(answer.starts_with("HTTP/1.1 404"), "{missing}");
        }
        std::fs::remove_file(file).unwrap();
    }
}
