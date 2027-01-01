//! Download logic: input checks, yt-dlp arguments and process handling.

use std::io::{BufRead, BufReader, Read};
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{self, Sender};
use std::thread;
use std::time::Duration;

use crate::bridge::Session;
use crate::net;
use crate::platform;
use crate::torrent;
use crate::web;

#[derive(Clone, Copy, PartialEq, Debug)]
pub enum Quality {
    /// The site's best streams, saved as they are: nothing is picked by codec or converted.
    Original,
    Best,
    P4320,
    P2160,
    P1440,
    P1080,
    P720,
    P480,
    P360,
}

impl Quality {
    pub const ALL: [Quality; 9] = [
        Self::Original,
        Self::Best,
        Self::P4320,
        Self::P2160,
        Self::P1440,
        Self::P1080,
        Self::P720,
        Self::P480,
        Self::P360,
    ];

    pub fn label(self) -> &'static str {
        match self {
            Self::Original => "Original",
            Self::Best => "Best available",
            Self::P4320 => "4320p (8K)",
            Self::P2160 => "2160p (4K)",
            Self::P1440 => "1440p",
            Self::P1080 => "1080p",
            Self::P720 => "720p",
            Self::P480 => "480p",
            Self::P360 => "360p",
        }
    }

    /// The label with the chosen frame rate. 60 fps is only offered from 720p up.
    pub fn label_at(self, fps: Fps) -> String {
        let has_rate = self != Self::Original && match fps {
            Fps::Original => false,
            Fps::F60 => !matches!(self, Self::P480 | Self::P360),
            Fps::F30 => true,
        };
        if has_rate {
            format!("{} · {}", self.label(), fps.label())
        } else {
            self.label().to_string()
        }
    }

    /// The quality list: 60 and 30 fps from 720p up, then the lower ones,
    /// which leave the frame rate as it is (`None`).
    pub fn choices() -> Vec<(Quality, Option<Fps>)> {
        Self::ALL
            .into_iter()
            .flat_map(|quality| match quality {
                Self::Original | Self::P480 | Self::P360 => vec![(quality, None)],
                _ => vec![(quality, Some(Fps::F60)), (quality, Some(Fps::F30))],
            })
            .collect()
    }

    /// The yt-dlp sort key that caps the resolution.
    fn sort_key(self) -> &'static str {
        match self {
            Self::Original | Self::Best => "res",
            Self::P4320 => "res:4320",
            Self::P2160 => "res:2160",
            Self::P1440 => "res:1440",
            Self::P1080 => "res:1080",
            Self::P720 => "res:720",
            Self::P480 => "res:480",
            Self::P360 => "res:360",
        }
    }
}

#[derive(Clone, Copy, PartialEq, Debug)]
pub enum Format {
    Mp4,
    Mkv,
    Webm,
    Mov,
    Avi,
    Mp3,
    M4a,
    Opus,
    Flac,
    Wav,
}

impl Format {
    pub const ALL: [Format; 10] = [
        Self::Mp4,
        Self::Mkv,
        Self::Webm,
        Self::Mov,
        Self::Avi,
        Self::Mp3,
        Self::M4a,
        Self::Opus,
        Self::Flac,
        Self::Wav,
    ];

    pub fn extension(self) -> &'static str {
        match self {
            Self::Mp4 => "mp4",
            Self::Mkv => "mkv",
            Self::Webm => "webm",
            Self::Mov => "mov",
            Self::Avi => "avi",
            Self::Mp3 => "mp3",
            Self::M4a => "m4a",
            Self::Opus => "opus",
            Self::Flac => "flac",
            Self::Wav => "wav",
        }
    }

    pub fn is_audio(self) -> bool {
        matches!(
            self,
            Self::Mp3 | Self::M4a | Self::Opus | Self::Flac | Self::Wav
        )
    }

}

#[derive(Clone, Copy, PartialEq, Debug)]
pub enum Fps {
    Original,
    F60,
    F30,
}

impl Fps {
    pub const ALL: [Fps; 3] = [Self::Original, Self::F60, Self::F30];

    pub fn label(self) -> &'static str {
        match self {
            Self::Original => "Original fps",
            Self::F60 => "60 fps",
            Self::F30 => "30 fps",
        }
    }
}

/// Start and end of a clip in seconds. `end == None` means "to the end".
#[derive(Clone, Copy, PartialEq, Debug)]
pub struct Clip {
    pub start: f64,
    pub end: Option<f64>,
}

#[derive(Clone)]
pub struct Settings {
    pub folder: PathBuf,
    pub quality: Quality,
    pub format: Format,
    pub fps: Fps,
    pub playlist: bool,
    /// "None", "cookies.txt file" or a browser name.
    pub login: String,
    pub cookie_file: PathBuf,
    pub clip: Option<Clip>,
    /// How many connections each file is split over. 1 means no splitting.
    pub parts: u32,
    pub extras: Extras,
}

/// Optional features chosen on the Settings page.
#[derive(Clone, Copy, Default, PartialEq, Debug)]
pub struct Extras {
    /// Kilobytes per second. 0 means no limit.
    pub speed_limit: u32,
    pub subtitles: bool,
    pub chapters: bool,
    pub skip_sponsors: bool,
    /// Kilobits per second for converted audio. 0 means the usual 192.
    pub audio_kbps: u32,
}

/// In place of a bitrate: the site's own audio, saved without converting.
pub const ORIGINAL_AUDIO: u32 = 1;

pub enum Event {
    /// Only the tests read these.
    #[allow(dead_code)]
    Log(String),
    Progress(f32, String),
    /// Bytes that have arrived, and the whole size (0 if not known).
    Amount(u64, u64),
    /// A finished file.
    File(PathBuf),
    /// Files a web page offers, for the user to pick from.
    Found(Vec<String>),
    Done(String),
}

/// Any web or FTP address with a host name, or a magnet link.
pub fn is_supported(url: &str) -> bool {
    if is_magnet(url) {
        return true;
    }
    url::Url::parse(url)
        .is_ok_and(|url| matches!(url.scheme(), "http" | "https" | "ftp") && url.host().is_some())
}

/// A BitTorrent "magnet:" link.
pub fn is_magnet(url: &str) -> bool {
    url.starts_with("magnet:?") && url.contains("xt=urn:bt")
}

/// A magnet link, or the address or path of a .torrent file.
pub fn is_torrent(url: &str) -> bool {
    let address = url.split(['?', '#']).next().unwrap_or("");
    is_magnet(url) || address.to_ascii_lowercase().ends_with(".torrent")
}

/// A .torrent file on this PC.
pub fn is_local_torrent(url: &str) -> bool {
    let path = Path::new(url);
    path.is_absolute() && path.is_file() && is_torrent(url)
}

/// Whether the app can do something with what is in the link box.
pub fn can_download(url: &str) -> bool {
    is_supported(url) || is_local_torrent(url)
}

/// Instagram stories and highlights, which only logged-in users can see.
pub fn is_story(url: &str) -> bool {
    url.contains("instagram.com/stories/")
}

/// Whether a file's name ends like a video's or a picture's.
pub fn is_media_name(name: &str) -> bool {
    name.rsplit_once('.').is_some_and(|(_, ending)| {
        ["mp4", "mkv", "webm", "mov", "avi", "m4v", "flv", "jpg", "jpeg", "png", "gif", "webp", "bmp", "avif"]
            .iter()
            .any(|known| ending.eq_ignore_ascii_case(known))
    })
}

/// Whether the address itself ends like a picture's.
pub fn has_picture_name(url: &str) -> bool {
    url::Url::parse(url).is_ok_and(|url| {
        url.path().rsplit_once('.').is_some_and(|(_, ending)| {
            ["jpg", "jpeg", "png", "gif", "webp", "bmp", "avif"]
                .iter()
                .any(|known| ending.eq_ignore_ascii_case(known))
        })
    })
}

/// The picture addresses of a post with no video at all. yt-dlp prints
/// "ID=<video format or NA> <picture address>" for each item.
fn photo_addresses(printed: &str) -> Option<Vec<&str>> {
    let items: Vec<(&str, &str)> = printed
        .lines()
        .filter_map(|line| line.trim().strip_prefix("ID=")?.split_once(' '))
        .collect();
    let only_photos = !items.is_empty() && items.iter().all(|(id, _)| *id == "NA");
    only_photos.then(|| items.into_iter().map(|(_, address)| address).collect())
}

/// Reads the pixel size of a picture on a server, as "1080×1920".
fn picture_size(tools: &Path, url: &str) -> Option<String> {
    let output = platform::quiet(&mut Command::new(platform::tool(tools, "ffprobe")))
        // Web protocols only, whatever the server sends back.
        .args(["-v", "error", "-protocol_whitelist", "http,https,tcp,tls"])
        .args(["-rw_timeout", "15000000", "-select_streams", "v:0"])
        .args(["-show_entries", "stream=width,height", "-of", "csv=s=x:p=0"])
        .arg(url)
        .output()
        .ok()?;
    let printed = String::from_utf8_lossy(&output.stdout);
    let (width, height) = printed.lines().next()?.trim().split_once('x')?;
    let (width, height): (u32, u32) = (width.parse().ok()?, height.parse().ok()?);
    Some(format!("{width}×{height}"))
}

/// Asks the server whether a link is a picture, not a video, and how big it is.
/// `None` means not a picture. Can take a few seconds.
pub fn picture_sizes(tools: &Path, url: &str, browser: Option<&str>) -> Option<Vec<String>> {
    if is_magnet(url) || url.starts_with("ftp://") || url.contains("youtube.com") || url.contains("youtu.be") {
        return None;
    }
    if !url.contains("instagram.com") {
        return (web::probe(url) == web::Link::Picture)
            .then(|| picture_size(tools, url).into_iter().collect());
    }
    if !url.contains("instagram.com/p/") {
        return None;
    }
    let mut command = Command::new(platform::tool(tools, "yt-dlp"));
    command
        .args(["--ignore-config", "--color", "never", "--ignore-no-formats-error", "--simulate"])
        .args(["--socket-timeout", "15", "--print", "ID=%(format_id)s %(thumbnail)s"]);
    platform::quiet(&mut command);
    if let Some(browser) = browser {
        command.args(["--cookies-from-browser", browser]);
    }
    let output = command.arg("--").arg(url).output().ok()?;
    let printed = String::from_utf8_lossy(&output.stdout);
    let addresses = photo_addresses(&printed)?;
    Some(addresses.iter().filter_map(|address| picture_size(tools, address)).collect())
}

/// Parses "90", "1:30" or "1:02:03". An empty string gives `None`.
fn parse_time(text: &str) -> Result<Option<f64>, String> {
    let text = text.trim();
    if text.is_empty() {
        return Ok(None);
    }
    let error = || format!("'{text}' is not a time. Use seconds, m:ss or h:mm:ss.");
    let parts: Vec<&str> = text.split(':').collect();
    if parts.len() > 3 {
        return Err(error());
    }
    let mut seconds = 0.0;
    for part in parts {
        if part.is_empty() || !part.chars().all(|c| c.is_ascii_digit() || c == '.') {
            return Err(error());
        }
        seconds = seconds * 60.0 + part.parse::<f64>().map_err(|_| error())?;
    }
    Ok(Some(seconds))
}

pub fn parse_clip(start: &str, end: &str) -> Result<Option<Clip>, String> {
    let (start, end) = (parse_time(start)?, parse_time(end)?);
    if start.is_none() && end.is_none() {
        return Ok(None);
    }
    let start = start.unwrap_or(0.0);
    if end.is_some_and(|end| end <= start) {
        return Err("The end time must be later than the start time.".into());
    }
    Ok(Some(Clip { start, end }))
}

fn clip_label(seconds: f64) -> String {
    let total = seconds as u64;
    format!("{}.{:02}.{:02}", total / 3600, total / 60 % 60, total % 60)
}

fn login_args(settings: &Settings) -> Vec<String> {
    match settings.login.as_str() {
        "None" => Vec::new(),
        "cookies.txt file" => {
            vec!["--cookies".into(), settings.cookie_file.to_string_lossy().into_owned()]
        }
        browser => vec!["--cookies-from-browser".into(), browser.into()],
    }
}

/// Saves the pictures of an Instagram post. Items that are videos are skipped.
pub fn build_photo_args(settings: &Settings, url: &str) -> Vec<String> {
    let folder = settings.folder.to_string_lossy();
    let mut args: Vec<String> = [
        "--ignore-config", "--newline", "--color", "never",
        "--encoding", "utf-8", "--windows-filenames",
        // A photo has no video formats, so only photos get through this filter.
        "--ignore-no-formats-error", "--match-filters", "!format_id",
        "--write-thumbnail", "--skip-download",
        "-P", &folder, "-o", "%(title).100B [%(id)s].%(ext)s",
    ]
    .iter()
    .map(|s| s.to_string())
    .collect();
    args.extend(login_args(settings));
    args.extend(["--".to_string(), url.to_string()]);
    args
}

/// aria2 options for splitting a file and reporting progress once a second.
fn split_args(parts: u32) -> [String; 8] {
    [
        // Ride out short network drops instead of failing.
        "--max-tries=10".to_string(),
        "--retry-wait=5".to_string(),
        "--connect-timeout=30".to_string(),
        // Record what has arrived every second, so a paused download can resume.
        "--auto-save-interval=1".to_string(),
        // aria2 refuses more than 16 connections to one server.
        format!("--max-connection-per-server={}", parts.min(16)),
        format!("--split={parts}"),
        "--min-split-size=1M".to_string(),
        "--summary-interval=1".to_string(),
    ]
}

/// "12 sec left", "4 min 51 sec left" or "1 h 5 min left".
pub fn time_left(seconds: u64) -> String {
    match seconds {
        0..60 => format!("{seconds} sec left"),
        60..3600 => format!("{} min {} sec left", seconds / 60, seconds % 60),
        _ => format!("{} h {} min left", seconds / 3600, seconds / 60 % 60),
    }
}

/// Reads aria2's "1d2h3m4s" as seconds.
fn aria_seconds(text: &str) -> Option<u64> {
    let (mut total, mut number) = (0, 0);
    for letter in text.chars() {
        if let Some(digit) = letter.to_digit(10) {
            number = number * 10 + u64::from(digit);
            continue;
        }
        let unit = match letter {
            'd' => 86400,
            'h' => 3600,
            'm' => 60,
            's' => 1,
            _ => return None,
        };
        total += number * unit;
        number = 0;
    }
    (!text.is_empty()).then_some(total)
}

/// The "400.0KiB/33.2MiB(1%)" in aria2's line, as bytes.
fn split_amount(line: &str) -> Option<(u64, u64)> {
    let line = line[line.rfind("[#")? + 2..].split(']').next()?;
    let word = line.split_whitespace().find(|word| word.contains('/'))?;
    let (done, total) = word.split_once('(').map_or(word, |(sizes, _)| sizes).split_once('/')?;
    Some((aria_bytes(done)?, aria_bytes(total)?))
}

fn aria_bytes(text: &str) -> Option<u64> {
    let units = [("KiB", 1u64 << 10), ("MiB", 1 << 20), ("GiB", 1 << 30), ("TiB", 1 << 40), ("B", 1)];
    let (suffix, unit) = units.into_iter().find(|(suffix, _)| text.ends_with(suffix))?;
    let number: f64 = text.strip_suffix(suffix)?.replace(',', "").parse().ok()?;
    Some((number * unit as f64) as u64)
}

/// Reads aria2's "[#1a2b3c 4MiB/9MiB(44%) CN:8 DL:2MiB ETA:3s]" line.
fn split_progress(line: &str) -> Option<(f32, String)> {
    // Several updates can arrive on one line; the last is the newest.
    let line = line[line.rfind("[#")? + 2..].split(']').next()?;
    let percent: f32 = line.split_once('(')?.1.split_once('%')?.0.parse().ok()?;
    let field = |key: &str| line.split_whitespace().find_map(|word| word.strip_prefix(key));
    let mut text = format!("{percent}%");
    if let Some(speed) = field("DL:") {
        text.push_str(&format!("  {speed}/s"));
    }
    if let Some(connections) = field("CN:") {
        text.push_str(&format!("  x{connections}"));
    }
    if let Some(seconds) = field("ETA:").and_then(aria_seconds) {
        text = format!("{text}, {}", time_left(seconds));
    }
    Some((percent, text))
}

fn extra_args(settings: &Settings) -> Vec<String> {
    let extras = settings.extras;
    let mut args: Vec<&str> = Vec::new();
    let limit = format!("{}K", extras.speed_limit);
    if extras.speed_limit > 0 {
        args.extend(["--limit-rate", &limit]);
    }
    // A clip's subtitles and chapters would no longer line up with it.
    if settings.clip.is_none() {
        if extras.subtitles && !settings.format.is_audio() {
            args.extend(["--sub-langs", "en.*", "--embed-subs"]);
        }
        if extras.chapters {
            args.push("--embed-chapters");
        }
        if extras.skip_sponsors {
            args.extend(["--sponsorblock-remove", "sponsor"]);
        }
    }
    args.into_iter().map(String::from).collect()
}

pub fn build_args(tools: &Path, settings: &Settings, url: &str) -> Vec<String> {
    let mut args: Vec<String> = Vec::new();
    let mut add = |items: &[&str]| args.extend(items.iter().map(|s| s.to_string()));

    add(&["--ignore-config", "--newline", "--progress", "--color", "never"]);
    add(&["--encoding", "utf-8", "--windows-filenames"]);
    add(&[
        "--progress-template",
        "download:PROGRESS|%(progress._percent_str)s|%(progress._speed_str)s|%(progress.eta)s|%(progress.downloaded_bytes)s|%(progress.total_bytes)s|%(progress.total_bytes_estimate)s",
    ]);
    // Report each finished file. "--print" would otherwise silence the log.
    add(&["--no-quiet", "--no-simulate", "--print", "after_move:FILE|%(filepath)s"]);
    add(&["--ffmpeg-location", &platform::tool(tools, "ffmpeg").to_string_lossy()]);
    // YouTube needs a JavaScript runtime. Deno is on by default; Node is not.
    if platform::installed("node").is_some() {
        add(&["--js-runtimes", "node"]);
    }
    add(&[if settings.playlist { "--yes-playlist" } else { "--no-playlist" }]);

    let extension = settings.format.extension();
    // The format and frame rate do not apply: the video stays as the site has it.
    let original = !settings.format.is_audio() && settings.quality == Quality::Original;
    if original {
        add(&["-f", "bv*+ba/b"]);
    } else if settings.format.is_audio() {
        let kbps = match settings.extras.audio_kbps {
            0 => 192,
            chosen => chosen,
        };
        let rate = format!("{kbps}K");
        if settings.extras.audio_kbps == ORIGINAL_AUDIO {
            add(&["-f", "ba/b", "-x"]);
        } else {
            add(&["-f", "ba/b", "-x", "--audio-format", extension, "--audio-quality", &rate]);
        }
    } else {
        // H.264 + AAC plays almost everywhere; WebM only allows VP9/AV1 + Opus.
        let codecs = match settings.format {
            Format::Webm => "vcodec:vp9,acodec:opus",
            _ => "vcodec:h264,acodec:aac",
        };
        // "fps:N" prefers the fastest stream that is not above N.
        let rate = match settings.fps {
            Fps::Original => "",
            Fps::F60 => "fps:60,",
            Fps::F30 => "fps:30,",
        };
        let sort = format!("{},{rate}{codecs}", settings.quality.sort_key());
        add(&["-f", "bv*+ba/b", "-S", &sort]);
        match settings.format {
            Format::Mp4 => add(&["--merge-output-format", "mp4", "--remux-video", "mp4"]),
            Format::Mkv => add(&["--merge-output-format", "mkv", "--remux-video", "mkv"]),
            Format::Mov => add(&["--merge-output-format", "mp4", "--remux-video", "mov"]),
            // Converts only if the site has no WebM streams.
            Format::Webm => add(&["--merge-output-format", "webm/mkv", "--recode-video", "webm"]),
            _ => add(&["--merge-output-format", "mp4", "--recode-video", extension]),
        }
    }

    let mut name = "%(title).100B [%(id)s]".to_string();
    if let Some(Clip { start, end }) = settings.clip {
        let end_arg = end.map_or("inf".to_string(), |e| e.to_string());
        add(&["--download-sections", &format!("*{start}-{end_arg}")]);
        // Re-encode at the cut points so the clip starts and ends where asked.
        add(&["--force-keyframes-at-cuts"]);
        // Skip videos that end before the clip starts.
        add(&["--match-filters", &format!("duration>?{start}")]);
        let end_name = end.map_or("end".to_string(), clip_label);
        name.push_str(&format!(" clip {}-{end_name}", clip_label(start)));
    }
    // Converting deletes its source file. A separate name keeps that source from
    // being an MP4 you downloaded earlier.
    if original {
        name.push_str(" (original)");
    } else if settings.format.is_audio() && settings.extras.audio_kbps == ORIGINAL_AUDIO {
        name.push_str(" (original audio)");
    } else if settings.format != Format::Mp4 {
        name.push_str(&format!(" ({extension})"));
    }
    // A name of its own, so converting never touches an earlier download.
    if !settings.format.is_audio() && !original {
        match settings.fps {
            Fps::Original => {}
            Fps::F60 => name.push_str(" %(fps|)sfps"),
            Fps::F30 => name.push_str(" (max 30fps)"),
        }
    }
    name.push_str(".%(ext)s");
    add(&["-P", &settings.folder.to_string_lossy(), "-o", &name]);

    let aria2 = platform::tool(tools, "aria2c");
    // Without aria2 the file arrives in one piece.
    if settings.parts > 1 && (cfg!(windows) || aria2.is_file()) {
        // Whole files are split by aria2; streamed pieces are fetched side by side.
        args.extend([
            "--downloader".to_string(),
            format!("http:{}", aria2.to_string_lossy()),
            "--downloader-args".to_string(),
            format!("aria2c:{}", split_args(settings.parts).join(" ")),
            "--concurrent-fragments".to_string(),
            settings.parts.to_string(),
        ]);
    }
    args.extend(extra_args(settings));
    args.extend(login_args(settings));
    // "--" stops a link from ever being read as an option.
    args.extend(["--".to_string(), url.to_string()]);
    args
}

fn forward_lines(stream: impl Read + Send + 'static, lines: Sender<String>) -> thread::JoinHandle<()> {
    thread::spawn(move || {
        let mut reader = BufReader::new(stream);
        let mut buffer = Vec::new();
        while reader.read_until(b'\n', &mut buffer).is_ok_and(|n| n > 0) {
            let line = String::from_utf8_lossy(&buffer).trim_end().to_string();
            buffer.clear();
            if lines.send(line).is_err() {
                break;
            }
        }
    })
}

#[derive(Default)]
struct Outcome {
    success: bool,
    /// An item was left out by --match-filters.
    filtered: bool,
    /// Pictures saved by a photo download.
    photos: usize,
    /// Announced before they are written, so reported after yt-dlp exits.
    photo_paths: Vec<PathBuf>,
    /// Videos, reported once any frame rate conversion is done.
    video_paths: Vec<PathBuf>,
    /// Files downloaded, or found already downloaded.
    files: usize,
    /// Errors saying an item has no video, held back from the log.
    no_video: Vec<String>,
    other_errors: usize,
}

/// Runs yt-dlp or aria2 once.
fn run_tool(
    tools: &Path,
    args: &[String],
    cancel: &AtomicBool,
    emit: &dyn Fn(Event),
) -> Result<Outcome, String> {
    run_program(tools, "yt-dlp", args, cancel, emit)
}

fn run_program(
    tools: &Path,
    program: &str,
    args: &[String],
    cancel: &AtomicBool,
    emit: &dyn Fn(Event),
) -> Result<Outcome, String> {
    let mut command = Command::new(platform::tool(tools, program));
    command
        .args(args)
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped());
    platform::quiet(&mut command);
    let mut child = command
        .spawn()
        .map_err(|e| format!("Could not start {program}: {e}"))?;

    let (sender, lines) = mpsc::channel();
    forward_lines(child.stdout.take().expect("piped"), sender.clone());
    forward_lines(child.stderr.take().expect("piped"), sender);

    let mut outcome = Outcome::default();
    let mut killed = false;
    loop {
        if cancel.load(Ordering::Relaxed) && !killed {
            platform::kill_tree(child.id());
            killed = true;
        }
        match lines.recv_timeout(Duration::from_millis(100)) {
            Ok(line) => {
                if ["***", "===", "---", "FILE:"].iter().any(|noise| line.starts_with(noise)) {
                    // aria2's progress summary decoration.
                } else if let Some((percent, text)) = split_progress(&line) {
                    emit(Event::Progress(percent, text));
                    if let Some((done, total)) = split_amount(&line) {
                        emit(Event::Amount(done, total));
                    }
                } else if line.contains("[#") {
                    // A torrent has no size until peers have described it.
                    emit(Event::Progress(0.0, "Finding peers...".into()));
                } else if let Some((_, path)) = line.split_once("[NOTICE] Download complete: ") {
                    outcome.files += 1;
                    outcome.video_paths.push(PathBuf::from(path));
                } else if let Some(progress) = line.strip_prefix("PROGRESS|") {
                    let mut fields = progress.split('|').map(str::trim);
                    let percent = fields.next().unwrap_or("");
                    let speed = fields.next().unwrap_or("");
                    let value = percent.trim_end_matches('%').parse().unwrap_or(0.0);
                    let mut text = format!("Downloading {percent} at {speed}");
                    // Not every site says how big the file is.
                    if let Some(seconds) = fields.next().and_then(|eta| eta.parse::<f64>().ok()) {
                        text = format!("{text}, {}", time_left(seconds as u64));
                    }
                    emit(Event::Progress(value, text));
                    // "NA" stands for anything the site did not say.
                    let mut bytes = || fields.next().and_then(|field| field.parse::<f64>().ok());
                    if let Some(done) = bytes() {
                        let (exact, estimate) = (bytes(), bytes());
                        let total = exact.or(estimate).unwrap_or(0.0);
                        emit(Event::Amount(done as u64, total as u64));
                    }
                } else if let Some(path) = line.strip_prefix("FILE|") {
                    outcome.video_paths.push(PathBuf::from(path));
                } else {
                    outcome.filtered |= line.contains("does not pass filter");
                    outcome.files += usize::from(
                        line.starts_with("[download] Destination:")
                            || line.ends_with("has already been downloaded"),
                    );
                    if line.starts_with("[info] Writing video thumbnail")
                        || line.starts_with("[info] Video thumbnail")
                            && line.contains("already present")
                    {
                        outcome.photos += 1;
                        if let Some((_, path)) = line.split_once(" to: ") {
                            outcome.photo_paths.push(PathBuf::from(path));
                        }
                        emit(Event::Log(line.replace("video thumbnail", "photo")));
                    } else if line.starts_with("ERROR:") && is_no_video(&line) {
                        outcome.no_video.push(line);
                    } else {
                        outcome.other_errors += usize::from(line.starts_with("ERROR:"));
                        emit(Event::Log(line));
                    }
                }
            }
            Err(mpsc::RecvTimeoutError::Timeout) => {}
            Err(mpsc::RecvTimeoutError::Disconnected) => break,
        }
    }
    let status = child.wait().map_err(|e| e.to_string())?;
    outcome.success = status.success();
    for path in outcome.photo_paths.drain(..).filter(|path| path.is_file()) {
        emit(Event::File(path));
    }
    Ok(outcome)
}

/// Converts a video with more than 30 frames a second down to 30, in place.
fn limit_to_30fps(
    tools: &Path,
    path: &Path,
    cancel: &AtomicBool,
    emit: &dyn Fn(Event),
) -> Result<(), String> {
    let probe = platform::quiet(&mut Command::new(platform::tool(tools, "ffprobe")))
        .args(["-v", "error", "-select_streams", "v:0"])
        .args(["-show_entries", "stream=avg_frame_rate", "-of", "csv=p=0"])
        .arg(path)
        .output()
        .map_err(|e| format!("Could not start ffprobe: {e}"))?;
    if frame_rate(&String::from_utf8_lossy(&probe.stdout)) <= 30.5 {
        return Ok(());
    }

    emit(Event::Log("Converting to 30 fps...".into()));
    emit(Event::Progress(0.0, "Converting to 30 fps...".into()));
    let extension = path.extension().unwrap_or_default().to_string_lossy();
    let temp = path.with_extension(format!("converting.{extension}"));
    let mut command = Command::new(platform::tool(tools, "ffmpeg"));
    command
        .args(["-v", "quiet", "-y", "-i"])
        .arg(path)
        .args(["-vf", "fps=30", "-c:a", "copy"]);
    match extension.as_ref() {
        "webm" => command.args(["-c:v", "libvpx-vp9", "-b:v", "0", "-crf", "32"]),
        "avi" => command.args(["-q:v", "3"]),
        _ => command.args(["-c:v", "libx264", "-crf", "18"]),
    };
    command
        .arg(&temp)
        .stdin(Stdio::null());
    let mut child = platform::quiet(&mut command)
        .spawn()
        .map_err(|e| format!("Could not start ffmpeg: {e}"))?;
    let status = loop {
        if cancel.load(Ordering::Relaxed) {
            let _ = child.kill();
        }
        if let Some(status) = child.try_wait().map_err(|e| e.to_string())? {
            break status;
        }
        thread::sleep(Duration::from_millis(100));
    };
    if !status.success() || cancel.load(Ordering::Relaxed) {
        let _ = std::fs::remove_file(&temp);
        return Err("The conversion to 30 fps did not finish. The original rate was kept.".into());
    }
    std::fs::rename(&temp, path).map_err(|e| e.to_string())
}

/// Reads ffprobe's "60000/1001" form. Anything unreadable counts as 0.
fn frame_rate(text: &str) -> f64 {
    let line = text.lines().next().unwrap_or("").trim().trim_end_matches(',');
    let (top, bottom) = line.split_once('/').unwrap_or((line, "1"));
    match (top.parse::<f64>(), bottom.parse::<f64>()) {
        (Ok(top), Ok(bottom)) if bottom > 0.0 => top / bottom,
        _ => 0.0,
    }
}

/// Errors that mean "there may be pictures here, but no video".
fn is_no_video(line: &str) -> bool {
    [
        "There is no video in this post",
        "No video formats found",
        "No video could be found",
        "Unsupported URL",
    ]
    .iter()
    .any(|message| line.contains(message))
}

/// Downloads any other file (ZIP, installer, document...) as it is.
fn download_file(
    tools: &Path,
    url: &str,
    settings: &Settings,
    cancel: &AtomicBool,
    emit: &dyn Fn(Event),
) -> Result<bool, String> {
    if url.starts_with("ftp://") {
        return download_ftp(tools, url, settings, cancel, emit);
    }
    let cookies = (settings.login == "cookies.txt file").then_some(settings.cookie_file.as_path());
    let identity = net::Identity::from_cookie_file(cookies);
    download_web(url, None, identity, settings, cancel, emit)
}

fn download_web(
    url: &str,
    name: Option<String>,
    identity: net::Identity,
    settings: &Settings,
    cancel: &AtomicBool,
    emit: &dyn Fn(Event),
) -> Result<bool, String> {
    let request = net::Request {
        url,
        folder: &settings.folder,
        name,
        identity,
        parts: settings.parts,
        speed_limit: settings.extras.speed_limit,
    };
    match net::download(request, cancel, emit) {
        Ok(Some(path)) => {
            emit(Event::File(path));
            Ok(true)
        }
        Ok(None) => Ok(false),
        Err(error) => {
            emit(Event::Log(format!("ERROR: {error}")));
            Ok(false)
        }
    }
}

/// FTP is left to aria2.
fn download_ftp(
    tools: &Path,
    url: &str,
    settings: &Settings,
    cancel: &AtomicBool,
    emit: &dyn Fn(Event),
) -> Result<bool, String> {
    let mut args: Vec<String> = split_args(settings.parts).to_vec();
    args.extend([
        "--no-conf".to_string(),
        "--console-log-level=notice".to_string(),
        "--enable-color=false".to_string(),
        "--file-allocation=none".to_string(),
        // Never replace an existing file. A cancelled download resumes.
        "--allow-overwrite=false".to_string(),
        "--auto-file-renaming=true".to_string(),
        format!("--dir={}", settings.folder.to_string_lossy()),
    ]);
    if settings.extras.speed_limit > 0 {
        args.push(format!("--max-overall-download-limit={}K", settings.extras.speed_limit));
    }
    args.extend(["--".to_string(), url.to_string()]);

    let mut outcome = run_program(tools, "aria2c", &args, cancel, emit)?;
    for path in outcome.video_paths.drain(..).filter(|path| path.is_file()) {
        emit(Event::File(path));
    }
    Ok(outcome.success && !cancel.load(Ordering::Relaxed))
}

/// Each torrent gets its own folder, named after the link so that it can resume.
fn torrent_folder(folder: &Path, url: &str) -> PathBuf {
    // FNV-1a: small, and the same on every run.
    let hash = url.bytes().fold(0xcbf2_9ce4_8422_2325_u64, |hash, byte| {
        (hash ^ u64::from(byte)).wrapping_mul(0x0000_0100_0000_01b3)
    });
    folder.join(format!("Torrent {:08x}", hash >> 32))
}

/// Downloads a magnet link or .torrent file.
fn download_torrent(
    url: &str,
    settings: &Settings,
    cancel: &AtomicBool,
    emit: &dyn Fn(Event),
) -> Result<bool, String> {
    let folder = torrent_folder(&settings.folder, url);
    match torrent::download(url, &folder, settings.extras.speed_limit, cancel, emit) {
        Ok(false) => return Ok(false),
        Ok(true) => {}
        Err(error) => {
            emit(Event::Log(format!("ERROR: {error}")));
            return Ok(false);
        }
    }
    let entries = std::fs::read_dir(&folder).map_err(|e| e.to_string())?;
    for path in entries.flatten().map(|entry| entry.path()) {
        // Notes left by an earlier version are not part of the torrent.
        if path.extension().is_none_or(|e| e != "aria2" && e != "torrent") {
            emit(Event::File(path));
        }
    }
    Ok(true)
}

/// Converts the finished videos if asked to, and announces them.
fn report_videos(
    tools: &Path,
    settings: &Settings,
    outcome: &mut Outcome,
    cancel: &AtomicBool,
    emit: &dyn Fn(Event),
) {
    for path in std::mem::take(&mut outcome.video_paths) {
        if settings.fps == Fps::F30 && !settings.format.is_audio() {
            if let Err(error) = limit_to_30fps(tools, &path, cancel, emit) {
                emit(Event::Log(format!("ERROR: {error}")));
                outcome.success = false;
            }
        }
        if path.is_file() {
            emit(Event::File(path));
        }
    }
}

/// yt-dlp's arguments for a video found in a page, named after the page.
fn found_args(tools: &Path, settings: &Settings, link: &str, page: &web::PageVideos) -> Vec<String> {
    let mut args = build_args(tools, settings, link);
    // "%" would start a field of the name template.
    let title: String = page.title.chars().take(80).collect::<String>().replace('%', "%%");
    if !title.is_empty()
        && let Some(at) = args.iter().position(|arg| arg == "-o")
    {
        // The ID still tells two videos of one page apart.
        args[at + 1] = args[at + 1].replace("%(title).100B", &title);
    }
    args.splice(0..0, ["--referer".to_string(), page.referer.clone()]);
    args
}

/// For a page yt-dlp does not know: looks for video addresses in it. Takes the
/// first that downloads, or all of them for a playlist. Says whether any did.
fn download_found(
    tools: &Path,
    url: &str,
    settings: &Settings,
    cookies: Option<&Path>,
    cancel: &AtomicBool,
    emit: &dyn Fn(Event),
) -> Result<bool, String> {
    let page = web::page_videos(url, cookies);
    if page.links.is_empty() {
        return Ok(false);
    }
    emit(Event::Log(format!("Found {} video address(es) in the page.", page.links.len())));
    let mut saved = false;
    for link in &page.links {
        if cancel.load(Ordering::Relaxed) {
            break;
        }
        let mut video = run_tool(tools, &found_args(tools, settings, link, &page), cancel, emit)?;
        let got = video.success && video.files > 0;
        report_videos(tools, settings, &mut video, cancel, emit);
        saved |= got;
        if got && !settings.playlist {
            break;
        }
    }
    Ok(saved)
}

/// Downloads one link: the videos first, then any photos in an Instagram post.
fn download_one(
    tools: &Path,
    url: &str,
    settings: &Settings,
    cancel: &AtomicBool,
    emit: &dyn Fn(Event),
) -> Result<bool, String> {
    let big_site = ["youtube.com", "youtu.be", "instagram.com"]
        .iter()
        .any(|site| url.contains(site));
    let kind = if is_magnet(url) || is_local_torrent(url) {
        web::Link::Torrent
    } else if url.starts_with("ftp://") {
        web::Link::File
    } else if big_site {
        web::Link::Page
    } else {
        web::probe(url)
    };
    match kind {
        web::Link::Torrent => return download_torrent(url, settings, cancel, emit),
        web::Link::Picture => {
            return match web::save_photos(url, &settings.folder, false, None, cancel, emit) {
                Ok(photos) => Ok(photos > 0),
                Err(error) => {
                    emit(Event::Log(format!("ERROR: {error}")));
                    Ok(false)
                }
            };
        }
        web::Link::File => return download_file(tools, url, settings, cancel, emit),
        web::Link::Page => {}
    }
    let mut video = run_tool(tools, &build_args(tools, settings, url), cancel, emit)?;
    report_videos(tools, settings, &mut video, cancel, emit);
    let clip_too_late = settings.clip.is_some() && video.filtered;
    if clip_too_late {
        emit(Event::Log("ERROR: The clip starts after the video ends.".into()));
    }
    // yt-dlp leaves photo stories out without an error.
    if is_story(url) && video.success && video.files == 0 && !clip_too_late {
        emit(Event::Log(
            "ERROR: Nothing was downloaded. Photo stories are not supported, only video stories."
                .into(),
        ));
        return Ok(false);
    }
    if video.no_video.is_empty() {
        return Ok(video.success && !clip_too_late);
    }
    if cancel.load(Ordering::Relaxed) {
        return Ok(false);
    }

    let cookies = (settings.login == "cookies.txt file").then_some(settings.cookie_file.as_path());
    if !url.contains("instagram.com") && download_found(tools, url, settings, cookies, cancel, emit)? {
        return Ok(video.other_errors == 0 && !clip_too_late);
    }
    let files = if url.contains("instagram.com") {
        Vec::new()
    } else {
        web::page_files(url, cookies)
    };
    // Which of them is wanted is the user's choice, unless everything is.
    if !files.is_empty() && !settings.playlist {
        emit(Event::Found(files));
        return Ok(video.other_errors == 0 && !clip_too_late);
    }
    let mut saved_files = 0;
    let mut failed_files = 0;
    for file in &files {
        if cancel.load(Ordering::Relaxed) {
            return Ok(false);
        }
        if download_file(tools, file, settings, cancel, emit)? {
            saved_files += 1;
        } else {
            failed_files += 1;
        }
    }

    emit(Event::Log("No video found. Looking for pictures...".into()));
    let (photos, success) = if url.contains("instagram.com") {
        let photo = run_tool(tools, &build_photo_args(settings, url), cancel, emit)?;
        (photo.photos, photo.success)
    } else {
        match web::save_photos(url, &settings.folder, settings.playlist, cookies, cancel, emit) {
            Ok(photos) => (photos, true),
            Err(error) => {
                emit(Event::Log(format!("ERROR: {error}")));
                (0, false)
            }
        }
    };
    if photos == 0 && saved_files == 0 {
        video.no_video.iter().for_each(|line| emit(Event::Log(line.clone())));
        return Ok(false);
    }
    emit(Event::Log(format!("Saved {photos} photo(s).")));
    Ok((success || saved_files > 0) && failed_files == 0 && video.other_errors == 0 && !clip_too_late)
}

pub fn download(
    tools: &Path,
    urls: &[String],
    settings: &Settings,
    cancel: &AtomicBool,
    emit: &dyn Fn(Event),
) {
    let mut failed = 0;
    for url in urls {
        if cancel.load(Ordering::Relaxed) {
            break;
        }
        match download_one(tools, url, settings, cancel, emit) {
            Ok(true) => {}
            Ok(false) => failed += 1,
            Err(error) => return emit(Event::Done(format!("Failed: {error}"))),
        }
    }
    let result = if cancel.load(Ordering::Relaxed) {
        "Cancelled.".to_string()
    } else if failed > 0 {
        format!("Finished: {failed} of {} link(s) had errors.", urls.len())
    } else {
        format!("Done: {} link(s) downloaded.", urls.len())
    };
    emit(Event::Done(result));
}

/// Takes over a download the browser started, with the same sign-in.
pub fn download_caught(
    session: &Session,
    settings: &Settings,
    cancel: &AtomicBool,
    emit: &dyn Fn(Event),
) {
    // Without a name from the browser, the server's own is used.
    let name = (!session.name.is_empty()).then(|| session.file_name());
    let identity = web::identity(session);
    let result = download_web(&session.url, name, identity, settings, cancel, emit);
    emit(Event::Done(match result {
        _ if cancel.load(Ordering::Relaxed) => "Cancelled.".into(),
        Ok(true) => "Done: 1 link(s) downloaded.".into(),
        Ok(false) => "Finished: the download had errors.".into(),
        Err(error) => format!("Failed: {error}"),
    }));
}

/// Lets yt-dlp replace itself with the newest release.
pub fn update(tools: &Path, cancel: &AtomicBool, emit: &dyn Fn(Event)) {
    let result = match run_tool(tools, &["-U".to_string()], cancel, emit) {
        Ok(outcome) if outcome.success => "Update check finished.".to_string(),
        Ok(_) => "Update failed.".to_string(),
        Err(error) => format!("Failed: {error}"),
    };
    emit(Event::Done(result));
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A download page must list its file, and FTP must work.
    /// Needs TOOLS_DIR and OUT_DIR_TEST.
    #[test]
    #[ignore]
    fn real_files_and_ftp() {
        let tools = PathBuf::from(std::env::var("TOOLS_DIR").unwrap());
        for (name, url) in [
            ("page", "https://www.7-zip.org/download.html"),
            ("ftp", "ftp://ftp.gnu.org/gnu/hello/hello-2.12.tar.gz"),
        ] {
            let settings = Settings {
                folder: PathBuf::from(std::env::var("OUT_DIR_TEST").unwrap()).join(name),
                quality: Quality::Best,
                format: Format::Mp4,
                fps: Fps::Original,
                parts: 4,
                extras: Extras::default(),
                playlist: false,
                login: "None".into(),
                cookie_file: PathBuf::new(),
                clip: None,
            };
            download(&tools, &[url.to_string()], &settings, &AtomicBool::new(false), &|event| {
                match event {
                    Event::Found(files) => println!("{name}: {} files, first {:?}", files.len(), &files[..3.min(files.len())]),
                    Event::File(path) => println!("{name}: saved {} ({} bytes)", path.display(), std::fs::metadata(&path).map_or(0, |m| m.len())),
                    Event::Log(line) if line.contains("ERR") => println!("{name}: {line}"),
                    Event::Done(result) => println!("{name}: {result}"),
                    _ => {}
                }
            });
        }
    }

    /// A handed-over download must arrive with its cookies and referrer.
    /// Needs TOOLS_DIR and OUT_DIR_TEST.
    #[test]
    #[ignore]
    fn real_caught_download() {
        use std::io::{Read, Write};
        let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        let port = listener.local_addr().unwrap().port();
        // A file that is only given to a signed-in visitor.
        thread::spawn(move || {
            for mut stream in listener.incoming().flatten() {
                let mut request = [0; 4096];
                let length = stream.read(&mut request).unwrap_or(0);
                let request = String::from_utf8_lossy(&request[..length]).to_string();
                let signed_in = request.contains("id=secret") && request.contains("/get-page");
                let (status, kind, body) = if signed_in {
                    ("200 OK", "application/zip", "file contents")
                } else {
                    ("200 OK", "text/html", "<p>Please sign in</p>")
                };
                let _ = write!(
                    stream,
                    "HTTP/1.1 {status}\r\nContent-Type: {kind}\r\nContent-Length: {}\r\nContent-Disposition: attachment; filename=private.zip\r\nConnection: close\r\n\r\n{body}",
                    body.len()
                );
            }
        });
        let mut session = Session {
            url: format!("http://127.0.0.1:{port}/download?id=1"),
            referer: format!("http://127.0.0.1:{port}/get-page"),
            agent: "Test browser".into(),
            cookies: vec!["127.0.0.1\tFALSE\t/\tFALSE\t0\tid\tsecret".into()],
            name: String::new(),
            size: 0,
        };
        assert!(web::can_fetch(&session));
        let settings = Settings {
            folder: PathBuf::from(std::env::var("OUT_DIR_TEST").unwrap()),
            quality: Quality::Best,
            format: Format::Mp4,
            fps: Fps::Original,
            parts: 4,
            extras: Extras::default(),
            playlist: false,
            login: "None".into(),
            cookie_file: PathBuf::new(),
            clip: None,
        };
        let saved = std::sync::Mutex::new(Vec::new());
        download_caught(&session, &settings, &AtomicBool::new(false), &|event| {
            if let Event::File(path) = event {
                saved.lock().unwrap().push(path);
            }
        });
        let saved = saved.into_inner().unwrap();
        assert_eq!(saved.len(), 1, "{saved:?}");
        assert_eq!(saved[0].file_name().unwrap(), "private.zip");
        assert_eq!(std::fs::read_to_string(&saved[0]).unwrap(), "file contents");
        session.cookies.clear();
        assert!(!web::can_fetch(&session));
    }

    #[test]
    fn pictures_are_told_from_videos() {
        assert!(is_media_name("a.MP4") && is_media_name("b.png") && !is_media_name("c.zip"));
        assert!(has_picture_name("https://site.test/a/B.JPG?w=2"));
        assert!(!has_picture_name("https://site.test/a.mp4"));
        assert!(!has_picture_name("https://site.test/watch?f=a.png"));
        assert_eq!(photo_addresses("ID=NA a.jpg\nID=NA b.jpg\n"), Some(vec!["a.jpg", "b.jpg"]));
        assert_eq!(photo_addresses("ID=NA a.jpg\nID=dash-1v+dash-2a b.jpg\n"), None);
        assert_eq!(photo_addresses(""), None);
    }

    /// A real photo post, photo link and video post. Needs TOOLS_DIR.
    #[test]
    #[ignore]
    fn real_picture_check() {
        let tools = PathBuf::from(std::env::var("TOOLS_DIR").unwrap());
        let sizes = |url| picture_sizes(&tools, url, None);
        assert_eq!(sizes("https://www.instagram.com/p/DhRGuJ5Rs_H/"), Some(vec!["3728×4096".into()]));
        assert_eq!(sizes("https://www.w3schools.com/html/img_chania.jpg"), Some(vec!["460×345".into()]));
        assert_eq!(sizes("https://www.w3schools.com/html/mov_bbb.mp4"), None);
        assert_eq!(sizes("https://example.com/"), None);
    }

    #[test]
    fn thirty_two_parts_stay_within_what_aria2_allows() {
        let args = split_args(32);
        assert!(args.contains(&"--split=32".to_string()));
        assert!(args.contains(&"--max-connection-per-server=16".to_string()));
    }

    /// A real file in 32 parts. Needs TOOLS_DIR and OUT_DIR_TEST.
    #[test]
    #[ignore]
    fn real_split_32() {
        let tools = PathBuf::from(std::env::var("TOOLS_DIR").unwrap());
        let settings = Settings {
            folder: PathBuf::from(std::env::var("OUT_DIR_TEST").unwrap()),
            quality: Quality::Best,
            format: Format::Mp4,
            fps: Fps::Original,
            parts: 32,
            extras: Extras::default(),
            playlist: false,
            login: "None".into(),
            cookie_file: PathBuf::new(),
            clip: None,
        };
        let url = "https://github.com/aria2/aria2/releases/download/release-1.37.0/aria2-1.37.0-win-64bit-build1.zip";
        download(&tools, &[url.to_string()], &settings, &AtomicBool::new(false), &|event| match event {
            Event::Progress(_, text) => println!("{text}"),
            Event::File(path) => println!("saved {} bytes", path.metadata().unwrap().len()),
            Event::Done(result) => assert!(result.starts_with("Done"), "{result}"),
            _ => {}
        });
    }

    #[test]
    fn the_chosen_audio_quality_is_used() {
        let mut settings = Settings {
            folder: PathBuf::from("out"),
            quality: Quality::Best,
            format: Format::Mp3,
            fps: Fps::Original,
            parts: 1,
            extras: Extras::default(),
            playlist: false,
            login: "None".into(),
            cookie_file: PathBuf::new(),
            clip: None,
        };
        let rate = |settings: &Settings| {
            let args = build_args(Path::new("tools"), settings, "https://youtu.be/a");
            let at = args.iter().position(|a| a == "--audio-quality").unwrap();
            args[at + 1].clone()
        };
        assert_eq!(rate(&settings), "192K");
        settings.extras.audio_kbps = ORIGINAL_AUDIO;
        let args = build_args(Path::new("tools"), &settings, "https://youtu.be/a");
        assert!(args.contains(&"-x".to_string()) && !args.contains(&"--audio-format".to_string()));
        settings.extras.audio_kbps = 320;
        assert_eq!(rate(&settings), "320K");
    }

    #[test]
    fn torrents_are_recognised() {
        assert!(is_torrent("magnet:?xt=urn:btih:abc"));
        assert!(is_torrent("https://site.test/a.TORRENT?x=1"));
        assert!(!is_torrent("https://site.test/torrent"));
        assert!(!is_local_torrent("missing.torrent"));
        let file = std::env::temp_dir().join(format!("tessa-{}.torrent", std::process::id()));
        std::fs::write(&file, "x").unwrap();
        assert!(can_download(&file.to_string_lossy()));
        std::fs::remove_file(&file).unwrap();
    }

    /// A .torrent file opened from disk must start arriving. Needs TOOLS_DIR and
    /// OUT_DIR_TEST, with sintel.torrent in it.
    #[test]
    #[ignore]
    fn real_torrent_file() {
        let tools = PathBuf::from(std::env::var("TOOLS_DIR").unwrap());
        let folder = PathBuf::from(std::env::var("OUT_DIR_TEST").unwrap());
        let file = folder.join("sintel.torrent");
        let settings = Settings {
            folder,
            quality: Quality::Best,
            format: Format::Mp4,
            fps: Fps::Original,
            parts: 1,
            extras: Extras::default(),
            playlist: false,
            login: "None".into(),
            cookie_file: PathBuf::new(),
            clip: None,
        };
        let (cancel, arrived) = (AtomicBool::new(false), AtomicBool::new(false));
        download(&tools, &[file.to_string_lossy().into_owned()], &settings, &cancel, &|event| match event {
            Event::Progress(percent, text) if percent >= 1.0 => {
                println!("{text}");
                arrived.store(true, Ordering::Relaxed);
                cancel.store(true, Ordering::Relaxed);
            }
            Event::Log(line) if line.contains("ERR") => println!("{line}"),
            _ => {}
        });
        assert!(arrived.load(Ordering::Relaxed));
    }

    #[test]
    fn links() {
        assert!(is_supported("https://youtu.be/abc"));
        assert!(is_supported("https://www.instagram.com/reel/abc/"));
        assert!(is_supported("https://example.com/page"));
        assert!(!is_supported("file:///C:/Windows/win.ini"));
        assert!(is_supported("ftp://example.com/a"));
        assert!(!is_supported("--exec calc"));
        assert!(is_supported("magnet:?xt=urn:btih:abc&dn=x"));
        assert!(!is_supported("magnet:?dn=x"));
        assert!(is_story("https://www.instagram.com/stories/name/123/"));
        assert!((frame_rate("60000/1001\n") - 59.94).abs() < 0.01);
        assert_eq!(frame_rate("0/0"), 0.0);
        let line = "[#2089b0 400.0KiB/33.2MiB(1%) CN:8 DL:115.7KiB ETA:4m51s]";
        assert_eq!(split_progress(line), Some((1.0, "1%  115.7KiB/s  x8, 4 min 51 sec left".to_string())));
        assert_eq!(split_amount(line), Some((409_600, 34_812_723)));
        assert_eq!(aria_seconds("1h2m3s"), Some(3723));
        assert_eq!(time_left(3723), "1 h 2 min left");
        assert_eq!(time_left(12), "12 sec left");
        assert_eq!(split_progress("[youtube] text (50%)"), None);
        let joined = format!("{line}    [#2089b0 9MiB/10MiB(90%) CN:2 DL:1MiB]");
        assert_eq!(split_progress(&joined), Some((90.0, "90%  1MiB/s  x2".to_string())));
        assert!(!is_story("https://www.instagram.com/reel/abc/"));
    }

    #[test]
    fn clip_times() {
        assert_eq!(parse_clip("", ""), Ok(None));
        assert_eq!(parse_clip("1:02:03", ""), Ok(Some(Clip { start: 3723.0, end: None })));
        assert_eq!(parse_clip("", "1:30"), Ok(Some(Clip { start: 0.0, end: Some(90.0) })));
        for (start, end) in [("20", "10"), ("abc", ""), ("1::2", ""), ("1:2:3:4", "")] {
            assert!(parse_clip(start, end).is_err(), "{start}-{end}");
        }
    }

    /// Real downloads. Run with: TOOLS_DIR=... OUT_DIR=... cargo test -- --ignored
    #[test]
    #[ignore]
    fn real_downloads() {
        let tools = PathBuf::from(std::env::var("TOOLS_DIR").unwrap());
        let out = PathBuf::from(std::env::var("OUT_DIR_TEST").unwrap());
        // All formats share one folder, so none may overwrite or delete another.
        let mut cases: Vec<_> = Format::ALL.iter().map(|&f| ("all", f, None)).collect();
        cases.push(("clip", Format::Webm, parse_clip("5", "12").unwrap()));
        cases.push(("late", Format::Mp4, parse_clip("500", "").unwrap()));
        for (name, format, clip) in cases {
            let settings = Settings {
                folder: out.join(name),
                quality: Quality::Best,
                format,
                fps: Fps::Original,
                playlist: false,
                login: "None".into(),
                cookie_file: PathBuf::new(),
                clip,
                parts: 8,
                extras: Default::default(),
            };
            let urls = ["https://www.youtube.com/watch?v=jNQXAC9IVRw".to_string()];
            download(&tools, &urls, &settings, &AtomicBool::new(false), &|event| match event {
                Event::Log(line) if line.contains("ERROR") => println!("{line}"),
                Event::Done(result) => println!("{name} {}: {result}", format.extension()),
                _ => {}
            });
        }
    }

    /// A single photo, a carousel of videos and a clip that starts too late.
    #[test]
    #[ignore]
    fn real_photos() {
        let tools = PathBuf::from(std::env::var("TOOLS_DIR").unwrap());
        let out = PathBuf::from(std::env::var("OUT_DIR_TEST").unwrap());
        for (name, id) in [("photo", "DhRGuJ5Rs_H"), ("carousel", "BQ0eAlwhDrw")] {
            let settings = Settings {
                folder: out.join(name),
                quality: Quality::Best,
                format: Format::Mp4,
                fps: Fps::Original,
                playlist: false,
                login: "None".into(),
                cookie_file: PathBuf::new(),
                clip: None,
                parts: 8,
                extras: Default::default(),
            };
            let urls = [format!("https://www.instagram.com/p/{id}/")];
            download(&tools, &urls, &settings, &AtomicBool::new(false), &|event| match event {
                Event::Log(line) if line.contains("ERROR") || line.contains("photo") => {
                    println!("{line}")
                }
                Event::Done(result) => println!("{name}: {result}"),
                Event::File(path) => assert!(path.is_file(), "reported before it exists: {path:?}"),
                _ => {}
            });
        }
    }

    /// Ordinary websites: video file, embedded video, picture, page picture, nothing.
    #[test]
    #[ignore]
    fn real_hidden_video() {
        use std::io::{Read, Write};
        let tools = PathBuf::from(std::env::var("TOOLS_DIR").unwrap());
        let out = PathBuf::from(std::env::var("OUT_DIR_TEST").unwrap());
        let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        let site = format!("http://127.0.0.1:{}", listener.local_addr().unwrap().port());
        thread::spawn(move || {
            for mut stream in listener.incoming().flatten() {
                let mut request = [0; 4096];
                let read = stream.read(&mut request).unwrap_or(0);
                let request = String::from_utf8_lossy(&request[..read]).into_owned();
                // The address is only written inside a script, or in a player's page.
                let body = if request.contains(" /framed") {
                    r#"<title>Framed</title><iframe src="/script"></iframe>"#
                } else {
                    r#"<title>Hidden 100% clip</title><script>var p = {"hd":"https:\/\/www.w3schools.com\/html\/mov_bbb.mp4"};</script>"#
                };
                let _ = write!(
                    stream,
                    "HTTP/1.1 200 OK\r\nContent-Type: text/html\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}",
                    body.len()
                );
            }
        });
        for name in ["script", "framed"] {
            let settings = Settings {
                folder: out.join(name),
                quality: Quality::Best,
                format: Format::Mp4,
                fps: Fps::Original,
                playlist: false,
                login: "None".to_string(),
                cookie_file: PathBuf::new(),
                clip: None,
                parts: 1,
                extras: Extras::default(),
            };
            let saved = std::cell::RefCell::new(Vec::new());
            download(&tools, &[format!("{site}/{name}")], &settings, &AtomicBool::new(false), &|event| {
                match event {
                    Event::File(path) => saved.borrow_mut().push(path),
                    Event::Log(line) => println!("{line}"),
                    _ => {}
                }
            });
            let saved = saved.into_inner();
            println!("{name}: {saved:?}");
            assert_eq!(saved.len(), 1, "{name}");
        }
    }

    #[test]
    #[ignore]
    fn real_websites() {
        let tools = PathBuf::from(std::env::var("TOOLS_DIR").unwrap());
        let out = PathBuf::from(std::env::var("OUT_DIR_TEST").unwrap());
        for (name, url, all) in [
            ("file", "https://www.w3schools.com/html/mov_bbb.mp4", false),
            ("embedded", "https://www.w3schools.com/html/html5_video.asp", false),
            ("picture", "https://www.w3schools.com/html/img_chania.jpg", false),
            ("main", "https://github.com/yt-dlp/yt-dlp", false),
            ("all", "https://www.w3schools.com/html/html_images.asp", true),
            ("none", "https://example.com/", false),
        ] {
            let settings = Settings {
                folder: out.join(name),
                quality: Quality::Best,
                format: Format::Mp4,
                fps: Fps::Original,
                playlist: all,
                login: "None".into(),
                cookie_file: PathBuf::new(),
                clip: None,
                parts: 8,
                extras: Default::default(),
            };
            let files = std::cell::Cell::new(0);
            download(&tools, &[url.to_string()], &settings, &AtomicBool::new(false), &|event| {
                match event {
                    Event::File(path) => {
                        assert!(path.is_file());
                        files.set(files.get() + 1);
                    }
                    Event::Log(line) if line.contains("ERROR") => println!("  {line}"),
                    Event::Done(result) => println!("{name}: {result} files={}", files.get()),
                    _ => {}
                }
            });
        }
    }

    /// A 60 fps source, downloaded as 60 and converted to 30.
    #[test]
    #[ignore]
    fn real_fps() {
        let tools = PathBuf::from(std::env::var("TOOLS_DIR").unwrap());
        let out = PathBuf::from(std::env::var("OUT_DIR_TEST").unwrap());
        for (fps, format) in [(Fps::F60, Format::Mp4), (Fps::F30, Format::Mp4)] {
            let settings = Settings {
                folder: out.clone(),
                quality: Quality::P720,
                format,
                fps,
                playlist: false,
                login: "None".into(),
                cookie_file: PathBuf::new(),
                clip: parse_clip("60", "66").unwrap(),
                parts: 8,
                extras: Default::default(),
            };
            let urls = ["https://www.youtube.com/watch?v=aqz-KE-bpKQ".to_string()];
            download(&tools, &urls, &settings, &AtomicBool::new(false), &|event| match event {
                Event::Done(result) => println!("{}: {result}", fps.label()),
                Event::File(path) => {
                    let out = Command::new(platform::tool(&tools, "ffprobe"))
                        .args(["-v", "error", "-select_streams", "v:0", "-show_entries"])
                        .args(["stream=avg_frame_rate,height:format=duration", "-of", "csv=p=0"])
                        .arg(&path)
                        .output()
                        .unwrap();
                    let info = String::from_utf8_lossy(&out.stdout).replace(['\r', '\n'], " ");
                    println!("{:?} => {info}", path.file_name().unwrap());
                }
                _ => {}
            });
        }
    }

    /// A speed limit must slow a file down, and the extras must not break a video.
    #[test]
    #[ignore]
    fn real_extras() {
        let tools = PathBuf::from(std::env::var("TOOLS_DIR").unwrap());
        let out = PathBuf::from(std::env::var("OUT_DIR_TEST").unwrap());
        let every = Extras { speed_limit: 0, subtitles: true, chapters: true, skip_sponsors: true, audio_kbps: 0 };
        let slow = Extras { speed_limit: 200, ..Default::default() };
        for (name, url, extras) in [
            ("extras", "https://www.youtube.com/watch?v=jNQXAC9IVRw", every),
            ("limit", "https://github.com/aria2/aria2/releases/download/release-1.37.0/aria2-1.37.0-win-64bit-build1.zip", slow),
        ] {
            let settings = Settings {
                folder: out.join(name),
                quality: Quality::Best,
                format: Format::Mp4,
                fps: Fps::Original,
                playlist: false,
                login: "None".into(),
                cookie_file: PathBuf::new(),
                clip: None,
                parts: 8,
                extras,
            };
            let started = std::time::Instant::now();
            download(&tools, &[url.to_string()], &settings, &AtomicBool::new(false), &|event| match event {
                Event::Log(line) if line.contains("ERROR") || line.contains("Embed") => println!("  {line}"),
                Event::File(path) => println!("{name}: {} bytes", path.metadata().unwrap().len()),
                Event::Done(result) => println!("{name}: {result} {:?}", started.elapsed()),
                _ => {}
            });
        }
    }

    /// A magnet link, stopped part way and then carried on. Needs OUT_DIR_TEST.
    #[test]
    #[ignore]
    fn real_magnet_resume() {
        let folder = PathBuf::from(std::env::var("OUT_DIR_TEST").unwrap());
        let link = "magnet:?xt=urn:btih:08ada5a7a6183aae1e09d831df6748d566095a10&dn=Sintel\
            &tr=udp%3A%2F%2Ftracker.opentrackr.org%3A1337&tr=udp%3A%2F%2Fexplodie.org%3A6969";
        let run = |stop_at: f32| {
            let cancel = AtomicBool::new(false);
            let first = std::cell::Cell::new(None);
            let done = crate::torrent::download(link, &folder, 4096, &cancel, &|event| match event {
                Event::Progress(percent, text) => {
                    if percent > 0.0 && first.get().is_none() {
                        first.set(Some(percent));
                        println!("first: {text}");
                    }
                    if percent >= stop_at {
                        cancel.store(true, Ordering::Relaxed);
                    }
                }
                _ => {}
            });
            (done, first.get())
        };
        let started = std::time::Instant::now();
        println!("stopped: {:?} after {:?}", run(30.0), started.elapsed());
        let started = std::time::Instant::now();
        println!("carried on: {:?} after {:?}", run(200.0), started.elapsed());
    }

    /// A small, freely licensed torrent (the Blender film "Sintel").
    #[test]
    #[ignore]
    fn real_torrent() {
        let tools = PathBuf::from(std::env::var("TOOLS_DIR").unwrap());
        let settings = Settings {
            folder: PathBuf::from(std::env::var("OUT_DIR_TEST").unwrap()),
            quality: Quality::Best,
            format: Format::Mp4,
            fps: Fps::Original,
            playlist: false,
            login: "None".into(),
            cookie_file: PathBuf::new(),
            clip: None,
            parts: 8,
            extras: Default::default(),
        };
        let urls = ["https://webtorrent.io/torrents/sintel.torrent".to_string()];
        download(&tools, &urls, &settings, &AtomicBool::new(false), &|event| match event {
            Event::Log(line) if line.contains("ERROR") => println!("  {line}"),
            Event::File(path) => println!("torrent: {path:?}"),
            Event::Done(result) => println!("torrent: {result}"),
            _ => {}
        });
    }

    /// Stop part way, start again: one complete file, continued rather than restarted.
    #[test]
    #[ignore]
    fn real_pause() {
        let tools = PathBuf::from(std::env::var("TOOLS_DIR").unwrap());
        let out = PathBuf::from(std::env::var("OUT_DIR_TEST").unwrap());
        let zip = "https://github.com/yt-dlp/FFmpeg-Builds/releases/download/latest/ffmpeg-master-latest-win64-gpl.zip";
        let video = "https://www.youtube.com/watch?v=aqz-KE-bpKQ";
        for (name, url, parts) in [("file8", zip, 8), ("file1", zip, 1), ("video1", video, 1), ("video8", video, 8)] {
            let settings = Settings {
                folder: out.join(name),
                quality: Quality::P480,
                format: Format::Mp4,
                fps: Fps::Original,
                playlist: false,
                login: "None".into(),
                cookie_file: PathBuf::new(),
                clip: None,
                parts,
                // Slow enough that the pause always lands part way.
                extras: Extras { speed_limit: 3072, ..Default::default() },
            };
            let cancel = std::sync::Arc::new(AtomicBool::new(false));
            let flag = cancel.clone();
            let percent = std::cell::Cell::new(0.0_f32);
            let first = std::cell::Cell::new(None);
            let run = |cancel: &AtomicBool| {
                first.set(None);
                download(&tools, &[url.to_string()], &settings, cancel, &|event| match event {
                    Event::Progress(value, _) => {
                        if first.get().is_none() && value > 0.0 {
                            first.set(Some(value));
                        }
                        percent.set(value);
                    }
                    Event::File(path) => println!("{name}: {} bytes", path.metadata().unwrap().len()),
                    Event::Done(result) => println!("{name}: {result}"),
                    _ => {}
                });
            };
            thread::spawn(move || {
                thread::sleep(Duration::from_secs(12));
                flag.store(true, Ordering::Relaxed);
            });
            run(&cancel);
            println!("{name}: paused at {}%", percent.get());
            run(&AtomicBool::new(false));
            println!("{name}: resumed from {:?}%", first.get());
            let left: Vec<_> = std::fs::read_dir(&settings.folder)
                .unwrap()
                .flatten()
                .map(|entry| entry.file_name())
                .collect();
            println!("{name}: folder holds {left:?}");
        }
    }

    /// A large ordinary file in 8 parts, and a video split the same way.
    #[test]
    #[ignore]
    fn real_split() {
        let tools = PathBuf::from(std::env::var("TOOLS_DIR").unwrap());
        let out = PathBuf::from(std::env::var("OUT_DIR_TEST").unwrap());
        for (name, url, parts) in [
            ("file", "https://github.com/yt-dlp/FFmpeg-Builds/releases/download/latest/ffmpeg-master-latest-win64-gpl.zip", 8),
            ("video", "https://www.youtube.com/watch?v=aqz-KE-bpKQ", 8),
        ] {
            let settings = Settings {
                folder: out.join(name),
                quality: Quality::P480,
                format: Format::Mp4,
                fps: Fps::Original,
                playlist: false,
                login: "None".into(),
                cookie_file: PathBuf::new(),
                clip: None,
                parts,
                extras: Default::default(),
            };
            let started = std::time::Instant::now();
            let most = std::cell::RefCell::new(String::new());
            download(&tools, &[url.to_string()], &settings, &AtomicBool::new(false), &|event| {
                match event {
                    Event::Progress(_, text) if text.contains("x8") => *most.borrow_mut() = text,
                    Event::File(path) => println!(
                        "{name}: {:?} {} bytes",
                        path.file_name().unwrap(),
                        path.metadata().unwrap().len()
                    ),
                    Event::Log(line) if line.contains("ERROR") => println!("  {line}"),
                    Event::Done(result) => println!("{name}: {result} {:?}", started.elapsed()),
                    _ => {}
                }
            });
            println!("{name} split progress: {:?}", most.borrow());
        }
    }

    /// Cancelling a long download must stop it quickly.
    #[test]
    #[ignore]
    fn real_cancel() {
        let tools = PathBuf::from(std::env::var("TOOLS_DIR").unwrap());
        let settings = Settings {
            folder: PathBuf::from(std::env::var("OUT_DIR_TEST").unwrap()).join("cancel"),
            quality: Quality::Best,
            format: Format::Mp4,
            fps: Fps::Original,
            playlist: false,
            login: "None".into(),
            cookie_file: PathBuf::new(),
            clip: parse_clip("0", "600").unwrap(),
            parts: 8,
            extras: Default::default(),
        };
        let cancel = std::sync::Arc::new(AtomicBool::new(false));
        let flag = cancel.clone();
        thread::spawn(move || {
            thread::sleep(Duration::from_secs(20));
            flag.store(true, Ordering::Relaxed);
        });
        let started = std::time::Instant::now();
        let urls = ["https://www.youtube.com/watch?v=aqz-KE-bpKQ".to_string()];
        download(&tools, &urls, &settings, &cancel, &|event| {
            if let Event::Done(result) = event {
                println!("cancel: {result}");
            }
        });
        println!("stopped after {:?}", started.elapsed());
        assert!(started.elapsed() < Duration::from_secs(30));
    }
}
