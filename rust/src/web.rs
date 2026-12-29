//! Finds videos, files and pictures in ordinary web pages.

use std::io::Read;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::Duration;

use url::Url;

use crate::bridge::Session;
use crate::engine::Event;
use crate::net::{self, Identity};

const MAX_PICTURES: usize = 100;
/// Largest page or picture taken.
const LARGEST: u64 = 100 << 20;
/// Smaller files found among a page's pictures are icons and spacers.
const SMALLEST: usize = 5 * 1024;

#[derive(Debug, PartialEq)]
pub enum Link {
    Picture,
    Torrent,
    /// Something to save as it is: an archive, installer, document and so on.
    File,
    /// A web page, video or sound, which yt-dlp handles.
    Page,
}

fn link_kind(content_type: &str) -> Link {
    let kind = content_type.split(';').next().unwrap_or("").trim().to_ascii_lowercase();
    if kind == "application/x-bittorrent" {
        Link::Torrent
    } else if extension(&kind).is_some() {
        Link::Picture
    } else if kind.is_empty()
        || ["text/html", "application/xhtml", "video/", "audio/", "mpegurl", "dash+xml"]
            .iter()
            .any(|media| kind.contains(media))
    {
        Link::Page
    } else {
        Link::File
    }
}

/// Asks the server for the type of a link without downloading it.
pub fn probe(url: &str) -> Link {
    let is_torrent_name = Url::parse(url).is_ok_and(|url| url.path().to_ascii_lowercase().ends_with(".torrent"));
    if is_torrent_name {
        return Link::Torrent;
    }
    // One byte is asked for: enough to learn the type.
    let limit = Some(Duration::from_secs(15));
    match net::get(url, &Identity::default(), Some((0, Some(0))), limit) {
        Ok(reply) if matches!(reply.status, 200 | 206) => link_kind(reply.header("content-type")),
        _ => Link::Page,
    }
}

/// What a download taken from the browser brings along.
pub fn identity(session: &Session) -> Identity {
    Identity {
        cookies: session.cookies.clone(),
        referer: session.referer.clone(),
        agent: session.agent.clone(),
    }
}

/// Whether the server gives this program the file, not an error or a sign-in page.
pub fn can_fetch(session: &Session) -> bool {
    let limit = Some(Duration::from_secs(10));
    net::get(&session.url, &identity(session), Some((0, Some(0))), limit).is_ok_and(|reply| {
        matches!(reply.status, 200 | 206)
            && !reply.header("content-type").to_ascii_lowercase().contains("text/html")
    })
}

struct Response {
    content_type: String,
    /// The address after redirects.
    url: String,
    body: Vec<u8>,
}

fn fetch(url: &str, cookie_file: Option<&Path>) -> Result<Response, String> {
    let identity = Identity::from_cookie_file(cookie_file);
    let reply = net::get(url, &identity, None, Some(Duration::from_secs(60)))?;
    if reply.status >= 300 {
        return Err(format!("The server answered {}.", reply.status));
    }
    let content_type = reply.header("content-type").to_ascii_lowercase();
    let url = reply.url;
    let mut body = Vec::new();
    reply.body.take(LARGEST + 1).read_to_end(&mut body).map_err(|e| e.to_string())?;
    if body.len() as u64 > LARGEST {
        return Err("The page or picture is too large.".to_string());
    }
    Ok(Response { content_type, url, body })
}

/// The file extension for a picture type. SVG is left out as it can carry scripts.
fn extension(content_type: &str) -> Option<&'static str> {
    Some(match content_type.split(';').next()?.trim() {
        "image/jpeg" => "jpg",
        "image/png" => "png",
        "image/gif" => "gif",
        "image/webp" => "webp",
        "image/bmp" => "bmp",
        "image/avif" => "avif",
        _ => return None,
    })
}

/// The value of one attribute inside a tag such as `<img src="a.jpg">`.
fn attribute(tag: &str, name: &str) -> Option<String> {
    let lower = tag.to_ascii_lowercase();
    let mut from = 0;
    while let Some(found) = lower[from..].find(name) {
        let at = from + found;
        from = at + name.len();
        if !lower[..at].ends_with(|c: char| c.is_ascii_whitespace()) {
            continue;
        }
        let Some(value) = tag[from..].trim_start().strip_prefix('=') else {
            continue;
        };
        let value = value.trim_start();
        let value = match value.chars().next()? {
            quote @ ('"' | '\'') => value[1..].split(quote).next()?,
            _ => value.split(|c: char| c.is_ascii_whitespace() || c == '>').next()?,
        };
        return Some(value.replace("&amp;", "&"));
    }
    None
}

fn tags<'a>(html: &'a str, start: &str) -> Vec<&'a str> {
    // ASCII lowercasing keeps every byte position, so indexes match `html`.
    let lower = html.to_ascii_lowercase();
    lower
        .match_indices(start)
        .map(|(at, _)| {
            let end = lower[at..].find('>').map_or(html.len(), |end| at + end + 1);
            &html[at..end]
        })
        .collect()
}

/// The page's main picture, or with `all` every picture on it.
fn pictures(html: &str, base: &str, all: bool) -> Vec<String> {
    let mut found: Vec<String> = tags(html, "<meta")
        .into_iter()
        .filter(|tag| {
            attribute(tag, "property")
                .or_else(|| attribute(tag, "name"))
                .is_some_and(|key| matches!(key.as_str(), "og:image" | "twitter:image"))
        })
        .filter_map(|tag| attribute(tag, "content"))
        .take(if all { MAX_PICTURES } else { 1 })
        .collect();
    if all || found.is_empty() {
        let images = tags(html, "<img").into_iter().filter_map(|tag| {
            // The last "srcset" entry is normally the largest.
            attribute(tag, "srcset")
                .and_then(|set| set.split(", ").last()?.split_whitespace().next().map(String::from))
                .or_else(|| attribute(tag, "data-src"))
                .or_else(|| attribute(tag, "src"))
        });
        found.extend(images);
    }

    let base = Url::parse(base).ok();
    let mut unique: Vec<String> = Vec::new();
    for link in found {
        let full = base.as_ref().and_then(|base| base.join(link.trim()).ok());
        if let Some(full) = full
            && matches!(full.scheme(), "http" | "https")
            && !unique.contains(&full.to_string())
        {
            unique.push(full.to_string());
        }
    }
    unique.truncate(MAX_PICTURES);
    unique
}

/// Endings that mark a link as a file to download.
const FILE_ENDINGS: [&str; 28] = [
    "zip", "rar", "7z", "tar", "gz", "xz", "bz2", "zst", "exe", "msi", "msix", "apk", "iso", "img",
    "dmg", "pkg", "deb", "rpm", "appimage", "jar", "pdf", "epub", "doc", "docx", "xls", "xlsx",
    "ppt", "pptx",
];

/// Whether the address ends like a file's: an archive, installer, document...
pub fn has_file_ending(url: &str) -> bool {
    Url::parse(url).is_ok_and(|url| {
        url.path().rsplit_once('.').is_some_and(|(_, ending)| {
            FILE_ENDINGS.iter().any(|known| ending.eq_ignore_ascii_case(known))
        })
    })
}

/// The links on a page that lead to files.
fn file_links(html: &str, base: &str) -> Vec<String> {
    let base = Url::parse(base).ok();
    let mut found: Vec<String> = Vec::new();
    for tag in tags(html, "<a") {
        // "<a" also starts "<abbr", "<article" and others.
        if !tag[2..].starts_with(|c: char| c.is_ascii_whitespace()) {
            continue;
        }
        let link = attribute(tag, "href")
            .and_then(|href| base.as_ref().and_then(|base| base.join(href.trim()).ok()));
        let Some(link) = link else { continue };
        let is_file = link.path().rsplit_once('.').is_some_and(|(_, ending)| {
            FILE_ENDINGS.iter().any(|known| ending.eq_ignore_ascii_case(known))
        });
        if is_file
            && matches!(link.scheme(), "http" | "https" | "ftp")
            && !found.contains(&link.to_string())
        {
            found.push(link.to_string());
        }
    }
    found.truncate(MAX_PICTURES);
    found
}

/// The files offered by the web page at `url`.
pub fn page_files(url: &str, cookie_file: Option<&Path>) -> Vec<String> {
    match fetch(url, cookie_file) {
        Ok(page) if page.content_type.contains("html") => {
            file_links(&String::from_utf8_lossy(&page.body), &page.url)
        }
        _ => Vec::new(),
    }
}

/// Endings of a video file or of a stream's list of pieces.
const VIDEO_ENDINGS: [&str; 7] = ["mp4", "m4v", "webm", "mov", "mkv", "m3u8", "mpd"];
/// Embedded players looked into when a page shows no video itself.
const PLAYERS: usize = 5;

/// What a page says about the videos on it.
#[derive(Debug, Default)]
pub struct PageVideos {
    /// Addresses of videos, the likeliest first.
    pub links: Vec<String>,
    /// The page's title, to name the download after.
    pub title: String,
    /// Where the videos were found, which some servers ask to be told.
    pub referer: String,
}

fn is_video_address(url: &Url) -> bool {
    url.path().rsplit_once('.').is_some_and(|(_, ending)| {
        VIDEO_ENDINGS.iter().any(|known| ending.eq_ignore_ascii_case(known))
    })
}

/// Undoes the escaping that hides addresses inside scripts and attributes.
fn unescaped(html: &str) -> String {
    html.replace("\\/", "/")
        .replace("\\u002F", "/")
        .replace("\\u002f", "/")
        .replace("\\u0026", "&")
        .replace("&quot;", "\"")
        .replace("&#34;", "\"")
        .replace("&amp;", "&")
}

/// The video addresses in a page: what its tags play, then any other mentioned.
fn video_links(html: &str, base: &str) -> Vec<String> {
    let Ok(base) = Url::parse(base) else {
        return Vec::new();
    };
    let html = unescaped(html);
    let mut found: Vec<String> = Vec::new();
    let mut add = |link: &str, must_end: bool| {
        if let Ok(full) = base.join(link.trim())
            && matches!(full.scheme(), "http" | "https")
            && (!must_end || is_video_address(&full))
            && !found.contains(&full.to_string())
        {
            found.push(full.to_string());
        }
    };
    for start in ["<video", "<source"] {
        for tag in tags(&html, start) {
            if let Some(link) = attribute(tag, "src").or_else(|| attribute(tag, "data-src")) {
                add(&link, false);
            }
        }
    }
    for tag in tags(&html, "<meta") {
        let key = attribute(tag, "property").or_else(|| attribute(tag, "name"));
        let Some(content) = attribute(tag, "content") else {
            continue;
        };
        match key.as_deref() {
            Some("twitter:player:stream") => add(&content, false),
            // Often a player page instead, so it has to look like a video.
            Some("og:video" | "og:video:url" | "og:video:secure_url") => add(&content, true),
            _ => {}
        }
    }
    // Scripts and data: streams first, as they hold every quality.
    let words: Vec<&str> = html
        .split(|c: char| c.is_ascii_whitespace() || "\"'`<>(),".contains(c))
        .filter(|word| ["http://", "https://", "//", "/"].iter().any(|start| word.starts_with(start)))
        .collect();
    for streams in [true, false] {
        for word in &words {
            let path = word.split(['?', '#']).next().unwrap_or("").to_ascii_lowercase();
            if (path.ends_with(".m3u8") || path.ends_with(".mpd")) == streams {
                add(word, true);
            }
        }
    }
    found.truncate(MAX_PICTURES);
    found
}

/// The addresses of the players set into a page.
fn frames(html: &str, base: &str) -> Vec<String> {
    let base = Url::parse(base).ok();
    tags(html, "<iframe")
        .into_iter()
        .filter_map(|tag| attribute(tag, "src").or_else(|| attribute(tag, "data-src")))
        .filter_map(|src| base.as_ref()?.join(src.trim()).ok())
        .filter(|url| matches!(url.scheme(), "http" | "https"))
        .map(String::from)
        .take(PLAYERS)
        .collect()
}

fn page_title(html: &str) -> String {
    let named = tags(html, "<meta")
        .into_iter()
        .find(|tag| attribute(tag, "property").as_deref() == Some("og:title"))
        .and_then(|tag| attribute(tag, "content"));
    let title = named.unwrap_or_else(|| {
        let lower = html.to_ascii_lowercase();
        let Some(tag) = lower.find("<title") else {
            return String::new();
        };
        let Some(start) = lower[tag..].find('>').map(|end| tag + end + 1) else {
            return String::new();
        };
        let end = lower[start..].find("</title").map_or(start, |end| start + end);
        html[start..end].to_string()
    });
    let title = unescaped(&title).replace("&#39;", "'");
    title.split_whitespace().collect::<Vec<_>>().join(" ")
}

/// The videos on the web page at `url`, or in a player set into it.
pub fn page_videos(url: &str, cookie_file: Option<&Path>) -> PageVideos {
    let read = |url: &str| match fetch(url, cookie_file) {
        Ok(page) if page.content_type.contains("html") => {
            Some((String::from_utf8_lossy(&page.body).into_owned(), page.url))
        }
        _ => None,
    };
    let Some((html, address)) = read(url) else {
        return PageVideos::default();
    };
    let mut videos = PageVideos {
        links: video_links(&html, &address),
        title: page_title(&html),
        referer: address.clone(),
    };
    if videos.links.is_empty() {
        for frame in frames(&html, &address) {
            let Some((inner, inner_address)) = read(&frame) else {
                continue;
            };
            videos.links = video_links(&inner, &inner_address);
            if !videos.links.is_empty() {
                videos.referer = inner_address;
                break;
            }
        }
    }
    videos
}

/// A file name taken from the address, made safe for Windows and never reused.
fn free_path(folder: &Path, url: &str, extension: &str) -> PathBuf {
    let last = Url::parse(url)
        .ok()
        .and_then(|url| url.path_segments()?.rfind(|part| !part.is_empty()).map(String::from))
        .unwrap_or_default();
    let stem: String = last
        .rsplit_once('.')
        .map_or(last.as_str(), |(stem, _)| stem)
        .chars()
        .map(|c| if c.is_alphanumeric() || "-_ ".contains(c) { c } else { '_' })
        .take(80)
        .collect();
    let stem = format!("photo {}", stem.trim()).trim().to_string();
    let mut path = folder.join(format!("{stem}.{extension}"));
    let mut number = 2;
    while path.exists() {
        path = folder.join(format!("{stem} ({number}).{extension}"));
        number += 1;
    }
    path
}

fn save(folder: &Path, response: &Response, extension: &str) -> Result<PathBuf, String> {
    std::fs::create_dir_all(folder).map_err(|e| e.to_string())?;
    let path = free_path(folder, &response.url, extension);
    std::fs::write(&path, &response.body).map_err(|e| e.to_string())?;
    Ok(path)
}

/// Saves the picture at `url`, or the pictures of the page there. Returns how many.
pub fn save_photos(
    url: &str,
    folder: &Path,
    all: bool,
    cookie_file: Option<&Path>,
    cancel: &AtomicBool,
    emit: &dyn Fn(Event),
) -> Result<usize, String> {
    let page = fetch(url, cookie_file)?;
    if let Some(extension) = extension(&page.content_type) {
        emit(Event::File(save(folder, &page, extension)?));
        return Ok(1);
    }
    if !page.content_type.contains("html") {
        return Ok(0);
    }
    let links = pictures(&String::from_utf8_lossy(&page.body), &page.url, all);
    let mut saved = 0;
    for (index, link) in links.iter().enumerate() {
        if cancel.load(Ordering::Relaxed) || (!all && saved == 1) {
            break;
        }
        let percent = index as f32 * 100.0 / links.len() as f32;
        emit(Event::Progress(percent, format!("Saving picture {}", index + 1)));
        let Ok(picture) = fetch(link, cookie_file) else {
            continue;
        };
        if let Some(extension) = extension(&picture.content_type)
            && picture.body.len() >= SMALLEST
        {
            emit(Event::File(save(folder, &picture, extension)?));
            saved += 1;
        }
    }
    Ok(saved)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn finds_pictures_in_a_page() {
        let html = r#"<META property="og:image" content="/main.jpg?a=1&amp;b=2">
            <img data-x="1" src='b.png'> <img srcset="s.jpg 1x, big.jpg 2x" src="s.jpg">
            <img src="data:image/png;base64,AAAA"> <img src="b.png">"#;
        let base = "https://site.test/dir/page";
        assert_eq!(pictures(html, base, false), ["https://site.test/main.jpg?a=1&b=2"]);
        assert_eq!(
            pictures(html, base, true),
            [
                "https://site.test/main.jpg?a=1&b=2",
                "https://site.test/dir/b.png",
                "https://site.test/dir/big.jpg",
            ]
        );
    }

    #[test]
    fn files_are_told_from_videos() {
        assert!(has_file_ending("https://site.test/a.ZIP?x=1"));
        assert!(!has_file_ending("https://www.youtube.com/watch?v=abc"));
        assert!(!has_file_ending("https://site.test/a.mp4"));
    }

    #[test]
    fn finds_files_in_a_page() {
        let html = r#"<a href="setup.exe">x</a> <A class=b HREF='/get/App.ZIP?v=2'>y</A>
            <a href="about.html">no</a> <abbr href="no.zip">no</abbr> <a href="setup.exe">again</a>
            <a href="javascript:void(0).zip">no</a> <a href="ftp://files.test/a.iso">z</a>"#;
        assert_eq!(
            file_links(html, "https://site.test/dir/page"),
            [
                "https://site.test/dir/setup.exe",
                "https://site.test/get/App.ZIP?v=2",
                "ftp://files.test/a.iso",
            ]
        );
    }

    #[test]
    fn finds_videos_in_a_page() {
        let html = r#"<title> My
            Clip </title><video src="blob:https://site.test/1"><source src='low.mp4'></video>
            <meta property="og:video" content="https://site.test/player.swf">
            <script>var a = {"file":"https:\/\/cdn.test\/v\/all.m3u8?t=1&u=2"};
            var b = "//cdn.test/hd.webm"; var c = "/img/a.jpg";</script>"#;
        let base = "https://site.test/dir/page";
        assert_eq!(
            video_links(html, base),
            [
                "https://site.test/dir/low.mp4",
                "https://cdn.test/v/all.m3u8?t=1&u=2",
                "https://cdn.test/hd.webm",
            ]
        );
        assert_eq!(page_title(html), "My Clip");
        assert_eq!(
            frames(r#"<iframe src="/embed/5"></iframe>"#, base),
            ["https://site.test/embed/5"]
        );
    }

    #[test]
    fn links_are_sorted_by_type() {
        assert_eq!(link_kind("image/png"), Link::Picture);
        assert_eq!(link_kind("application/zip"), Link::File);
        assert_eq!(link_kind("application/octet-stream"), Link::File);
        assert_eq!(link_kind("text/html; charset=utf-8"), Link::Page);
        assert_eq!(link_kind("video/mp4"), Link::Page);
        assert_eq!(link_kind("application/vnd.apple.mpegurl"), Link::Page);
    }

    #[test]
    fn file_names_stay_inside_the_folder() {
        let folder = std::env::temp_dir();
        let path = free_path(&folder, "https://site.test/a/..%2F..%5Cevil.exe", "jpg");
        assert_eq!(path.parent(), Some(folder.as_path()));
        assert_eq!(path.extension().unwrap(), "jpg");
        assert_eq!(extension("image/svg+xml"), None);
    }
}
