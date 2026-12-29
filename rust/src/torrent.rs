//! Magnet links and .torrent files, using the librqbit library. Nothing is
//! seeded once a torrent has arrived.

use std::io::Read;
use std::num::NonZeroU32;
use std::path::Path;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::{Duration, Instant};

use librqbit::limits::LimitsConfig;
use librqbit::{AddTorrent, AddTorrentOptions, DhtSessionConfig, Session, SessionOptions};

use crate::engine::Event;
use crate::net;

/// Given up when nothing has arrived for this long.
const PATIENCE: Duration = Duration::from_secs(300);
/// Sharing while downloading is held to this many bytes a second.
const UPLOAD: u32 = 100 * 1024;
const LARGEST_FILE: u64 = 10 << 20;
const PAUSE: Duration = Duration::from_millis(200);

/// The link itself if it is a magnet, otherwise the .torrent file's contents.
fn source(link: &str) -> Result<AddTorrent<'static>, String> {
    if link.starts_with("magnet:") {
        return Ok(AddTorrent::from_url(link.to_string()));
    }
    let mut bytes = Vec::new();
    if link.starts_with("http://") || link.starts_with("https://") {
        let limit = Some(Duration::from_secs(60));
        let reply = net::get(link, &net::Identity::default(), None, limit)?;
        if reply.status != 200 {
            return Err(format!("The server answered {}.", reply.status));
        }
        reply.body.take(LARGEST_FILE).read_to_end(&mut bytes).map_err(|e| e.to_string())?;
    } else {
        let file = std::fs::File::open(link).map_err(|e| format!("Could not open the file: {e}"))?;
        file.take(LARGEST_FILE).read_to_end(&mut bytes).map_err(|e| e.to_string())?;
    }
    Ok(AddTorrent::from_bytes(bytes))
}

/// Downloads into `folder`, carrying on with whatever is already there.
/// Returns false if it was stopped first. `speed_limit` is in kilobytes.
pub fn download(
    link: &str,
    folder: &Path,
    speed_limit: u32,
    cancel: &AtomicBool,
    emit: &dyn Fn(Event),
) -> Result<bool, String> {
    let torrent = source(link)?;
    let runtime = tokio::runtime::Builder::new_multi_thread()
        .worker_threads(4)
        .enable_all()
        .build()
        .map_err(|e| e.to_string())?;
    let outcome = runtime.block_on(fetch(torrent, folder, speed_limit, cancel, emit));
    // Connections still closing are not worth waiting for.
    runtime.shutdown_timeout(Duration::from_secs(2));
    outcome
}

async fn fetch(
    torrent: AddTorrent<'static>,
    folder: &Path,
    speed_limit: u32,
    cancel: &AtomicBool,
    emit: &dyn Fn(Event),
) -> Result<bool, String> {
    let options = SessionOptions {
        // Nothing is kept between downloads.
        dht: Some(DhtSessionConfig { persistence: None, ..Default::default() }),
        disable_local_service_discovery: true,
        ratelimits: LimitsConfig {
            upload_bps: NonZeroU32::new(UPLOAD),
            download_bps: NonZeroU32::new(speed_limit.saturating_mul(1024)),
        },
        ..Default::default()
    };
    let session = Session::new_with_opts(folder.to_path_buf(), options)
        .await
        .map_err(|e| format!("Could not start the torrent: {e:#}"))?;

    // A magnet link has no file list until a peer sends it.
    emit(Event::Progress(0.0, "Finding peers...".into()));
    let adding = {
        let session = session.clone();
        // Left to pick the folder itself, the library gives a torrent with
        // several files one of its own, named after it.
        let options = AddTorrentOptions { overwrite: true, ..Default::default() };
        tokio::spawn(async move { session.add_torrent(torrent, Some(options)).await })
    };
    let asked = Instant::now();
    while !adding.is_finished() {
        if cancel.load(Ordering::Relaxed) || asked.elapsed() > PATIENCE {
            adding.abort();
            session.stop().await;
            return match cancel.load(Ordering::Relaxed) {
                true => Ok(false),
                false => Err("No peers answered.".to_string()),
            };
        }
        tokio::time::sleep(PAUSE).await;
    }
    let added = adding.await.map_err(|e| e.to_string())?;
    let handle = added
        .map_err(|e| format!("Could not open the torrent: {e:#}"))?
        .into_handle()
        .ok_or("Could not open the torrent.")?;

    let (mut arrived, mut moved, mut told) = (0, Instant::now(), Instant::now());
    let outcome = loop {
        if cancel.load(Ordering::Relaxed) {
            break Ok(false);
        }
        let stats = handle.stats();
        if let Some(error) = stats.error {
            break Err(error);
        }
        if stats.finished {
            emit(Event::Amount(stats.total_bytes, stats.total_bytes));
            break Ok(true);
        }
        if stats.progress_bytes != arrived {
            (arrived, moved) = (stats.progress_bytes, Instant::now());
        } else if moved.elapsed() > PATIENCE {
            break Err("Nothing has arrived for five minutes.".to_string());
        }
        if told.elapsed() >= Duration::from_secs(1) {
            told = Instant::now();
            match &stats.live {
                Some(live) if stats.total_bytes > 0 => {
                    let speed = live.download_speed.mbps * 1_048_576.0;
                    net::report(stats.progress_bytes, Some(stats.total_bytes), speed, emit);
                }
                _ => emit(Event::Progress(0.0, "Checking what is already here...".into())),
            }
        }
        tokio::time::sleep(PAUSE).await;
    };
    session.stop().await;
    outcome
}
