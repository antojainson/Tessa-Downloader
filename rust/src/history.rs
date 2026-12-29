//! The list of downloads, kept in history.tsv next to the program.

use std::path::{Path, PathBuf};
use std::time::{SystemTime, UNIX_EPOCH};

#[derive(Clone, Copy, PartialEq, Debug)]
pub enum Status {
    /// Waiting for the running download to finish.
    Queued,
    Active,
    /// Stopped by the user; can be resumed while the app stays open.
    Paused,
    Completed,
    Failed,
    Cancelled,
}

impl Status {
    pub fn label(self) -> &'static str {
        match self {
            Self::Queued => "Queued",
            Self::Active => "Downloading",
            Self::Paused => "Paused",
            Self::Completed => "Completed",
            Self::Failed => "Failed",
            Self::Cancelled => "Cancelled",
        }
    }

    fn parse(text: &str) -> Self {
        match text {
            "Completed" => Self::Completed,
            "Cancelled" => Self::Cancelled,
            _ => Self::Failed,
        }
    }
}

#[derive(Clone, PartialEq, Debug)]
pub struct Item {
    pub id: u64,
    pub url: String,
    pub path: Option<PathBuf>,
    pub size: u64,
    pub status: Status,
    /// Seconds since 1970.
    pub added: u64,
    /// Sent by the browser extension.
    pub browser: bool,
    /// The web page a browser download came from, or empty.
    pub page: String,
}

impl Item {
    pub fn is_finished(&self) -> bool {
        !matches!(self.status, Status::Queued | Status::Active | Status::Paused)
    }

    /// The address to show in a browser. Torrents have none.
    pub fn source_page(&self) -> Option<&str> {
        let page = if self.page.is_empty() { &self.url } else { &self.page };
        let web = page.starts_with("https://") || page.starts_with("http://");
        web.then_some(page.as_str())
    }

    pub fn name(&self) -> String {
        match self.path.as_ref().and_then(|path| path.file_name()) {
            Some(name) => name.to_string_lossy().into_owned(),
            None => self.url.clone(),
        }
    }
}

pub fn now() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |time| time.as_secs())
}

pub fn size_text(bytes: u64) -> String {
    match bytes {
        0 => "-".into(),
        1..1_048_576 => format!("{} KB", bytes.div_ceil(1024)),
        1_048_576..1_073_741_824 => format!("{:.1} MB", bytes as f64 / 1_048_576.0),
        _ => format!("{:.2} GB", bytes as f64 / 1_073_741_824.0),
    }
}

/// Saves finished downloads. A running one is not saved.
pub fn save(file: &Path, items: &[Item]) -> std::io::Result<()> {
    let text: String = items
        .iter()
        .filter(|item| item.is_finished())
        .map(|item| {
            let path = item
                .path
                .as_ref()
                .map_or_else(Default::default, |p| p.to_string_lossy());
            let source = match (item.browser, item.page.as_str()) {
                (false, _) => String::new(),
                (true, "") => "\tbrowser".to_string(),
                (true, page) => format!("\tbrowser\t{page}"),
            };
            format!(
                "{}\t{}\t{}\t{}\t{path}{source}\n",
                item.added,
                item.size,
                item.status.label(),
                item.url
            )
        })
        .collect();
    std::fs::write(file, text)
}

pub fn load(file: &Path) -> Vec<Item> {
    let text = std::fs::read_to_string(file).unwrap_or_default();
    text.lines()
        .filter_map(|line| {
            let mut fields = line.split('\t');
            Some((
                fields.next()?.parse().ok()?,
                fields.next()?.parse().ok()?,
                Status::parse(fields.next()?),
                fields.next()?.to_string(),
                fields.next()?,
                // Older lists have no such column.
                fields.next() == Some("browser"),
                fields.next().unwrap_or("").to_string(),
            ))
        })
        .enumerate()
        .map(|(id, (added, size, status, url, path, browser, page))| Item {
            id: id as u64,
            url,
            path: (!path.is_empty()).then(|| PathBuf::from(path)),
            size,
            status,
            added,
            browser,
            page,
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn saved_list_loads_again() {
        let file = std::env::temp_dir().join(format!("tessa-history-{}.tsv", std::process::id()));
        let item = |id, path: Option<&str>, status| Item {
            id,
            url: "https://youtu.be/a".into(),
            path: path.map(PathBuf::from),
            size: 5,
            status,
            added: 100,
            browser: id == 0,
            page: if id == 0 { "https://site.test/page".into() } else { String::new() },
        };
        let done = item(0, Some(r"C:\x\song one.mp3"), Status::Completed);
        let failed = item(1, None, Status::Failed);
        let running = item(2, None, Status::Active);
        save(&file, &[done.clone(), failed.clone(), running]).unwrap();
        assert_eq!(load(&file), vec![done.clone(), failed]);
        std::fs::remove_file(file).unwrap();
    }
}
