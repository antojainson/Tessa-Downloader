// No console window in release builds.
#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

mod bridge;
mod engine;
mod glass;
mod history;
mod host;
mod net;
mod platform;
mod schedule;
mod theme;
mod torrent;
mod update;
mod views;
mod web;
mod words;

use std::collections::{HashMap, VecDeque};
use std::path::PathBuf;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{self, Receiver};
use std::thread;
use std::time::Instant;

use eframe::egui;
use engine::{Event, Extras, Format, Fps, Quality, Settings};
use history::{Item, Status};
use views::View;
use words::{fill, tr};

const LOGINS: [&str; 6] = ["None", "cookies.txt file", "firefox", "chrome", "edge", "brave"];

/// The logo as 256 x 256 RGBA pixels, made by examples/make_logo.rs.
const LOGO: &[u8] = include_bytes!("../assets/logo.rgba");
/// Discord's mark, white, 64 x 64 RGBA pixels (outline from the Simple Icons set).
const DISCORD_ICON: &[u8] = include_bytes!("../assets/discord.rgba");

/// Every file is split over this many connections, for the most speed the site allows.
const PARTS: u32 = 16;
/// The splits offered for a file.
const SPLITS: [u32; 6] = [1, 2, 4, 8, 16, 32];

/// Speed limits offered, in kilobytes per second. 0 means no limit.
const AUDIO_RATES: [u32; 6] = [engine::ORIGINAL_AUDIO, 320, 256, 192, 128, 96];

/// Choices for how many downloads run together. 0 is all of them.
const AT_ONCE: [u32; 6] = [0, 1, 2, 3, 4, 5];
/// The most a custom number may be.
const MOST_AT_ONCE: u32 = 50;

fn at_once_label(count: u32) -> String {
    match count {
        0 => tr("No queue (all)").to_string(),
        1 => tr("1 file").to_string(),
        count => fill("{} files", &[&count.to_string()]),
    }
}

const SPEEDS: [u32; 6] = [0, 512, 1024, 2048, 5120, 10240];

/// The fastest limit that can be typed, in kilobytes per second: about 1 GB/s.
const MOST_SPEED: u32 = 1_000_000;

fn speed_label(kilobytes: u32) -> String {
    match kilobytes {
        0 => tr("No limit").to_string(),
        1..1024 => format!("{kilobytes} KB/s"),
        _ => format!("{} MB/s", kilobytes / 1024),
    }
}

/// A format's name in the drop-down, such as "MP4 (video)".
fn format_label(format: Format) -> String {
    let kind = if format.is_audio() { "audio only" } else { "video" };
    format!("{} ({})", format.extension().to_uppercase(), tr(kind))
}

/// "None" and "cookies.txt file" are translated; browsers keep their names.
fn login_label(login: &str) -> &str {
    tr(login)
}

/// What a 00:00 box shows for the digits typed into it: 013 is 01:30.
fn clip_text(digits: &str) -> String {
    if digits.is_empty() {
        return String::new();
    }
    let full = format!("{digits:0<4}");
    format!("{}:{}", &full[..2], &full[2..])
}

/// Adds the digits in `text`, up to the four a 00:00 box holds.
fn type_digits(digits: &mut String, text: &str) {
    for digit in text.chars().filter(char::is_ascii_digit) {
        if digits.len() < 4 {
            digits.push(digit);
        }
    }
}

/// A 00:00 box. Typed digits fill it from the left, and backspace gives a 0 back.
fn time_box(ui: &mut egui::Ui, salt: &str, digits: &mut String) {
    let id = egui::Id::unique(salt);
    let selected = egui::TextEdit::load_state(ui.ctx(), id)
        .and_then(|state| state.cursor.char_range())
        .is_some_and(|range| range.primary.index != range.secondary.index);
    if ui.memory(|memory| memory.has_focus(id)) {
        // Typing over a selection starts again.
        let mut replace = selected;
        // The keys are taken here, so the box itself never edits its text.
        ui.input_mut(|input| {
            input.events.retain(|event| match event {
                egui::Event::Text(text) | egui::Event::Paste(text) => {
                    if std::mem::take(&mut replace) {
                        digits.clear();
                    }
                    type_digits(digits, text);
                    false
                }
                egui::Event::Key { key: egui::Key::Backspace | egui::Key::Delete, pressed: true, .. } => {
                    if std::mem::take(&mut replace) {
                        digits.clear();
                    }
                    digits.pop();
                    false
                }
                egui::Event::Cut => {
                    digits.clear();
                    false
                }
                _ => true,
            });
        });
    }
    let mut shown = clip_text(digits);
    // The cursor stays just after the last typed digit, past the colon.
    let at = digits.len() + usize::from(digits.len() >= 2);
    let mut output = egui::TextEdit::singleline(&mut shown)
        .id(id)
        .hint_text("00:00")
        .desired_width(60.0)
        .show(ui);
    if output.response.has_focus() && !selected {
        let cursor = egui::text::CCursor::new(at);
        output.state.cursor.set_char_range(Some(egui::text::CCursorRange::one(cursor)));
        output.state.store(ui.ctx(), id);
    }
}

#[derive(Clone)]
struct Job {
    /// How far it had got when paused, from 0 to 1.
    progress: f32,
    id: u64,
    url: String,
    settings: Settings,
    /// Set when the browser extension handed over one of its downloads.
    session: Option<bridge::Session>,
    /// Seconds since 1970. 0 means as soon as possible.
    not_before: u64,
}

/// A download that is running now.
struct Running {
    /// Kept so it can be paused or retried.
    job: Job,
    events: Receiver<Event>,
    cancel: Arc<AtomicBool>,
    /// From 0 to 1.
    progress: f32,
    status: String,
    pausing: bool,
}

/// Runs `work` on a background thread. Returns its events and its stop switch.
fn spawn(
    ctx: &egui::Context,
    work: impl FnOnce(&AtomicBool, &dyn Fn(Event)) + Send + 'static,
) -> (Receiver<Event>, Arc<AtomicBool>) {
    let (sender, receiver) = mpsc::channel();
    let cancel = Arc::new(AtomicBool::new(false));
    let stop = cancel.clone();
    let ctx = ctx.clone();
    thread::spawn(move || {
        work(&stop, &|event| {
            let _ = sender.send(event);
            ctx.request_repaint();
        });
    });
    (receiver, cancel)
}

struct App {
    /// The downloads running now.
    active: Vec<Running>,
    /// How many may run together. 0 means all of them, with no queue.
    at_once: u32,
    /// The user picked "Custom", so a box for the number is shown.
    custom_at_once: bool,
    /// The same for the speed limit.
    custom_speed: bool,
    /// When a start in the background minimises the window.
    minimise_at: Option<Instant>,
    /// Start with Windows, in the background.
    startup: bool,
    /// The downloader updating itself.
    updating: Option<Receiver<Event>>,
    paused: Vec<Job>,
    /// The "Start at" box.
    start_at: String,
    theme: &'static str,
    applied_theme: &'static str,
    /// The language whose fonts are loaded.
    font_language: &'static str,
    /// The page on screen and when it was opened, to bring it in gently.
    opened: (View, f64),
    /// Files found on a web page, waiting to be picked.
    found: Vec<String>,
    /// The pop-up with the download options.
    options_open: bool,
    /// A message waiting to be read.
    warning: Option<String>,
    /// The icon flying to "Downloads": when it set off, from where, and
    /// whether that page has been opened for it.
    flight: Option<(Instant, Option<egui::Pos2>, bool)>,
    /// How much of each unfinished download has arrived, and its whole size.
    amounts: HashMap<u64, (u64, u64)>,
    /// A download has finished since the user last clicked "Downloads".
    finished_unseen: bool,
    /// Where the sidebar's "Downloads" is, for the icon to land on.
    all_entry: egui::Rect,
    /// Asking before the history is cleared.
    confirm_clear: bool,
    /// The entry whose file is about to be deleted, waiting for a yes.
    deleting: Option<u64>,
    /// The link is a picture, so the video choices are left out.
    picture: bool,
    /// The answer to "is it a picture?", while the server is being asked.
    checking: Option<Receiver<Option<Vec<String>>>>,
    /// The pixel size of each picture behind the link.
    sizes: Vec<String>,
    /// The last link the extension sent, to mark its download as the browser's.
    browser_link: Option<String>,
    /// Files taken from the browser, waiting to be confirmed.
    offered: VecDeque<bridge::Session>,
    /// How many connections a file is split over.
    splits: u32,
    /// The answer to "is there a newer release?", while GitHub is being asked.
    release_check: Option<Receiver<Option<String>>>,
    /// A newer release's version, waiting to be shown.
    new_version: Option<String>,
    /// Whether the extension has sent anything since the app opened.
    extension_seen: bool,
    /// Links and downloads sent by the browser extension.
    browser: Option<Receiver<bridge::Request>>,
    queue: VecDeque<Job>,
    extras: Extras,
    /// The logo on the graphics card, loaded on first use.
    logo: Option<egui::TextureHandle>,
    discord_icon: Option<egui::TextureHandle>,
    tools: PathBuf,
    link: String,
    folder: String,
    quality: Quality,
    format: Format,
    /// The file types last chosen for video and for audio.
    video_format: Format,
    audio_format: Format,
    /// What the pop-up was told to download: audio (true) or video. None until asked.
    kind: Option<bool>,
    fps: Fps,
    playlist: bool,
    clip_start: String,
    clip_end: String,
    login: &'static str,
    items: Vec<Item>,
    next_id: u64,
    view: View,
    /// What settings.txt holds, to notice changes.
    saved_preferences: String,
    /// What the "Save settings" button wrote, to say so until something changes.
    confirmed_preferences: String,
    search: String,
}

impl App {
    fn new() -> Self {
        // yt-dlp and FFmpeg sit next to this program.
        let tools = std::env::current_exe()
            .ok()
            .and_then(|exe| exe.parent().map(PathBuf::from))
            .unwrap_or_default();
        let folder = std::env::var_os(if cfg!(windows) { "USERPROFILE" } else { "HOME" })
            .map(|home| PathBuf::from(home).join("Downloads"))
            .unwrap_or_default();
        let items = history::load(&platform::saved(&tools, "history.tsv"));
        let mut app = Self {
            active: Vec::new(),
            at_once: 0,
            custom_at_once: false,
            custom_speed: false,
            minimise_at: None,
            startup: true,
            updating: None,
            paused: Vec::new(),
            start_at: String::new(),
            theme: theme::PALETTES[0].name,
            applied_theme: theme::PALETTES[0].name,
            font_language: "",
            opened: (View::Download, f64::NEG_INFINITY),
            found: Vec::new(),
            options_open: false,
            warning: None,
            flight: None,
            all_entry: egui::Rect::NOTHING,
            finished_unseen: false,
            amounts: HashMap::new(),
            confirm_clear: false,
            deleting: None,
            picture: false,
            checking: None,
            sizes: Vec::new(),
            browser: None,
            browser_link: None,
            offered: VecDeque::new(),
            splits: PARTS,
            release_check: None,
            new_version: None,
            extension_seen: false,
            queue: VecDeque::new(),
            extras: Extras::default(),
            logo: None,
            discord_icon: None,
            saved_preferences: String::new(),
            confirmed_preferences: String::new(),
            next_id: items.len() as u64,
            items,
            view: View::Download,
            search: String::new(),
            tools,
            link: String::new(),
            folder: folder.to_string_lossy().into_owned(),
            quality: Quality::Best,
            format: Format::Mp4,
            video_format: Format::Mp4,
            audio_format: Format::Mp3,
            kind: None,
            fps: Fps::Original,
            // Far faster than one connection, and the most aria2 makes to one server.
            playlist: false,
            clip_start: String::new(),
            clip_end: String::new(),
            login: LOGINS[0],
        };
        app.load_preferences();
        app
    }

    fn preferences(&self) -> String {
        format!(
            "folder={}\nformat={}\nquality={}\nlogin={}\nfps={}\nspeed={}\nsubtitles={}\nchapters={}\nsponsors={}\neverything={}\naudio={}\nat_once={}\nlanguage={}\nvideo={}\naudio_format={}\nstartup={}\nsplits={}\n",
            self.folder,
            self.format.extension(),
            self.quality.label(),
            self.login,
            self.fps.label(),
            self.extras.speed_limit,
            self.extras.subtitles,
            self.extras.chapters,
            self.extras.skip_sponsors,
            self.playlist,
            self.extras.audio_kbps,
            self.at_once,
            words::chosen().code,
            self.video_format.extension(),
            self.audio_format.extension(),
            self.startup,
            self.splits
        )
    }

    fn apply_preferences(&mut self, text: &str) {
        for (key, value) in text.lines().filter_map(|line| line.split_once('=')) {
            match key {
                "folder" if !value.is_empty() => self.folder = value.to_string(),
                "format" => {
                    if let Some(format) = Format::ALL.into_iter().find(|f| f.extension() == value) {
                        self.set_format(format);
                    }
                }
                "quality" => {
                    if let Some(quality) = Quality::ALL.into_iter().find(|q| q.label() == value) {
                        self.quality = quality;
                    }
                }
                "fps" => {
                    if let Some(fps) = Fps::ALL.into_iter().find(|f| f.label() == value) {
                        self.fps = fps;
                    }
                }
                "speed" => {
                    if let Ok(speed) = value.parse::<u32>()
                        && speed <= MOST_SPEED
                    {
                        self.extras.speed_limit = speed;
                        self.custom_speed = !SPEEDS.contains(&speed);
                    }
                }
                "subtitles" => self.extras.subtitles = value == "true",
                "chapters" => self.extras.chapters = value == "true",
                "sponsors" => self.extras.skip_sponsors = value == "true",
                "everything" => self.playlist = value == "true",
                "startup" => self.startup = value != "false",
                "splits" => {
                    if let Some(splits) = SPLITS.into_iter().find(|s| s.to_string() == value) {
                        self.splits = splits;
                    }
                }
                "at_once" => {
                    if let Ok(count) = value.parse::<u32>()
                        && count <= MOST_AT_ONCE
                    {
                        self.at_once = count;
                        self.custom_at_once = !AT_ONCE.contains(&count);
                    }
                }
                "audio" => {
                    if let Some(rate) = AUDIO_RATES.into_iter().find(|r| r.to_string() == value) {
                        self.extras.audio_kbps = rate;
                    }
                }
                "login" => {
                    if let Some(login) = LOGINS.into_iter().find(|&login| login == value) {
                        self.login = login;
                    }
                }
                "language" => words::choose(value),
                "video" => {
                    if let Some(format) = Format::ALL.into_iter().find(|f| f.extension() == value && !f.is_audio()) {
                        self.video_format = format;
                    }
                }
                "audio_format" => {
                    if let Some(format) = Format::ALL.into_iter().find(|f| f.extension() == value && f.is_audio()) {
                        self.audio_format = format;
                    }
                }
                _ => {}
            }
        }
    }

    /// Chooses the format, and remembers it as the video or audio one.
    fn set_format(&mut self, format: Format) {
        self.format = format;
        if format.is_audio() {
            self.audio_format = format;
        } else {
            self.video_format = format;
        }
    }

    /// Whether the link is a video or a page, which can be saved as video or as audio.
    fn has_kinds(&self) -> bool {
        !self.picture && !engine::is_torrent(&self.link) && !web::has_file_ending(&self.link)
    }

    /// The pop-up's "Video" or "Audio" button. The quality starts at the original.
    fn take_kind(&mut self, audio: bool) {
        self.kind = Some(audio);
        self.format = if audio { self.audio_format } else { self.video_format };
        self.quality = Quality::Original;
        self.fps = Fps::Original;
        self.extras.audio_kbps = engine::ORIGINAL_AUDIO;
    }

    fn load_preferences(&mut self) {
        if let Ok(text) = std::fs::read_to_string(platform::saved(&self.tools, "settings.txt")) {
            self.apply_preferences(&text);
        }
        self.saved_preferences = self.preferences();
    }

    fn save_preferences(&mut self) {
        let current = self.preferences();
        if current == self.saved_preferences {
            return;
        }
        if let Err(error) = std::fs::write(platform::saved(&self.tools, "settings.txt"), &current) {
            self.warn(&format!("{}\n{error}", tr("Could not save the settings:")));
        }
        // Remembered even after an error, so it is not retried every frame.
        self.saved_preferences = current;
    }

    /// The "Save settings" button. Changes are also saved on their own.
    fn save_settings_now(&mut self) {
        let current = self.preferences();
        match std::fs::write(platform::saved(&self.tools, "settings.txt"), &current) {
            Ok(()) => {
                self.saved_preferences = current.clone();
                self.confirmed_preferences = current;
            }
            Err(error) => self.warn(&format!("{}\n{error}", tr("Could not save the settings:"))),
        }
    }

    /// Shows a message in a pop-up.
    fn warn(&mut self, message: &str) {
        // A message with a name or an error in it is translated where it is put together.
        self.warning = Some(tr(message).to_string());
    }

    fn start(&mut self, ctx: &egui::Context) -> bool {
        if self.link.is_empty() {
            self.warn("Paste a link first.");
            return false;
        }
        let urls = vec![self.link.clone()];
        if let Some(bad) = urls.iter().find(|url| !engine::can_download(url)) {
            self.warn(&format!("{}\n{bad}", tr("Not a web or magnet link:")));
            return false;
        }
        if self.login == "None" && urls.iter().any(|url| engine::is_story(url)) {
            self.warn(
                "Instagram stories need a login.\n\nSign in to Instagram in Firefox, \
                 then choose \"firefox\" under Login. Or choose \"cookies.txt file\".",
            );
            return false;
        }
        // Torrents have no clip and no login.
        let torrent = engine::is_torrent(&self.link);
        let (from, to) = if self.picture || torrent {
            (String::new(), String::new())
        } else {
            (clip_text(&self.clip_start), clip_text(&self.clip_end))
        };
        let clip = match engine::parse_clip(&from, &to) {
            Ok(clip) => clip,
            Err(message) => {
                self.warn(&message);
                return false;
            }
        };
        let not_before = match schedule::start_time(&self.start_at) {
            Ok(time) => time,
            Err(_) => {
                let message = "{} is not a time. Use 24-hour hh:mm, such as 23:30.";
                self.warn(&fill(message, &[self.start_at.trim()]));
                return false;
            }
        };
        let mut cookie_file = PathBuf::new();
        if self.login == "cookies.txt file" && !torrent {
            let Some(path) = rfd::FileDialog::new()
                .set_title("Choose cookies.txt")
                .add_filter("Text files", &["txt"])
                .pick_file()
            else {
                return false;
            };
            cookie_file = path;
        }
        let settings = Settings {
            folder: PathBuf::from(&self.folder),
            quality: self.quality,
            format: self.format,
            fps: self.fps,
            parts: if self.has_kinds() { PARTS } else { self.splits },
            extras: self.extras,
            playlist: self.playlist,
            login: if torrent { "None" } else { self.login }.to_string(),
            cookie_file,
            clip,
        };
        let url = self.link.clone();
        let id = self.add_item(url.clone(), Status::Queued);
        if self.browser_link.as_ref() == Some(&url) {
            self.mark_from_browser(id);
            self.browser_link = None;
        }
        self.queue.push_back(Job { progress: 0.0, id, url, settings, session: None, not_before });
        self.link.clear();
        self.start_at.clear();
        self.run_next(ctx);
        self.flight = Some((Instant::now(), None, false));
        true
    }

    /// Whether another download would have to wait.
    fn is_full(&self) -> bool {
        self.updating.is_some() || (self.at_once > 0 && self.active.len() >= self.at_once as usize)
    }

    /// Starts waiting downloads for as long as there is room.
    fn run_next(&mut self, ctx: &egui::Context) {
        while !self.is_full() {
            // The first one that is due; later times wait without blocking others.
            // The same link twice at once would write over its own files.
            let now = history::now();
            let due = self.queue.iter().position(|job| {
                job.not_before <= now && self.active.iter().all(|other| other.job.url != job.url)
            });
            let Some(job) = due.and_then(|index| self.queue.remove(index)) else {
                return;
            };
            if let Some(item) = self.items.iter_mut().find(|item| item.id == job.id) {
                item.status = Status::Active;
            }
            let status = if job.settings.clip.is_some() {
                "Cutting clip, this can take a while..."
            } else {
                "Starting..."
            };
            let tools = self.tools.clone();
            let Job { url, settings, session, .. } = job.clone();
            let (events, cancel) = spawn(ctx, move |cancel, emit| match session {
                Some(session) => engine::download_caught(&session, &settings, cancel, emit),
                None => engine::download(&tools, &[url], &settings, cancel, emit),
            });
            self.active.push(Running {
                job,
                events,
                cancel,
                progress: 0.0,
                status: status.into(),
                pausing: false,
            });
        }
    }

    /// Stops a running download but keeps what has arrived.
    fn pause(&mut self, id: u64) {
        if let Some(running) = self.active.iter_mut().find(|running| running.job.id == id) {
            running.pausing = true;
            running.cancel.store(true, Ordering::Relaxed);
        }
    }

    fn resume(&mut self, ctx: &egui::Context, id: u64) {
        let Some(index) = self.paused.iter().position(|job| job.id == id) else { return };
        let job = self.paused.remove(index);
        if let Some(item) = self.items.iter_mut().find(|item| item.id == id) {
            item.status = Status::Queued;
        }
        // Ahead of the others, as it was started first.
        self.queue.push_front(job);
        self.run_next(ctx);
    }

    /// Shows links and takes over downloads that arrive from the browser extension.
    fn check_browser(&mut self, ctx: &egui::Context) {
        let Some(requests) = &self.browser else { return };
        for request in requests.try_iter().collect::<Vec<_>>() {
            self.extension_seen = true;
            match request {
                bridge::Request::Show => {
                    ctx.send_viewport_cmd(egui::ViewportCommand::Minimized(false));
                    ctx.send_viewport_cmd(egui::ViewportCommand::Focus);
                }
                bridge::Request::Link(link) => {
                    self.browser_link = Some(link.clone());
                    self.offer(link);
                    self.view = View::Download;
                    ctx.send_viewport_cmd(egui::ViewportCommand::Minimized(false));
                    ctx.send_viewport_cmd(egui::ViewportCommand::Focus);
                }
                bridge::Request::Download(session) => {
                    // Videos and pictures go straight to the list. Other files are
                    // asked about, where they can be split differently.
                    if engine::is_media_name(&session.file_name()) {
                        self.take_download(ctx, session);
                    } else {
                        self.offered.push_back(session);
                    }
                    ctx.send_viewport_cmd(egui::ViewportCommand::Minimized(false));
                    ctx.send_viewport_cmd(egui::ViewportCommand::Focus);
                }
            }
        }
    }

    fn mark_from_browser(&mut self, id: u64) {
        if let Some(item) = self.items.iter_mut().find(|item| item.id == id) {
            item.browser = true;
        }
    }

    /// Queues a file the browser was about to download.
    fn take_download(&mut self, ctx: &egui::Context, session: bridge::Session) {
        let settings = Settings {
            folder: PathBuf::from(&self.folder),
            quality: self.quality,
            format: self.format,
            fps: self.fps,
            parts: self.splits,
            extras: self.extras,
            playlist: false,
            login: "None".to_string(),
            cookie_file: PathBuf::new(),
            clip: None,
        };
        let url = session.url.clone();
        let id = self.add_item(url.clone(), Status::Queued);
        self.mark_from_browser(id);
        let page = &session.referer;
        if let Some(item) = self.item(id)
            && !page.chars().any(char::is_control)
        {
            item.page = page.clone();
        }
        let job = Job { progress: 0.0, id, url, settings, session: Some(session), not_before: 0 };
        self.queue.push_back(job);
        self.run_next(ctx);
        self.flight = Some((Instant::now(), None, false));
    }

    /// Takes an entry off the list. Its file is not touched.
    fn forget(&mut self, id: u64) {
        self.items.retain(|item| item.id != id);
        self.queue.retain(|job| job.id != id);
        self.paused.retain(|job| job.id != id);
        self.save();
    }

    /// "Delete" in a row's menu. Asks first if there is a file to lose.
    fn ask_delete(&mut self, id: u64) {
        let Some(item) = self.items.iter().find(|item| item.id == id) else { return };
        if item.path.as_ref().is_some_and(|path| path.exists()) {
            self.deleting = Some(id);
        } else {
            self.forget(id);
        }
    }

    /// Moves a download to the Recycle Bin and takes it off the list.
    fn delete_file(&mut self, id: u64) {
        let Some(path) = self.items.iter().find(|item| item.id == id).and_then(|item| item.path.clone())
        else {
            return;
        };
        // A torrent's entry can be a folder. Never one that holds the downloads folder.
        if path.is_dir() && std::path::Path::new(&self.folder).starts_with(&path) {
            self.warn("This is your downloads folder, so it was not deleted.");
            return;
        }
        match trash::delete(&path) {
            Ok(()) => self.forget(id),
            Err(error) => self.warn(&format!("{}\n{error}", tr("Could not delete the file:"))),
        }
    }

    /// Ctrl+V anywhere except in another text box replaces the link.
    fn take_paste(&mut self, ui: &egui::Ui, id: egui::Id) {
        if ui.memory(|memory| memory.focused().is_none_or(|focused| focused == id)) {
            let pasted = ui.input(|input| {
                input.events.iter().find_map(|event| match event {
                    egui::Event::Paste(text) => first_line(text),
                    _ => None,
                })
            });
            if let Some(link) = pasted {
                self.offer(link);
            }
        }
    }

    /// Takes a new link and, if it can be downloaded, asks how.
    fn offer(&mut self, link: String) {
        self.options_open = engine::can_download(&link);
        self.picture = engine::has_picture_name(&link);
        self.kind = None;
        self.checking = None;
        self.sizes.clear();
        if self.options_open && !engine::is_torrent(&link) {
            let (sender, receiver) = mpsc::channel();
            self.checking = Some(receiver);
            let (tools, url) = (self.tools.clone(), link.clone());
            let browser = (!matches!(self.login, "None" | "cookies.txt file")).then_some(self.login);
            thread::spawn(move || {
                let _ = sender.send(engine::picture_sizes(&tools, &url, browser));
            });
        }
        self.link = link;
    }

    fn add_item(&mut self, url: String, status: Status) -> u64 {
        let id = self.next_id;
        self.next_id += 1;
        self.items.push(Item {
            id,
            url,
            path: None,
            size: 0,
            status,
            added: history::now(),
            browser: false,
            page: String::new(),
        });
        id
    }

    fn item(&mut self, id: u64) -> Option<&mut Item> {
        self.items.iter_mut().find(|item| item.id == id)
    }

    /// Fills a download's entry with its first file. Playlists and carousels add more.
    fn add_file(&mut self, id: u64, path: PathBuf) {
        let size = size_on_disk(&path);
        let Some(item) = self.item(id) else { return };
        let (url, browser, page) = (item.url.clone(), item.browser, item.page.clone());
        if item.path.is_some() {
            // A resumed playlist reports its earlier files again.
            if self.items.iter().any(|other| other.path.as_ref() == Some(&path)) {
                return;
            }
            let id = self.add_item(url, Status::Completed);
            if let Some(extra) = self.item(id) {
                extra.browser = browser;
                extra.page = page;
                extra.path = Some(path);
                extra.size = size;
            }
        } else {
            item.path = Some(path);
            item.size = size;
        }
    }

    /// Records how a download ended. Returns whether it was paused.
    fn finish(&mut self, running: Running, result: &str) -> bool {
        let Running { mut job, progress, pausing, .. } = running;
        let id = job.id;
        let paused = pausing && result.starts_with("Cancelled");
        let has_file = self.item(id).is_some_and(|item| item.path.is_some());
        if paused {
            job.progress = progress;
            if let Some(item) = self.item(id) {
                item.status = Status::Paused;
            }
            self.paused.push(job);
            return true;
        }
        if !result.starts_with("Done") && !result.starts_with("Cancelled") && !has_file {
            // Kept for "Retry".
            self.paused.push(job);
        }
        // A page that only offered a list of files has downloaded nothing itself.
        if result.starts_with("Done") && !self.found.is_empty() && !has_file {
            self.items.retain(|item| item.id != id);
        }
        if let Some(item) = self.item(id) {
            item.status = if has_file || result.starts_with("Done") {
                Status::Completed
            } else if result.starts_with("Cancelled") {
                Status::Cancelled
            } else {
                Status::Failed
            };
            let done = item.status == Status::Completed;
            self.finished_unseen |= done;
        }
        self.save();
        false
    }

    fn save(&mut self) {
        if let Err(error) = history::save(&platform::saved(&self.tools, "history.tsv"), &self.items) {
            self.warn(&format!("{}\n{error}", tr("Could not save the download list:")));
        }
    }

    /// Asks GitHub, in the background, whether a newer release is out.
    fn check_release(&mut self, ctx: &egui::Context) {
        let (sender, receiver) = mpsc::channel();
        self.release_check = Some(receiver);
        let ctx = ctx.clone();
        thread::spawn(move || {
            let _ = sender.send(update::newer_release());
            ctx.request_repaint();
        });
    }

    fn receive(&mut self, ctx: &egui::Context) {
        if let Some(found) = self.release_check.as_ref().and_then(|check| check.try_recv().ok()) {
            self.release_check = None;
            self.new_version = found;
        }
        if let Some(updating) = &self.updating {
            let done = updating.try_iter().find_map(|event| match event {
                Event::Done(result) => Some(result),
                _ => None,
            });
            if let Some(result) = done {
                self.updating = None;
                self.warn(&result);
            }
        }
        let received: Vec<(u64, Event)> = self
            .active
            .iter()
            .flat_map(|running| running.events.try_iter().map(|event| (running.job.id, event)))
            .collect();
        for (id, event) in received {
            let Some(index) = self.active.iter().position(|running| running.job.id == id) else {
                continue;
            };
            match event {
                // The tools' messages are not shown.
                Event::Log(_) => {}
                Event::Amount(done, total) => {
                    self.amounts.insert(id, (done, total));
                }
                Event::Progress(percent, text) => {
                    self.active[index].progress = percent / 100.0;
                    self.active[index].status = text;
                }
                Event::File(path) => self.add_file(id, path),
                Event::Found(files) => {
                    for file in files {
                        if !self.found.contains(&file) {
                            self.found.push(file);
                        }
                    }
                    self.view = View::Download;
                }
                Event::Done(result) => {
                    let running = self.active.remove(index);
                    self.finish(running, &result);
                    self.run_next(ctx);
                }
            }
        }
    }

    /// The speed limit box, with a number beside it for "Custom".
    fn speed_box(&mut self, ui: &mut egui::Ui, salt: &str, width: f32) {
        ui.horizontal(|ui| {
            let shown = if self.custom_speed {
                tr("Custom").to_string()
            } else {
                speed_label(self.extras.speed_limit)
            };
            egui::ComboBox::from_id_salt(salt)
                .width(width)
                .selected_text(shown)
                .height(320.0)
                .show_ui(ui, |ui| {
                    for speed in SPEEDS {
                        let chosen = !self.custom_speed && self.extras.speed_limit == speed;
                        if ui.selectable_label(chosen, speed_label(speed)).clicked() {
                            self.extras.speed_limit = speed;
                            self.custom_speed = false;
                        }
                    }
                    if ui.selectable_label(self.custom_speed, tr("Custom")).clicked() {
                        self.custom_speed = true;
                        if self.extras.speed_limit == 0 {
                            self.extras.speed_limit = 1024;
                        }
                    }
                });
            if self.custom_speed {
                // Click to type a number, or drag it. 1024 KB/s is 1 MB/s.
                let number = egui::DragValue::new(&mut self.extras.speed_limit)
                    .range(1..=MOST_SPEED)
                    .speed(10.0)
                    .suffix(" KB/s");
                ui.add(number).on_hover_text(tr("Click and type the limit. 1024 KB/s is 1 MB/s."));
            }
        });
    }

    /// The "At a time" box, with a number beside it for "Custom".
    fn at_once_box(&mut self, ui: &mut egui::Ui, salt: &str) {
        ui.horizontal(|ui| {
            let shown = if self.custom_at_once {
                tr("Custom").to_string()
            } else {
                at_once_label(self.at_once)
            };
            egui::ComboBox::from_id_salt(salt)
                .width(190.0)
                .selected_text(shown)
                .height(320.0)
                .show_ui(ui, |ui| {
                    for count in AT_ONCE {
                        let chosen = !self.custom_at_once && self.at_once == count;
                        if ui.selectable_label(chosen, at_once_label(count)).clicked() {
                            self.at_once = count;
                            self.custom_at_once = false;
                        }
                    }
                    if ui.selectable_label(self.custom_at_once, tr("Custom")).clicked() {
                        self.custom_at_once = true;
                        // Starts just past the listed numbers.
                        if AT_ONCE.contains(&self.at_once) {
                            self.at_once = 6;
                        }
                    }
                });
            if self.custom_at_once {
                // Click to type a number, or drag it.
                ui.add(egui::DragValue::new(&mut self.at_once).range(1..=MOST_AT_ONCE).speed(0.1))
                    .on_hover_text(tr("Click and type how many files at once"));
            }
        });
    }

    /// A list of quality and frame rate together.
    fn quality_box(&mut self, ui: &mut egui::Ui, salt: &str) {
        egui::ComboBox::from_id_salt(salt)
            .width(190.0)
            .selected_text(tr(&self.quality.label_at(self.fps)))
            // Tall enough for every choice without scrolling.
            .height(480.0)
            .show_ui(ui, |ui| {
                for (quality, fps) in Quality::choices() {
                    let chosen = self.quality == quality && fps.is_none_or(|fps| self.fps == fps);
                    let label = quality.label_at(fps.unwrap_or(Fps::Original));
                    if ui.selectable_label(chosen, tr(&label)).clicked() {
                        self.quality = quality;
                        self.fps = fps.unwrap_or(self.fps);
                    }
                }
            });
    }

    /// The bitrate of an audio file. FLAC and WAV keep everything, so have none.
    fn audio_box(&mut self, ui: &mut egui::Ui, salt: &str, format: Format) {
        let label = |rate| match rate {
            engine::ORIGINAL_AUDIO => tr("Original").to_string(),
            rate => format!("{rate} kbps"),
        };
        let chosen = if self.extras.audio_kbps == 0 { 192 } else { self.extras.audio_kbps };
        ui.horizontal(|ui| {
            egui::ComboBox::from_id_salt(salt)
                .width(190.0)
                .selected_text(label(chosen))
                .show_ui(ui, |ui| {
                    for rate in AUDIO_RATES {
                        if ui.selectable_label(chosen == rate, label(rate)).clicked() {
                            self.extras.audio_kbps = rate;
                        }
                    }
                });
            if chosen == engine::ORIGINAL_AUDIO {
                return;
            }
            if matches!(format, Format::Flac | Format::Wav) {
                ui.label(tr("Lossless"));
            } else if format != Format::Mp3 {
                // A site's own AAC or Opus audio is kept without converting.
                ui.label(egui::RichText::new(tr("Used only if converting")).color(theme::muted()));
            }
        });
    }

    /// The large link box in the middle of the Download page.
    fn form(&mut self, ui: &mut egui::Ui) {
        ui.vertical_centered(|ui| {
            let heading = if self.view == View::Torrents {
                tr("PASTE A MAGNET OR TORRENT LINK")
            } else {
                tr("PASTE YOUR LINK HERE")
            };
            ui.label(egui::RichText::new(heading).size(22.0).strong());
        });
        ui.add_space(10.0);
        centred(ui, "link_row", |ui| {
            let id = egui::Id::unique("link");
            self.take_paste(ui, id);
            // A `&str` buffer can be selected and copied, but not typed into.
            ui.add(
                egui::TextEdit::singleline(&mut self.link.as_str())
                    .id(id)
                    .font(egui::FontId::proportional(17.0))
                    .margin(egui::Margin::symmetric(12, 9))
                    .desired_width(520.0),
            );
            // Torrents come from a link or from a file on this PC.
            if self.view == View::Torrents {
                if glass::button(ui, true, large(tr("Select .torrent file"))).clicked()
                    && let Some(path) = rfd::FileDialog::new()
                        .set_title(tr("Choose a torrent file"))
                        .add_filter(tr("Torrent files"), &["torrent"])
                        .pick_file()
                {
                    self.offer(path.to_string_lossy().into_owned());
                }
                return;
            }
            if glass::button(ui, true, large(tr("Paste"))).clicked() {
                ui.memory_mut(|memory| memory.request_focus(id));
                ui.ctx().send_viewport_cmd(egui::ViewportCommand::RequestPaste);
            }
            if glass::button(ui, true, large(tr("Clear"))).clicked() {
                self.link.clear();
            }
        });
    }

    /// Everything asked about a link before it is downloaded.
    fn options(&mut self, ui: &mut egui::Ui) {
        egui::Grid::new("options")
            .num_columns(2)
            .spacing([10.0, 10.0])
            .show(ui, |ui| {
                ui.label(tr("Save to"));
                ui.horizontal(|ui| {
                    ui.add(egui::TextEdit::singleline(&mut self.folder).desired_width(330.0));
                    if glass::button(ui, true, egui::Button::new(tr("Browse"))).clicked()
                        && let Some(path) = rfd::FileDialog::new().pick_folder()
                    {
                        self.folder = path.to_string_lossy().into_owned();
                    }
                });
                ui.end_row();

                if engine::is_torrent(&self.link) {
                    ui.label(tr("Start at"));
                    ui.add(
                        egui::TextEdit::singleline(&mut self.start_at)
                            .desired_width(70.0)
                            .hint_text("hh:mm"),
                    );
                    ui.end_row();
                    return;
                }

                // A file is simply downloaded, so the video choices are left out.
                if web::has_file_ending(&self.link) {
                    ui.label(tr("Start at"));
                    ui.add(
                        egui::TextEdit::singleline(&mut self.start_at)
                            .desired_width(70.0)
                            .hint_text("hh:mm"),
                    );
                    ui.end_row();
                    return;
                }

                // A picture is saved as it is; only Instagram may want a login.
                if self.picture {
                    ui.label(tr("Size"));
                    ui.label(match self.sizes.as_slice() {
                        [] if self.checking.is_some() => tr("Reading...").to_string(),
                        [] => tr("Not known").to_string(),
                        [size] => size.clone(),
                        sizes => fill("{} pictures: {}", &[&sizes.len().to_string(), &sizes.join(", ")]),
                    });
                    ui.end_row();

                    ui.label(tr("Login"));
                    ui.horizontal(|ui| {
                        egui::ComboBox::from_id_salt("picture_login")
                            .selected_text(login_label(self.login))
                            .show_ui(ui, |ui| {
                                for login in LOGINS {
                                    ui.selectable_value(&mut self.login, login, login_label(login));
                                }
                            });
                        ui.label(tr("Start at"));
                        ui.add(
                            egui::TextEdit::singleline(&mut self.start_at)
                                .desired_width(70.0)
                                .hint_text("hh:mm"),
                        );
                    });
                    ui.end_row();
                    return;
                }

                if let Some(audio) = self.kind.filter(|_| self.has_kinds()) {
                    let original = if audio {
                        ui.label(tr("Audio quality"));
                        self.audio_box(ui, "audio", self.format);
                        self.extras.audio_kbps == engine::ORIGINAL_AUDIO
                    } else {
                        ui.label(tr("Quality"));
                        self.quality_box(ui, "quality");
                        self.quality == Quality::Original
                    };
                    ui.end_row();

                    if original {
                        ui.label("");
                        let note = tr("Original keeps the file type the site uses.");
                        ui.label(egui::RichText::new(note).color(theme::muted()));
                    } else {
                        ui.label(tr("Format"));
                        egui::ComboBox::from_id_salt("format")
                            .selected_text(format_label(self.format))
                            .height(320.0)
                            .show_ui(ui, |ui| {
                                for format in Format::ALL.into_iter().filter(|f| f.is_audio() == audio) {
                                    let chosen = self.format == format;
                                    if ui.selectable_label(chosen, format_label(format)).clicked() {
                                        self.set_format(format);
                                    }
                                }
                            });
                    }
                    ui.end_row();
                }

                ui.label("");
                ui.checkbox(
                    &mut self.playlist,
                    tr("Download everything: whole playlist, or all pictures on a page"),
                );
                ui.end_row();

                ui.label(tr("Clip"));
                ui.horizontal(|ui| {
                    ui.label(tr("Start"));
                    time_box(ui, "clip_start", &mut self.clip_start);
                    ui.label(tr("End"));
                    time_box(ui, "clip_end", &mut self.clip_end);
                    ui.label(tr("e.g. 01:30 (empty = full video)"));
                });
                ui.end_row();

                ui.label(tr("Login"));
                ui.horizontal(|ui| {
                    egui::ComboBox::from_id_salt("login")
                        .selected_text(login_label(self.login))
                        .show_ui(ui, |ui| {
                            for login in LOGINS {
                                ui.selectable_value(&mut self.login, login, login_label(login));
                            }
                        });
                    ui.label(tr("Start at"));
                    ui.add(
                        egui::TextEdit::singleline(&mut self.start_at)
                            .desired_width(70.0)
                            .hint_text("hh:mm"),
                    );
                });
                ui.end_row();
            });
        // Only files and torrents have advanced settings, not videos or pictures.
        if engine::is_torrent(&self.link) || web::has_file_ending(&self.link) {
            ui.add_space(8.0);
            self.advanced_bar(ui, !engine::is_torrent(&self.link));
        }
    }

    /// A bar across the pop-up which opens and closes the advanced settings.
    /// `splits` is left out for torrents, which already take pieces from many computers.
    fn advanced_bar(&mut self, ui: &mut egui::Ui, splits: bool) {
        let id = ui.scope_id().with("advanced_open");
        let mut open: bool = ui.data(|data| data.get_temp(id)).unwrap_or(false);
        let arrow = if open { "\u{25bc}" } else { "\u{25ba}" };
        let label = format!("{arrow}  {}", tr("Advanced"));
        let bar = theme::primary(&label)
            .right_text("")
            .min_size(egui::vec2(ui.available_width(), 34.0));
        if glass::button(ui, true, bar).clicked() {
            open = !open;
            ui.data_mut(|data| data.insert_temp(id, open));
        }
        if open {
            ui.add_space(8.0);
            self.advanced(ui, splits);
        }
    }

    fn advanced(&mut self, ui: &mut egui::Ui, splits: bool) {
        egui::Grid::new("advanced")
            .num_columns(2)
            .spacing([10.0, 10.0])
            .show(ui, |ui| {
                ui.label(tr("Download speed"));
                self.speed_box(ui, "speed", 140.0);
                ui.end_row();
                if splits {
                    let name = |count: u32| match count {
                        1 => tr("No split").to_string(),
                        many => many.to_string(),
                    };
                    ui.label(tr("Split"));
                    egui::ComboBox::from_id_salt("splits")
                        .width(140.0)
                        .selected_text(name(self.splits))
                        .show_ui(ui, |ui| {
                            for count in SPLITS {
                                ui.selectable_value(&mut self.splits, count, name(count));
                            }
                        });
                    ui.end_row();
                }
            });
    }
}

/// A taller button, to match the large link box.
fn large(text: &str) -> egui::Button<'_> {
    egui::Button::new(text).min_size(egui::vec2(70.0, 38.0))
}

/// A row in the middle of the panel. Its width is only known once drawn, so the
/// width from the frame before is used.
fn centred(ui: &mut egui::Ui, salt: &str, content: impl FnOnce(&mut egui::Ui)) {
    let id = ui.scope_id().with(salt);
    let width: f32 = ui.data(|data| data.get_temp(id)).unwrap_or(0.0);
    ui.horizontal(|ui| {
        ui.add_space(((ui.available_width() - width) / 2.0).max(0.0));
        let used = ui.scope(content).response.rect.width();
        if (used - width).abs() > 0.5 {
            ui.data_mut(|data| data.insert_temp(id, used));
            ui.ctx().request_repaint();
        }
    });
}

/// The size of a file, or of everything inside a folder.
fn size_on_disk(path: &std::path::Path) -> u64 {
    match std::fs::read_dir(path) {
        Ok(entries) => entries.flatten().map(|entry| size_on_disk(&entry.path())).sum(),
        Err(_) => std::fs::metadata(path).map_or(0, |data| data.len()),
    }
}

/// The first line with text in it, so a paste can never add a second line.
fn first_line(text: &str) -> Option<String> {
    text.lines()
        .map(str::trim)
        .find(|line| !line.is_empty())
        .map(String::from)
}

fn main() -> eframe::Result {
    if host::run() {
        return Ok(());
    }
    let background = std::env::args().any(|argument| argument == host::BACKGROUND);
    if host::already_open(background) {
        return Ok(());
    }
    let options = eframe::NativeOptions {
        viewport: egui::ViewportBuilder::default()
            // No Windows title bar: the app draws its own, over its background.
            .with_decorations(false)
            .with_icon(egui::IconData {
                rgba: LOGO.to_vec(),
                width: 256,
                height: 256,
            })
            .with_inner_size([1100.0, 720.0])
            .with_min_inner_size([1040.0, 660.0]),
        ..Default::default()
    };
    eframe::run_native(
        "Tessa Downloader",
        options,
        Box::new(move |context| {
            theme::apply(&context.egui_ctx);
            let mut app = App::new();
            theme::select(&context.egui_ctx, app.theme);
            app.applied_theme = app.theme;
            theme::title_bar(context);
            let ctx = context.egui_ctx.clone();
            host::register(platform::saved(&app.tools, "").as_path());
            host::set_startup(app.startup);
            if background {
                // The window is not on screen yet, and showing it would undo this.
                app.minimise_at = Some(Instant::now() + std::time::Duration::from_millis(700));
            }
            app.check_release(&context.egui_ctx);
            app.browser = bridge::listen(bridge::PORT, web::can_fetch, move || ctx.request_repaint());
            Ok(Box::new(app))
        }),
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn video_or_audio_starts_at_the_original() {
        let mut app = App::new();
        app.link = "https://youtu.be/a".into();
        app.picture = false;
        assert!(app.has_kinds());
        app.set_format(Format::Mkv);
        app.set_format(Format::Flac);
        app.quality = Quality::P720;
        app.take_kind(false);
        assert_eq!((app.format, app.quality), (Format::Mkv, Quality::Original));
        app.take_kind(true);
        assert_eq!((app.format, app.extras.audio_kbps), (Format::Flac, engine::ORIGINAL_AUDIO));
        app.link = "https://site.test/a.zip".into();
        assert!(!app.has_kinds());
    }

    #[test]
    fn preferences_come_back() {
        let mut first = App::new();
        first.folder = r"C:\a=b".into();
        first.format = Format::Flac;
        first.quality = Quality::P720;
        first.video_format = Format::Webm;
        first.audio_format = Format::Opus;
        first.fps = Fps::F30;
        first.extras = Extras { speed_limit: 1024, subtitles: true, chapters: true, skip_sponsors: true, audio_kbps: 320 };
        first.login = "firefox";
        words::choose("ta");
        let mut second = App::new();
        let saved = first.preferences();
        words::choose("en");
        second.apply_preferences(&saved);
        assert_eq!(second.preferences(), saved);
        words::choose("en");
    }

    #[test]
    fn a_clip_time_fills_from_the_left() {
        let mut digits = String::new();
        assert_eq!(clip_text(&digits), "");
        for (typed, shown) in [("0", "00:00"), ("1", "01:00"), ("3", "01:30"), ("5", "01:35")] {
            type_digits(&mut digits, typed);
            assert_eq!(clip_text(&digits), shown);
        }
        type_digits(&mut digits, "9");
        assert_eq!(digits, "0135");
        digits.pop();
        assert_eq!(clip_text(&digits), "01:30");
    }

    /// Stands in for a running download, so that nothing is really started.
    fn pretend(app: &mut App, job: Job) -> mpsc::Sender<Event> {
        let (sender, events) = mpsc::channel();
        let cancel = Arc::default();
        let running = Running { job, events, cancel, progress: 0.0, status: String::new(), pausing: false };
        app.active.push(running);
        sender
    }

    /// Fills the only place, so that whatever is added has to wait.
    fn occupy(app: &mut App) -> mpsc::Sender<Event> {
        app.at_once = 1;
        let settings = Settings {
            folder: PathBuf::new(),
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
        let url = "https://site.test/other".to_string();
        let job = Job { progress: 0.0, id: 1000, url, settings, session: None, not_before: 0 };
        pretend(app, job)
    }

    /// Moves the waiting download into the running ones, as if it had started.
    fn begin(app: &mut App) -> mpsc::Sender<Event> {
        app.active.clear();
        let job = app.queue.pop_front().unwrap();
        app.items[0].status = Status::Active;
        pretend(app, job)
    }

    #[test]
    fn delete_asks_first_and_spares_the_downloads_folder() {
        let mut app = App::new();
        app.items.clear();
        app.tools = std::env::temp_dir().join(format!("tessa-delete-{}", std::process::id()));
        std::fs::create_dir_all(app.tools.join("Downloads")).unwrap();
        app.folder = app.tools.join("Downloads").to_string_lossy().into_owned();

        // Nothing on disk, so it just goes.
        let id = app.add_item("https://youtu.be/a".into(), Status::Failed);
        app.ask_delete(id);
        assert!(app.items.is_empty() && app.deleting.is_none());

        let id = app.add_item("magnet:?x".into(), Status::Completed);
        app.items[0].path = Some(app.tools.clone());
        app.ask_delete(id);
        assert_eq!(app.deleting, Some(id));
        app.delete_file(id);
        assert!(app.tools.exists() && app.items.len() == 1 && app.warning.is_some());
        std::fs::remove_dir_all(&app.tools).unwrap();
    }

    #[test]
    #[ignore = "puts a small test file in the Recycle Bin"]
    fn real_delete() {
        let mut app = App::new();
        app.items.clear();
        app.tools = std::env::temp_dir().join(format!("tessa-bin-{}", std::process::id()));
        std::fs::create_dir_all(&app.tools).unwrap();
        let file = app.tools.join("tessa delete test.txt");
        std::fs::write(&file, "test").unwrap();
        let id = app.add_item("https://youtu.be/a".into(), Status::Completed);
        app.items[0].path = Some(file.clone());
        app.delete_file(id);
        assert!(!file.exists() && app.items.is_empty() && app.warning.is_none());
        std::fs::remove_dir_all(&app.tools).unwrap();
    }

    #[test]
    fn a_finished_download_leaves_a_dot() {
        let (ctx, mut app) = (egui::Context::default(), App::new());
        app.items.clear();
        app.tools = std::env::temp_dir().join(format!("tessa-dot-{}", std::process::id()));
        std::fs::create_dir_all(&app.tools).unwrap();
        let _other = occupy(&mut app);
        app.login = "None";
        app.link = "https://youtu.be/a".into();
        assert!(app.start(&ctx) && !app.finished_unseen);
        let sender = begin(&mut app);
        sender.send(Event::Done("Done.".into())).unwrap();
        app.receive(&ctx);
        assert!(app.finished_unseen);
        std::fs::remove_dir_all(&app.tools).unwrap();
    }

    #[test]
    fn a_custom_speed_comes_back() {
        let mut app = App::new();
        app.apply_preferences("speed=300\n");
        assert!(app.extras.speed_limit == 300 && app.custom_speed);
        app.apply_preferences("speed=1024\n");
        assert!(app.extras.speed_limit == 1024 && !app.custom_speed);
        app.apply_preferences("speed=99999999\n");
        assert_eq!(app.extras.speed_limit, 1024);
    }

    #[test]
    fn a_custom_number_at_a_time_comes_back() {
        let mut app = App::new();
        app.apply_preferences("at_once=8\n");
        assert!(app.at_once == 8 && app.custom_at_once);
        app.apply_preferences("at_once=3\n");
        assert!(app.at_once == 3 && !app.custom_at_once);
        app.apply_preferences("at_once=999\n");
        assert_eq!(app.at_once, 3);
    }

    #[test]
    fn several_downloads_run_together_up_to_the_limit() {
        let (ctx, mut app) = (egui::Context::default(), App::new());
        app.items.clear();
        app.login = "None";
        // Missing tools, so each "download" fails at once without the network.
        app.tools = std::env::temp_dir().join(format!("tessa-many-{}", std::process::id()));
        app.at_once = 2;
        for name in ["a", "b", "c", "a"] {
            app.link = format!("ftp://site.test/{name}");
            assert!(app.start(&ctx));
        }
        assert_eq!((app.active.len(), app.queue.len()), (2, 2));
        // With no limit everything starts, except a link that is already running.
        app.at_once = 0;
        app.run_next(&ctx);
        assert_eq!((app.active.len(), app.queue.len()), (3, 1));
    }

    #[test]
    fn a_second_download_waits_its_turn() {
        let (ctx, mut app) = (egui::Context::default(), App::new());
        app.items.clear();
        app.login = "None";
        let _other = occupy(&mut app);
        app.link = "https://youtu.be/a".into();
        assert!(app.start(&ctx));
        assert_eq!(app.queue.len(), 1);
        assert_eq!(app.items[0].status, Status::Queued);
        assert!(app.link.is_empty());
        assert!(app.flight.is_some());
    }

    #[test]
    fn a_scheduled_download_waits_for_its_time() {
        let (ctx, mut app) = (egui::Context::default(), App::new());
        app.items.clear();
        app.login = "None";
        app.link = "https://youtu.be/a".into();
        app.start_at = "12:00".into();
        let _other = occupy(&mut app);
        assert!(app.start(&ctx));
        assert!(app.queue[0].not_before > 0 && app.start_at.is_empty());
        app.queue[0].not_before = history::now() + 3600;
        app.active.clear();
        app.run_next(&ctx);
        assert_eq!(app.queue.len(), 1);
        assert!(app.active.is_empty());
    }

    #[test]
    fn a_paused_download_can_be_resumed() {
        let (ctx, mut app) = (egui::Context::default(), App::new());
        app.items.clear();
        app.login = "None";
        app.tools = std::env::temp_dir().join(format!("tessa-pause-{}", std::process::id()));
        std::fs::create_dir_all(&app.tools).unwrap();
        let _other = occupy(&mut app);
        app.link = "https://youtu.be/a".into();
        assert!(app.start(&ctx));
        let sender = begin(&mut app);
        app.active[0].progress = 0.4;

        app.pause(app.items[0].id);
        sender.send(Event::Done("Cancelled.".into())).unwrap();
        app.receive(&ctx);
        assert_eq!(app.items[0].status, Status::Paused);
        assert_eq!((app.paused.len(), app.paused[0].progress), (1, 0.4));
        assert!(app.active.is_empty());

        // Resuming while another download runs puts it back at the front.
        let _other = occupy(&mut app);
        app.resume(&ctx, app.items[0].id);
        assert_eq!(app.items[0].status, Status::Queued);
        assert_eq!((app.queue.len(), app.paused.len()), (1, 0));
        std::fs::remove_dir_all(&app.tools).unwrap();
    }

    #[test]
    fn a_failed_download_can_be_retried() {
        let (ctx, mut app) = (egui::Context::default(), App::new());
        app.items.clear();
        app.login = "None";
        app.tools = std::env::temp_dir().join(format!("tessa-retry-{}", std::process::id()));
        std::fs::create_dir_all(&app.tools).unwrap();
        let _other = occupy(&mut app);
        app.link = "https://youtu.be/a".into();
        assert!(app.start(&ctx));
        let sender = begin(&mut app);
        sender.send(Event::Done("Finished: 1 of 1 link(s) had errors.".into())).unwrap();
        app.receive(&ctx);
        assert_eq!(app.items[0].status, Status::Failed);

        let _other = occupy(&mut app);
        app.resume(&ctx, app.items[0].id);
        assert_eq!(app.items[0].status, Status::Queued);
        assert_eq!(app.queue.len(), 1);
        std::fs::remove_dir_all(&app.tools).unwrap();
    }

    #[test]
    fn a_page_of_files_asks_which_one() {
        let (ctx, mut app) = (egui::Context::default(), App::new());
        app.items.clear();
        app.login = "None";
        app.tools = std::env::temp_dir().join(format!("tessa-found-{}", std::process::id()));
        std::fs::create_dir_all(&app.tools).unwrap();
        let _other = occupy(&mut app);
        app.link = "https://site.test/download".into();
        assert!(app.start(&ctx));
        let sender = begin(&mut app);
        sender.send(Event::Found(vec!["https://site.test/a.zip".into()])).unwrap();
        sender.send(Event::Done("Done: 1 link(s) downloaded.".into())).unwrap();
        app.receive(&ctx);
        assert_eq!(app.found.len(), 1);
        assert!(app.items.is_empty());
        std::fs::remove_dir_all(&app.tools).unwrap();
    }

    #[test]
    fn a_new_link_opens_the_options() {
        let mut app = App::new();
        app.offer("not a link".into());
        assert!(!app.options_open);
        app.offer("https://youtu.be/a".into());
        assert!(app.options_open && app.link == "https://youtu.be/a");
    }

    #[test]
    fn a_link_from_the_browser_is_marked() {
        let (ctx, mut app) = (egui::Context::default(), App::new());
        app.items.clear();
        app.login = "None";
        let _other = occupy(&mut app);
        app.browser_link = Some("https://youtu.be/a".into());
        app.link = "https://youtu.be/a".into();
        assert!(app.start(&ctx));
        app.link = "https://youtu.be/b".into();
        assert!(app.start(&ctx));
        assert!(app.items[0].browser && !app.items[1].browser);
    }

    #[test]
    fn folder_sizes_add_up() {
        let folder = std::env::temp_dir().join(format!("tessa-size-{}", std::process::id()));
        std::fs::create_dir_all(folder.join("inner")).unwrap();
        std::fs::write(folder.join("a"), [0; 3]).unwrap();
        std::fs::write(folder.join("inner").join("b"), [0; 4]).unwrap();
        assert_eq!(size_on_disk(&folder), 7);
        std::fs::remove_dir_all(folder).unwrap();
    }

    #[test]
    fn paste_keeps_one_line() {
        assert_eq!(first_line("\n  https://youtu.be/a \r\nmore"), Some("https://youtu.be/a".into()));
        assert_eq!(first_line(" \n "), None);
    }

    /// Draws one frame of the form with the given input.
    fn frame(ctx: &egui::Context, app: &mut App, event: egui::Event) {
        let input = egui::RawInput {
            events: vec![event],
            ..Default::default()
        };
        let _ = ctx.run_ui(input, |ui| app.form(ui));
    }

    #[test]
    fn link_box_takes_paste_but_not_typing() {
        let (ctx, mut app) = (egui::Context::default(), App::new());
        frame(&ctx, &mut app, egui::Event::Paste("https://youtu.be/a\nsecond".into()));
        assert_eq!(app.link, "https://youtu.be/a");

        ctx.memory_mut(|memory| memory.request_focus(egui::Id::unique("link")));
        frame(&ctx, &mut app, egui::Event::Text("xyz".into()));
        frame(&ctx, &mut app, egui::Event::Text("xyz".into()));
        assert_eq!(app.link, "https://youtu.be/a");

        frame(&ctx, &mut app, egui::Event::Paste("https://youtu.be/b".into()));
        assert_eq!(app.link, "https://youtu.be/b");
    }

    #[test]
    fn a_clip_box_takes_digits_from_the_keyboard() {
        let ctx = egui::Context::default();
        let mut digits = String::new();
        let send = |events: Vec<egui::Event>, digits: &mut String| {
            let input = egui::RawInput { events, ..Default::default() };
            let mut output = ctx.run_ui(input, |ui| time_box(ui, "box", digits));
            output.textures_delta.clear();
        };
        send(Vec::new(), &mut digits);
        ctx.memory_mut(|memory| memory.request_focus(egui::Id::unique("box")));
        send(Vec::new(), &mut digits);
        for typed in ["0", "1", "x", "3"] {
            send(vec![egui::Event::Text(typed.into())], &mut digits);
        }
        assert_eq!(clip_text(&digits), "01:30");
        let backspace = egui::Event::Key {
            key: egui::Key::Backspace,
            physical_key: None,
            pressed: true,
            repeat: false,
            modifiers: egui::Modifiers::NONE,
        };
        send(vec![backspace], &mut digits);
        assert_eq!(clip_text(&digits), "01:00");
        send(vec![egui::Event::Paste("45 minutes".into())], &mut digits);
        assert_eq!(clip_text(&digits), "01:45");
    }

    /// Three real downloads at once must all finish. Needs TOOLS_DIR and OUT_DIR_TEST.
    #[test]
    #[ignore]
    fn real_together() {
        let ctx = egui::Context::default();
        let mut app = App::new();
        app.tools = PathBuf::from(std::env::var("TOOLS_DIR").unwrap());
        // The test's list must not replace the real history beside the tools.
        let list = app.tools.join("history.tsv");
        let before = std::fs::read(&list).ok();
        app.items.clear();
        app.login = "None";
        app.at_once = 3;
        app.format = Format::Mp4;
        app.quality = Quality::P360;
        app.playlist = false;
        app.folder = std::env::var("OUT_DIR_TEST").unwrap() + "\\together";
        for url in [
            "https://www.youtube.com/watch?v=jNQXAC9IVRw",
            "https://www.w3schools.com/html/img_chania.jpg",
            "https://github.com/aria2/aria2/releases/download/release-1.37.0/aria2-1.37.0-win-64bit-build1.zip",
        ] {
            app.link = url.into();
            app.picture = false;
            assert!(app.start(&ctx));
        }
        assert_eq!(app.active.len(), 3);
        while !app.active.is_empty() {
            thread::sleep(std::time::Duration::from_millis(100));
            app.receive(&ctx);
        }
        match before {
            Some(bytes) => std::fs::write(&list, bytes).unwrap(),
            None => drop(std::fs::remove_file(&list)),
        }
        for item in &app.items {
            println!("{:?} {} bytes {}", item.status, item.size, item.name());
            assert_eq!(item.status, Status::Completed);
            assert!(item.size > 0);
        }
    }

    /// A real download must end up in the list and in history.tsv.
    #[test]
    #[ignore]
    fn real_list_entry() {
        let ctx = egui::Context::default();
        let mut app = App::new();
        app.tools = PathBuf::from(std::env::var("TOOLS_DIR").unwrap());
        app.items.clear();
        app.folder = std::env::var("OUT_DIR_TEST").unwrap() + "\\app";
        app.link = "https://www.youtube.com/watch?v=jNQXAC9IVRw".into();
        assert!(app.start(&ctx));
        while !app.active.is_empty() {
            thread::sleep(std::time::Duration::from_millis(100));
            app.receive(&ctx);
        }
        assert_eq!(app.items.len(), 1);
        let item = &app.items[0];
        println!("{:?} {} bytes {}", item.status, item.size, item.name());
        assert_eq!(item.status, Status::Completed);
        assert!(item.size > 0);
        assert_eq!(history::load(&app.tools.join("history.tsv")).len(), 1);
    }
}
