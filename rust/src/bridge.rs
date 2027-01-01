//! Receives links and downloads from the browser extension, on this PC only.

use std::io::{BufRead, BufReader, Read, Write};
use std::net::{TcpListener, TcpStream};
use std::sync::mpsc::{self, Receiver, Sender};
use std::thread;
use std::time::Duration;

/// The same number is in extension/background.js.
pub const PORT: u16 = 47613;

/// Room for a download's cookies.
const LARGEST: usize = 64 * 1024;

/// A download the browser started, with what is needed to repeat it.
#[derive(Clone, Debug, PartialEq)]
pub struct Session {
    pub url: String,
    pub referer: String,
    pub agent: String,
    /// Lines of a cookies.txt file. Kept in memory, never saved with the settings or history.
    pub cookies: Vec<String>,
    /// The browser's idea of the file's name and size, to show before downloading.
    /// Empty and 0 when it does not know.
    pub name: String,
    pub size: u64,
}

impl Session {
    /// The browser's name for the file, or else the end of its address.
    pub fn file_name(&self) -> String {
        if !self.name.is_empty() {
            return self.name.clone();
        }
        let path = self.url.split(['?', '#']).next().unwrap_or("");
        let last = path.trim_end_matches('/').rsplit('/').next().unwrap_or("");
        last.to_string()
    }
}

#[derive(Debug, PartialEq)]
pub enum Request {
    /// A link to put in the link box.
    Link(String),
    /// A download to take over.
    Download(Session),
    /// The app was opened again: bring its window to the front.
    Show,
}

/// Listens for requests. `check` says whether a download can be repeated here;
/// if not, the browser keeps it. `wake` is called after a request arrives.
pub fn listen(
    port: u16,
    check: impl Fn(&Session) -> bool + Send + 'static,
    wake: impl Fn() + Send + 'static,
) -> Option<Receiver<Request>> {
    // Bound to loopback, so other computers cannot reach it.
    let listener = TcpListener::bind(("127.0.0.1", port)).ok()?;
    let (sender, receiver) = mpsc::channel();
    thread::spawn(move || {
        for stream in listener.incoming().flatten() {
            if handle(stream, &check, &sender).unwrap_or(false) {
                wake();
            }
        }
    });
    Some(receiver)
}

/// The address, the page it came from, the browser's name, then cookies and
/// "name=" and "size=" lines.
fn session(body: &str) -> Option<Session> {
    let mut lines = body.lines();
    let url = lines.next()?.trim();
    let web = url.starts_with("http://") || url.starts_with("https://");
    if !web || url.contains(char::is_whitespace) || !crate::engine::is_supported(url) {
        return None;
    }
    let referer = lines.next().unwrap_or("").trim().to_string();
    let agent = lines.next().unwrap_or("").trim().to_string();
    let mut session = Session {
        url: url.to_string(),
        referer,
        agent,
        cookies: Vec::new(),
        name: String::new(),
        size: 0,
    };
    for line in lines {
        if line.split('\t').count() == 7 {
            session.cookies.push(line.to_string());
        } else if let Some(name) = line.strip_prefix("name=") {
            session.name = name.trim().to_string();
        } else if let Some(size) = line.strip_prefix("size=") {
            session.size = size.trim().parse().unwrap_or(0);
        }
    }
    Some(session)
}

fn handle(
    mut stream: TcpStream,
    check: &dyn Fn(&Session) -> bool,
    requests: &Sender<Request>,
) -> std::io::Result<bool> {
    stream.set_read_timeout(Some(Duration::from_secs(3)))?;
    let mut reader = BufReader::new((&stream).take(LARGEST as u64 + 16 * 1024));
    let mut request = String::new();
    reader.read_line(&mut request)?;
    let mut length = 0;
    let mut from_extension = false;
    loop {
        let mut header = String::new();
        if reader.read_line(&mut header)? == 0 || header.trim().is_empty() {
            break;
        }
        let Some((key, value)) = header.split_once(':') else { continue };
        let value = value.trim();
        match key.to_ascii_lowercase().as_str() {
            // Browsers set Origin themselves; a web page cannot pretend to be an extension.
            "origin" => {
                from_extension = value.starts_with("chrome-extension://")
                    || value.starts_with("moz-extension://");
            }
            "content-length" => length = value.parse().unwrap_or(0),
            _ => {}
        }
    }
    // Read the body even when refusing: closing with unread data resets the
    // connection, and the reply would be lost.
    let mut body = vec![0; length.min(LARGEST)];
    reader.read_exact(&mut body)?;
    let mut accepted = false;
    if from_extension && (1..=LARGEST).contains(&length) {
        let text = String::from_utf8_lossy(&body);
        if request.starts_with("POST /add ") {
            let link = text.trim().to_string();
            if !link.contains(char::is_whitespace) && crate::engine::is_supported(&link) {
                accepted = requests.send(Request::Link(link)).is_ok();
            }
        } else if request.starts_with("POST /show ") {
            accepted = requests.send(Request::Show).is_ok();
        } else if request.starts_with("POST /download ")
            && let Some(session) = session(&text)
            && check(&session)
        {
            accepted = requests.send(Request::Download(session)).is_ok();
        }
    }
    let status = if accepted { "200 OK" } else { "403 Forbidden" };
    write!(stream, "HTTP/1.1 {status}\r\nContent-Length: 0\r\nConnection: close\r\n\r\n")?;
    Ok(accepted)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn post(port: u16, origin: Option<&str>, body: &str) -> String {
        send(port, "/add", origin, body)
    }

    fn send(port: u16, path: &str, origin: Option<&str>, body: &str) -> String {
        let mut stream = TcpStream::connect(("127.0.0.1", port)).unwrap();
        let origin = origin.map_or(String::new(), |o| format!("Origin: {o}\r\n"));
        write!(stream, "POST {path} HTTP/1.1\r\n{origin}Content-Length: {}\r\n\r\n{body}", body.len()).unwrap();
        let mut reply = String::new();
        let _ = stream.read_to_string(&mut reply);
        reply.lines().next().unwrap_or("").to_string()
    }

    #[test]
    fn only_the_extension_may_add_links() {
        let port = PORT + 1;
        let links = listen(port, |_| false, || {}).unwrap();
        let link = "https://youtu.be/a";
        assert!(post(port, None, link).contains("403"));
        assert!(post(port, Some("https://evil.example"), link).contains("403"));
        assert!(post(port, Some("chrome-extension://abc"), "file:///c:/x").contains("403"));
        assert!(post(port, Some("chrome-extension://abc"), link).contains("200"));
        assert_eq!(links.try_iter().collect::<Vec<_>>(), [Request::Link(link.into())]);
    }

    #[test]
    fn a_download_is_taken_only_if_it_can_be_repeated() {
        let port = PORT + 2;
        let requests = listen(port, |session| session.url.ends_with(".zip"), || {}).unwrap();
        let origin = Some("chrome-extension://abc");
        let cookie = ".site.test\tTRUE\t/\tTRUE\t0\tid\t1";
        let body = format!("https://site.test/a.zip\nhttps://site.test/\nAgent 1\n{cookie}\nbroken\nname=a b.zip\nsize=2048");
        assert!(send(port, "/download", None, &body).contains("403"));
        assert!(send(port, "/download", origin, "https://site.test/page").contains("403"));
        assert!(send(port, "/download", origin, "ftp://site.test/a.zip").contains("403"));
        assert!(send(port, "/download", origin, &body).contains("200"));
        let expected = Session {
            url: "https://site.test/a.zip".into(),
            referer: "https://site.test/".into(),
            agent: "Agent 1".into(),
            cookies: vec![cookie.into()],
            name: "a b.zip".into(),
            size: 2048,
        };
        assert_eq!(Session { name: String::new(), ..expected.clone() }.file_name(), "a.zip");
        assert_eq!(requests.try_iter().collect::<Vec<_>>(), [Request::Download(expected)]);
    }
}
