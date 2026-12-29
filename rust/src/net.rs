//! Web requests and file downloads: split into parts, paused and resumed.

use std::fs::{File, OpenOptions};
use std::io::{ErrorKind, Read};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{self, RecvTimeoutError, SyncSender};
use std::thread;
use std::time::{Duration, Instant};

use url::Url;

use crate::engine::{Event, time_left};

const BROWSER: &str = "Mozilla/5.0 (Windows NT 10.0; Win64; x64) TessaDownloader";
/// Most connections made for one file.
const MOST_PARTS: u32 = 16;
/// A file is not cut into pieces smaller than this.
const SMALLEST_PART: u64 = 1 << 20;
/// Failures in a row, with nothing arriving, before giving up on a part.
const MOST_FAILURES: u32 = 10;

/// Who is asking: what a download taken from the browser brings with it.
#[derive(Clone, Default)]
pub struct Identity {
    /// Lines in the form of a cookies.txt file.
    pub cookies: Vec<String>,
    pub referer: String,
    pub agent: String,
}

impl Identity {
    /// The cookies of a cookies.txt file. None if there is no file.
    pub fn from_cookie_file(file: Option<&Path>) -> Self {
        let text = file.and_then(|file| std::fs::read_to_string(file).ok()).unwrap_or_default();
        Self { cookies: text.lines().map(String::from).collect(), ..Default::default() }
    }
}

/// The Cookie header for one address: only the cookies that belong to it.
fn cookie_header(lines: &[String], url: &Url) -> String {
    let host = url.host_str().unwrap_or("").to_ascii_lowercase();
    let now = crate::history::now();
    let pairs: Vec<String> = lines
        .iter()
        .filter_map(|line| {
            let line = line.strip_prefix("#HttpOnly_").unwrap_or(line);
            if line.starts_with('#') {
                return None;
            }
            let fields: Vec<&str> = line.split('\t').collect();
            let [domain, subdomains, path, secure, expiry, name, value] = fields[..] else {
                return None;
            };
            let domain = domain.trim_start_matches('.').to_ascii_lowercase();
            let right_host = host == domain
                || (subdomains == "TRUE" && host.ends_with(&format!(".{domain}")));
            let right_path = url.path() == path
                || url.path().starts_with(&format!("{}/", path.trim_end_matches('/')));
            let secure_enough = secure != "TRUE" || url.scheme() == "https";
            let fresh = expiry.parse::<f64>().is_ok_and(|end| end == 0.0 || end > now as f64);
            (right_host && right_path && secure_enough && fresh).then(|| format!("{name}={value}"))
        })
        .collect();
    pairs.join("; ")
}

fn agent() -> &'static ureq::Agent {
    static AGENT: std::sync::OnceLock<ureq::Agent> = std::sync::OnceLock::new();
    AGENT.get_or_init(|| {
        // Trusts the same certificates as Windows does.
        let tls = ureq::tls::TlsConfig::builder()
            .root_certs(ureq::tls::RootCerts::PlatformVerifier)
            .build();
        ureq::Agent::config_builder()
            // Followed here instead, so cookies are chosen again for each address.
            .max_redirects(0)
            .max_redirects_will_error(false)
            .http_status_as_error(false)
            .timeout_connect(Some(Duration::from_secs(20)))
            .timeout_recv_response(Some(Duration::from_secs(30)))
            .tls_config(tls)
            .build()
            .into()
    })
}

pub struct Reply {
    pub status: u16,
    /// The address after redirects.
    pub url: String,
    headers: ureq::http::HeaderMap,
    pub body: Box<dyn Read + Send>,
}

impl Reply {
    pub fn header(&self, name: &str) -> &str {
        self.headers
            .get(name)
            .map(|value| std::str::from_utf8(value.as_bytes()).unwrap_or(""))
            .unwrap_or("")
    }
}

/// Asks for a web address. `range` is the first byte wanted and, if not the
/// rest of the file, the last. `limit` is the longest the whole answer may take.
pub fn get(
    url: &str,
    identity: &Identity,
    range: Option<(u64, Option<u64>)>,
    limit: Option<Duration>,
) -> Result<Reply, String> {
    let mut address = Url::parse(url).map_err(|_| "Not a web address.".to_string())?;
    for _ in 0..10 {
        // Web addresses only, also after a redirect.
        if !matches!(address.scheme(), "http" | "https") {
            return Err("Not a web address.".to_string());
        }
        let user_agent = if identity.agent.is_empty() { BROWSER } else { &identity.agent };
        let mut request = agent().get(address.as_str()).header("User-Agent", user_agent);
        let cookies = cookie_header(&identity.cookies, &address);
        if !cookies.is_empty() {
            request = request.header("Cookie", &cookies);
        }
        if !identity.referer.is_empty() {
            request = request.header("Referer", &identity.referer);
        }
        if let Some((from, to)) = range {
            let to = to.map(|to| to.to_string()).unwrap_or_default();
            request = request.header("Range", &format!("bytes={from}-{to}"));
        }
        let response = request
            .config()
            .timeout_global(limit)
            .build()
            .call()
            .map_err(|error| error.to_string())?;
        let status = response.status().as_u16();
        if matches!(status, 301 | 302 | 303 | 307 | 308)
            && let Some(next) = response.headers().get("location")
            && let Ok(next) = std::str::from_utf8(next.as_bytes())
            && let Ok(next) = address.join(next)
        {
            address = next;
            continue;
        }
        let headers = response.headers().clone();
        return Ok(Reply {
            status,
            url: address.to_string(),
            headers,
            body: Box::new(response.into_body().into_reader()),
        });
    }
    Err("Too many redirects.".to_string())
}

fn percent_decode(text: &str) -> String {
    let bytes = text.as_bytes();
    let mut out = Vec::with_capacity(bytes.len());
    let mut at = 0;
    while at < bytes.len() {
        let hex = (bytes[at] == b'%')
            .then(|| bytes.get(at + 1..at + 3))
            .flatten()
            .and_then(|pair| std::str::from_utf8(pair).ok())
            .and_then(|pair| u8::from_str_radix(pair, 16).ok());
        match hex {
            Some(byte) => {
                out.push(byte);
                at += 3;
            }
            None => {
                out.push(bytes[at]);
                at += 1;
            }
        }
    }
    String::from_utf8_lossy(&out).into_owned()
}

/// Makes a server's idea of a name safe for Windows: no folders, no devices.
fn safe_name(name: &str) -> String {
    let last = name.rsplit(['/', '\\']).next().unwrap_or("");
    let cleaned: String = last
        .chars()
        .map(|c| if c.is_control() || r#"<>:"|?*"#.contains(c) { '_' } else { c })
        .collect();
    let trimmed = cleaned.trim().trim_end_matches(['.', ' ']);
    let (stem, ending) = split_name(trimmed);
    let stem: String = stem.chars().take(120).collect();
    let ending: String = ending.chars().take(20).collect();
    let device = stem.split('.').next().unwrap_or("").trim().to_ascii_uppercase();
    let reserved = matches!(device.as_str(), "CON" | "PRN" | "AUX" | "NUL")
        || (device.len() == 4
            && (device.starts_with("COM") || device.starts_with("LPT"))
            && device.ends_with(|c: char| c.is_ascii_digit()));
    match format!("{stem}{ending}") {
        name if name.is_empty() => "download".to_string(),
        name if reserved => format!("_{name}"),
        name => name,
    }
}

/// "a.tar.gz" into "a.tar" and ".gz".
fn split_name(name: &str) -> (&str, &str) {
    match name.rfind('.') {
        Some(dot) if dot > 0 => name.split_at(dot),
        _ => (name, ""),
    }
}

/// The name a server asks for in "Content-Disposition".
fn disposition_name(header: &str) -> Option<String> {
    let parameter = |key: &str| {
        header.split(';').find_map(|part| {
            let (name, value) = part.split_once('=')?;
            name.trim().eq_ignore_ascii_case(key).then(|| value.trim().trim_matches('"'))
        })
    };
    // "filename*=UTF-8''na%C3%AFve.zip" comes first, as it can say more.
    let encoded = parameter("filename*").and_then(|value| value.split("''").nth(1));
    encoded
        .map(percent_decode)
        .or_else(|| parameter("filename").map(String::from))
        .filter(|name| !name.is_empty())
}

fn address_name(url: &str) -> String {
    let last = Url::parse(url)
        .ok()
        .and_then(|url| url.path_segments()?.rfind(|part| !part.is_empty()).map(String::from));
    percent_decode(&last.unwrap_or_default())
}

#[derive(Clone, Copy)]
struct Part {
    start: u64,
    /// One past the last byte, when the size is known.
    end: Option<u64>,
    done: u64,
}

impl Part {
    fn finished(&self) -> bool {
        self.end.is_some_and(|end| self.start + self.done >= end)
    }
}

/// The unfinished file, and the note beside it that lets it carry on.
struct Claim {
    target: PathBuf,
    data: PathBuf,
    note: PathBuf,
    file: File,
    parts: Vec<Part>,
}

fn numbered(name: &str, number: u32) -> String {
    if number < 2 {
        return name.to_string();
    }
    let (stem, ending) = split_name(name);
    format!("{stem} ({number}){ending}")
}

/// Reads a note back, if it is for this very file. Its numbers are checked.
fn read_note(text: &str, url: &str, total: Option<u64>, tag: &str) -> Option<Vec<Part>> {
    let mut lines = text.lines();
    let same = lines.next() == Some(url)
        && lines.next()?.parse::<u64>().ok() == total
        && lines.next() == Some(tag);
    let total = total.filter(|_| same)?;
    let mut parts = Vec::new();
    let mut expected = 0;
    for line in lines {
        let mut numbers = line.split(' ').map(|n| n.parse::<u64>().ok());
        let (start, end, done) = (numbers.next()??, numbers.next()??, numbers.next()??);
        if start != expected || end < start || end > total || done > end - start {
            return None;
        }
        expected = end;
        parts.push(Part { start, end: Some(end), done });
    }
    (expected == total).then_some(parts)
}

fn write_note(claim: &Claim, url: &str, total: Option<u64>, tag: &str) {
    let mut text = format!("{url}\n{}\n{tag}\n", total.unwrap_or(0));
    for part in &claim.parts {
        if let Some(end) = part.end {
            text.push_str(&format!("{} {end} {}\n", part.start, part.done));
        }
    }
    // Losing the note only means starting again.
    let _ = std::fs::write(&claim.note, text);
}

fn cut(total: Option<u64>, wanted: u32) -> Vec<Part> {
    let Some(total) = total else {
        return vec![Part { start: 0, end: None, done: 0 }];
    };
    let count = u64::from(wanted.clamp(1, MOST_PARTS)).min(total / SMALLEST_PART).max(1);
    let size = total / count;
    (0..count)
        .map(|index| {
            let end = if index + 1 == count { total } else { (index + 1) * size };
            Part { start: index * size, end: Some(end), done: 0 }
        })
        .collect()
}

/// Takes the first free name, or the unfinished file of this same address.
fn claim(
    folder: &Path,
    name: &str,
    url: &str,
    total: Option<u64>,
    tag: &str,
    fresh: Vec<Part>,
    resumable: bool,
) -> Result<Claim, String> {
    std::fs::create_dir_all(folder).map_err(|e| e.to_string())?;
    for number in 1..1000 {
        let target = folder.join(numbered(name, number));
        let data = folder.join(format!("{}.part", numbered(name, number)));
        let note = folder.join(format!("{}.part.state", numbered(name, number)));
        let earlier = std::fs::read_to_string(&note).ok();
        let ours = earlier.as_deref().is_some_and(|text| text.lines().next() == Some(url));
        let mut options = OpenOptions::new();
        options.write(true);
        let mut parts = fresh.clone();
        if ours && data.is_file() {
            let resumed = earlier
                .as_deref()
                .filter(|_| resumable)
                .and_then(|text| read_note(text, url, total, tag));
            match resumed {
                Some(resumed) => parts = resumed,
                None => {
                    options.truncate(true);
                }
            }
        } else if target.exists() || data.exists() {
            continue;
        } else {
            options.create_new(true);
        }
        match options.open(&data) {
            Ok(file) => {
                let claim = Claim { target, data, note, file, parts };
                write_note(&claim, url, total, tag);
                return Ok(claim);
            }
            Err(error) if error.kind() == ErrorKind::AlreadyExists => continue,
            Err(error) => return Err(format!("Could not create the file: {error}")),
        }
    }
    Err("Too many files of that name.".to_string())
}

enum News {
    Data(Vec<u8>),
    Done,
    /// What went wrong, and whether trying again is pointless.
    Failed(String, bool),
}

type Message = (usize, u32, News);

fn refused(status: u16) -> (String, bool) {
    let fatal = (400..500).contains(&status) && !matches!(status, 408 | 425 | 429);
    (format!("The server answered {status}."), fatal)
}

/// Sends what one connection brings. Stops when nobody is listening any more.
fn pump(mut body: Box<dyn Read + Send>, mut left: Option<u64>, chunk: usize, send: &dyn Fn(News) -> bool) {
    let mut buffer = vec![0; chunk];
    while left != Some(0) {
        let want = left.map_or(chunk, |left| left.min(chunk as u64) as usize);
        match body.read(&mut buffer[..want]) {
            Ok(0) if left.is_none() => break,
            Ok(0) => {
                send(News::Failed("The connection closed early.".into(), false));
                return;
            }
            Ok(read) => {
                left = left.map(|left| left - read as u64);
                if !send(News::Data(buffer[..read].to_vec())) {
                    return;
                }
            }
            Err(error) if error.kind() == ErrorKind::Interrupted => {}
            Err(error) => {
                send(News::Failed(error.to_string(), false));
                return;
            }
        }
    }
    send(News::Done);
}

struct Worker {
    url: String,
    identity: Identity,
    ranged: bool,
    chunk: usize,
    sender: SyncSender<Message>,
}

impl Worker {
    /// Fetches the rest of one part on a thread of its own. `open` is an answer
    /// already in hand.
    fn start(&self, index: usize, turn: u32, part: Part, open: Option<Box<dyn Read + Send>>) {
        let (url, identity, sender) = (self.url.clone(), self.identity.clone(), self.sender.clone());
        let (ranged, chunk) = (self.ranged, self.chunk);
        thread::spawn(move || {
            let send = |news| sender.send((index, turn, news)).is_ok();
            let from = part.start + part.done;
            let left = part.end.map(|end| end - from);
            if let Some(body) = open {
                return pump(body, left, chunk, &send);
            }
            let range = ranged.then(|| (from, part.end.map(|end| end - 1)));
            match get(&url, &identity, range, None) {
                Err(error) => {
                    send(News::Failed(error, false));
                }
                Ok(reply) if ranged => {
                    let right = reply.header("content-range").starts_with(&format!("bytes {from}-"));
                    if reply.status == 206 && right {
                        pump(reply.body, left, chunk, &send);
                    } else {
                        let (message, fatal) = refused(reply.status);
                        send(News::Failed(message, fatal));
                    }
                }
                Ok(reply) if reply.status == 200 => pump(reply.body, left, chunk, &send),
                Ok(reply) => {
                    let (message, fatal) = refused(reply.status);
                    send(News::Failed(message, fatal));
                }
            }
        });
    }
}

struct State {
    part: Part,
    running: bool,
    /// Which connection is current; news from an older one is ignored.
    turn: u32,
    failures: u32,
    wait: Instant,
    heard: Instant,
}

fn write_at(file: &File, mut data: &[u8], mut at: u64) -> std::io::Result<()> {
    while !data.is_empty() {
        #[cfg(windows)]
        let written = std::os::windows::fs::FileExt::seek_write(file, data, at)?;
        #[cfg(unix)]
        let written = std::os::unix::fs::FileExt::write_at(file, data, at)?;
        if written == 0 {
            return Err(ErrorKind::WriteZero.into());
        }
        data = &data[written..];
        at += written as u64;
    }
    Ok(())
}

fn rate_text(bytes: f64) -> String {
    if bytes >= 1_048_576.0 {
        format!("{:.2}MiB/s", bytes / 1_048_576.0)
    } else {
        format!("{:.0}KiB/s", bytes / 1024.0)
    }
}

pub struct Request<'a> {
    pub url: &'a str,
    pub folder: &'a Path,
    /// The name to use, if already known.
    pub name: Option<String>,
    pub identity: Identity,
    pub parts: u32,
    /// Kilobytes per second. 0 means no limit.
    pub speed_limit: u32,
}

/// Saves a file. `None` means it was stopped, and can be carried on later.
pub fn download(
    request: Request,
    cancel: &AtomicBool,
    emit: &dyn Fn(Event),
) -> Result<Option<PathBuf>, String> {
    let first = get(request.url, &request.identity, Some((0, None)), None)?;
    let (total, ranged) = match first.status {
        206 => {
            let size = first.header("content-range").rsplit('/').next().and_then(|n| n.parse().ok());
            (size, size.is_some())
        }
        200 => (first.header("content-length").parse().ok(), false),
        status => return Err(refused(status).0),
    };
    let name = safe_name(
        &request
            .name
            .clone()
            .or_else(|| disposition_name(first.header("content-disposition")))
            .unwrap_or_else(|| address_name(&first.url)),
    );
    // Tells a changed file from the one that was half downloaded.
    let tag = match first.header("etag") {
        "" => first.header("last-modified"),
        tag => tag,
    }
    .to_string();
    let wanted = if ranged { request.parts } else { 1 };
    let mut claim = claim(
        request.folder,
        &name,
        request.url,
        total,
        &tag,
        cut(total, wanted),
        ranged,
    )?;

    let limit = u64::from(request.speed_limit) * 1024;
    // Small pieces at low speeds, so the limit is kept evenly.
    let chunk = match limit {
        0 => 64 * 1024,
        limit => (limit / 64).clamp(4096, 64 * 1024) as usize,
    };
    let patience = Duration::from_secs(if limit > 0 { 600 } else { 60 });
    let (sender, news) = mpsc::sync_channel::<Message>(64);
    let worker = Worker {
        url: request.url.to_string(),
        identity: request.identity.clone(),
        ranged,
        chunk,
        sender,
    };
    let now = Instant::now();
    let mut states: Vec<State> = claim
        .parts
        .iter()
        .map(|&part| State { part, running: false, turn: 0, failures: 0, wait: now, heard: now })
        .collect();
    // Without ranges the answer in hand is the file itself: no second request.
    let mut in_hand = (!ranged).then_some(first.body);

    let mut received = 0u64;
    let (mut told, mut told_at, mut speed) = (0u64, now, 0.0f64);
    let outcome = loop {
        if states.iter().all(|state| state.part.finished()) {
            break Ok(true);
        }
        if cancel.load(Ordering::Relaxed) {
            break Ok(false);
        }
        for (index, state) in states.iter_mut().enumerate() {
            if !state.running && !state.part.finished() && Instant::now() >= state.wait {
                // Without ranges a retry can only start again from the beginning.
                if !ranged && in_hand.is_none() {
                    state.part.done = 0;
                }
                state.running = true;
                state.heard = Instant::now();
                state.turn += 1;
                worker.start(index, state.turn, state.part, in_hand.take());
            }
        }

        let mut problem = None;
        match news.recv_timeout(Duration::from_millis(100)) {
            Ok((index, turn, message)) if states[index].turn == turn => {
                let state = &mut states[index];
                state.heard = Instant::now();
                match message {
                    News::Data(data) => {
                        let at = state.part.start + state.part.done;
                        if let Err(error) = write_at(&claim.file, &data, at) {
                            break Err(format!("Could not write the file: {error}"));
                        }
                        state.part.done += data.len() as u64;
                        state.failures = 0;
                        received += data.len() as u64;
                        if limit > 0 {
                            let due = Duration::from_secs_f64(received as f64 / limit as f64);
                            if let Some(early) = due.checked_sub(now.elapsed()) {
                                thread::sleep(early.min(Duration::from_secs(1)));
                            }
                        }
                    }
                    News::Done => {
                        state.running = false;
                        // The size was not known, so the end of the answer is the end.
                        if state.part.end.is_none() {
                            state.part.end = Some(state.part.start + state.part.done);
                        }
                    }
                    News::Failed(message, fatal) => problem = Some((index, message, fatal)),
                }
            }
            Ok(_) | Err(RecvTimeoutError::Timeout) => {
                let silent = states
                    .iter()
                    .position(|state| state.running && state.heard.elapsed() > patience);
                problem = silent.map(|index| (index, "The server stopped answering.".into(), false));
            }
            Err(RecvTimeoutError::Disconnected) => break Err("The download stopped.".into()),
        }
        if let Some((index, message, fatal)) = problem {
            let state = &mut states[index];
            state.running = false;
            state.turn += 1;
            state.failures += 1;
            if fatal || state.failures > MOST_FAILURES {
                break Err(message);
            }
            state.wait = Instant::now() + Duration::from_secs(u64::from(state.failures.min(5)));
        }

        if told_at.elapsed() >= Duration::from_secs(1) {
            let seconds = told_at.elapsed().as_secs_f64();
            let latest = (received - told) as f64 / seconds;
            speed = if speed == 0.0 { latest } else { speed * 0.6 + latest * 0.4 };
            (told, told_at) = (received, Instant::now());
            claim.parts = states.iter().map(|state| state.part).collect();
            write_note(&claim, request.url, total, &tag);
            report(arrived(&claim.parts), total, speed, emit);
        }
    };

    claim.parts = states.iter().map(|state| state.part).collect();
    match outcome {
        Ok(true) => {}
        other => {
            write_note(&claim, request.url, total, &tag);
            return other.map(|_| None);
        }
    }
    report(arrived(&claim.parts), total.or(Some(received)), speed, emit);
    let Claim { mut target, data, note, file, .. } = claim;
    drop(file);
    // Never replaces a file, even one that appeared while this was arriving.
    let chosen = target.file_name().unwrap_or_default().to_string_lossy().into_owned();
    let mut number = 2;
    while target.exists() {
        target = request.folder.join(numbered(&chosen, number));
        number += 1;
    }
    std::fs::rename(&data, &target).map_err(|e| format!("Could not name the file: {e}"))?;
    let _ = std::fs::remove_file(note);
    Ok(Some(target))
}

fn arrived(parts: &[Part]) -> u64 {
    parts.iter().map(|part| part.done).sum()
}

/// Tells the app how far a download is, how fast it goes and how long is left.
pub fn report(done: u64, total: Option<u64>, speed: f64, emit: &dyn Fn(Event)) {
    let percent = total.filter(|&t| t > 0).map(|total| done as f64 * 100.0 / total as f64);
    let mut text = match percent {
        Some(percent) => format!("Downloading {percent:.1}% at {}", rate_text(speed)),
        None => format!("Downloading at {}", rate_text(speed)),
    };
    if let Some(total) = total
        && speed >= 1.0
        && done < total
    {
        text = format!("{text}, {}", time_left(((total - done) as f64 / speed) as u64));
    }
    emit(Event::Progress(percent.unwrap_or(0.0) as f32, text));
    emit(Event::Amount(done, total.unwrap_or(0)));
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;
    use std::io::{BufRead, BufReader, Write};
    use std::net::TcpListener;

    pub(crate) fn sample(size: usize) -> Vec<u8> {
        (0..size).map(|i| (i * 7 + i / 251) as u8).collect()
    }

    /// A server on this PC that hands out `data`, with or without ranges.
    pub(crate) fn serve(data: Vec<u8>, ranges: bool, pause: Duration) -> String {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let port = listener.local_addr().unwrap().port();
        thread::spawn(move || {
            for stream in listener.incoming().flatten() {
                let data = data.clone();
                thread::spawn(move || {
                    let mut reader = BufReader::new(stream.try_clone().unwrap());
                    let (mut first, mut range) = (String::new(), None);
                    reader.read_line(&mut first).unwrap();
                    loop {
                        let mut line = String::new();
                        if reader.read_line(&mut line).unwrap_or(0) == 0 || line == "\r\n" {
                            break;
                        }
                        if let Some(value) = line.to_ascii_lowercase().strip_prefix("range: bytes=") {
                            let (from, to) = value.trim().split_once('-').unwrap();
                            let to = to.parse().unwrap_or(data.len() - 1);
                            range = Some((from.parse::<usize>().unwrap(), to));
                        }
                    }
                    let mut stream = stream;
                    if first.contains("/moved") {
                        let _ = write!(stream, "HTTP/1.1 302 Found\r\nLocation: /file.bin\r\nContent-Length: 0\r\nConnection: close\r\n\r\n");
                        return;
                    }
                    if first.contains("/missing") {
                        let _ = write!(stream, "HTTP/1.1 404 Not Found\r\nContent-Length: 0\r\nConnection: close\r\n\r\n");
                        return;
                    }
                    let (status, body, extra) = match range.filter(|_| ranges) {
                        Some((from, to)) => (
                            "206 Partial Content",
                            &data[from..=to],
                            format!("Content-Range: bytes {from}-{to}/{}\r\n", data.len()),
                        ),
                        None => ("200 OK", &data[..], String::new()),
                    };
                    let _ = write!(
                        stream,
                        "HTTP/1.1 {status}\r\n{extra}Content-Length: {}\r\nContent-Type: application/zip\r\nConnection: close\r\n\r\n",
                        body.len()
                    );
                    for chunk in body.chunks(64 * 1024) {
                        if stream.write_all(chunk).is_err() {
                            return;
                        }
                        thread::sleep(pause);
                    }
                });
            }
        });
        format!("http://127.0.0.1:{port}/file.bin")
    }

    fn folder(name: &str) -> PathBuf {
        let folder = std::env::temp_dir().join(format!("tessa-net-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&folder);
        folder
    }

    fn request<'a>(url: &'a str, folder: &'a Path, parts: u32) -> Request<'a> {
        Request { url, folder, name: None, identity: Identity::default(), parts, speed_limit: 0 }
    }

    fn files(folder: &Path) -> Vec<String> {
        let mut names: Vec<String> = std::fs::read_dir(folder)
            .unwrap()
            .map(|entry| entry.unwrap().file_name().to_string_lossy().into_owned())
            .collect();
        names.sort();
        names
    }

    #[test]
    fn splits_a_file_and_never_replaces_one() {
        let data = sample(5 << 20);
        let (url, folder) = (serve(data.clone(), true, Duration::ZERO), folder("split"));
        for expected in ["file.bin", "file (2).bin"] {
            let path = download(request(&url, &folder, 4), &AtomicBool::new(false), &|_| {})
                .unwrap()
                .unwrap();
            assert_eq!(path.file_name().unwrap().to_str(), Some(expected));
            assert!(std::fs::read(path).unwrap() == data);
        }
        assert_eq!(files(&folder), ["file (2).bin", "file.bin"]);
        std::fs::remove_dir_all(folder).unwrap();
    }

    #[test]
    fn follows_redirects_and_copes_without_ranges() {
        let data = sample(3 << 20);
        let (url, folder) = (serve(data.clone(), false, Duration::ZERO), folder("plain"));
        let url = url.replace("/file.bin", "/moved");
        let path = download(request(&url, &folder, 8), &AtomicBool::new(false), &|_| {}).unwrap();
        assert!(std::fs::read(path.unwrap()).unwrap() == data);
        std::fs::remove_dir_all(folder).unwrap();
    }

    #[test]
    fn a_stopped_download_carries_on() {
        let data = sample(8 << 20);
        let url = serve(data.clone(), true, Duration::from_millis(20));
        let folder = folder("resume");
        let cancel = AtomicBool::new(false);
        thread::scope(|scope| {
            scope.spawn(|| {
                thread::sleep(Duration::from_millis(300));
                cancel.store(true, Ordering::Relaxed);
            });
            assert_eq!(download(request(&url, &folder, 4), &cancel, &|_| {}), Ok(None));
        });
        assert_eq!(files(&folder), ["file.bin.part", "file.bin.part.state"]);
        let note = std::fs::read_to_string(folder.join("file.bin.part.state")).unwrap();
        let arrived: u64 = note.lines().skip(3).map(|l| l.rsplit(' ').next().unwrap().parse::<u64>().unwrap()).sum();
        assert!(arrived > 0 && arrived < data.len() as u64, "{note}");

        let first = std::cell::Cell::new(None);
        let path = download(request(&url, &folder, 4), &AtomicBool::new(false), &|event| {
            if let Event::Amount(done, _) = event && first.get().is_none() {
                first.set(Some(done));
            }
        });
        assert!(std::fs::read(path.unwrap().unwrap()).unwrap() == data);
        assert!(first.get().unwrap() > arrived);
        assert_eq!(files(&folder), ["file.bin"]);
        std::fs::remove_dir_all(folder).unwrap();
    }

    #[test]
    fn keeps_to_the_speed_limit_and_says_why_it_failed() {
        let url = serve(sample(1 << 20), true, Duration::ZERO);
        let folder = folder("limit");
        let started = Instant::now();
        let mut slow = request(&url, &folder, 1);
        slow.speed_limit = 512;
        download(slow, &AtomicBool::new(false), &|_| {}).unwrap().unwrap();
        // 1 MB at 512 KB/s takes about two seconds.
        assert!(started.elapsed() > Duration::from_millis(1700), "{:?}", started.elapsed());

        let missing = url.replace("/file.bin", "/missing");
        let failed = download(request(&missing, &folder, 4), &AtomicBool::new(false), &|_| {});
        assert_eq!(failed, Err("The server answered 404.".to_string()));
        std::fs::remove_dir_all(folder).unwrap();
    }

    #[test]
    fn cookies_go_only_where_they_belong() {
        let lines: Vec<String> = [
            ".site.test\tTRUE\t/\tFALSE\t0\ta\t1",
            "#HttpOnly_site.test\tFALSE\t/private\tTRUE\t0\tb\t2",
            "site.test\tFALSE\t/\tFALSE\t5\told\t3",
            "other.test\tFALSE\t/\tFALSE\t0\tc\t4",
        ]
        .map(String::from)
        .to_vec();
        let header = |url: &str| cookie_header(&lines, &Url::parse(url).unwrap());
        assert_eq!(header("https://site.test/private/x"), "a=1; b=2");
        assert_eq!(header("http://site.test/private/x"), "a=1");
        assert_eq!(header("https://cdn.site.test/"), "a=1");
        assert_eq!(header("https://evilsite.test/"), "");
    }

    #[test]
    fn names_from_servers_are_made_safe() {
        assert_eq!(safe_name(r"..\..\evil.exe"), "evil.exe");
        assert_eq!(safe_name("a:b?.zip. "), "a_b_.zip");
        assert_eq!(safe_name("CON.txt"), "_CON.txt");
        assert_eq!(safe_name(".."), "download");
        assert_eq!(disposition_name("attachment; filename=\"a b.zip\""), Some("a b.zip".into()));
        let both = "attachment; filename=x.zip; filename*=UTF-8''na%C3%AFve.zip";
        assert_eq!(disposition_name(both), Some("naïve.zip".into()));
        assert_eq!(address_name("https://site.test/a/My%20File.pdf?x=1"), "My File.pdf");
    }
}
