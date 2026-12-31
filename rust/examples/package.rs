//! Builds the app into dist\ together with the tools it uses:
//!     cargo run --release --example package

use std::error::Error;
use std::fs::{self, File};
use std::io;
use std::path::{Path, PathBuf};
use std::process::Command;

use sha2::{Digest, Sha256};

type Outcome<T = ()> = Result<T, Box<dyn Error>>;

const YTDLP: &str = "https://github.com/yt-dlp/yt-dlp/releases/latest/download";
const FFMPEG: &str = "https://github.com/yt-dlp/FFmpeg-Builds/releases/download/latest";
const ARIA2: &str = "https://github.com/aria2/aria2/releases/download/release-1.37.0/aria2-1.37.0-win-64bit-build1.zip";
/// The checksum published in the official winget package.
const ARIA2_SHA256: &str = "67d015301eef0b612191212d564c5bb0a14b5b9c4796b76454276a4d28d9b288";

fn save(url: &str, target: &Path) -> Outcome {
    let mut body = ureq::get(url).call()?.into_body().into_reader();
    io::copy(&mut body, &mut File::create(target)?)?;
    Ok(())
}

/// Keeps a download only if it is the file whose checksum was published.
fn check(file: &Path, expected: &str) -> Outcome {
    let mut hash = Sha256::new();
    io::copy(&mut File::open(file)?, &mut hash)?;
    let found: String = hash.finalize().iter().map(|byte| format!("{byte:02x}")).collect();
    if found.eq_ignore_ascii_case(expected) {
        return Ok(());
    }
    fs::remove_file(file)?;
    Err(format!("Checksum check failed for {}", file.display()).into())
}

fn save_listed(release: &str, name: &str, list: &str, target: &Path) -> Outcome {
    save(&format!("{release}/{name}"), target)?;
    let sums = ureq::get(&format!("{release}/{list}")).call()?.into_body().read_to_string()?;
    let expected = sums
        .lines()
        .filter_map(|line| line.split_once(char::is_whitespace))
        .find(|(_, file)| file.trim().trim_start_matches('*') == name)
        .map(|(sum, _)| sum.to_string())
        .ok_or_else(|| format!("No checksum is published for {name}"))?;
    check(target, &expected)
}

/// Copies the wanted files out of a zip, wherever in it they are.
fn unpack(zip: &Path, wanted: &[(&str, &str)], into: &Path) -> Outcome {
    let mut archive = zip::ZipArchive::new(File::open(zip)?)?;
    for index in 0..archive.len() {
        let mut entry = archive.by_index(index)?;
        let name = entry.name().rsplit('/').next().unwrap_or("").to_string();
        // Only the names asked for are written, never a path from the zip.
        if let Some((_, target)) = wanted.iter().find(|(wanted, _)| *wanted == name) {
            io::copy(&mut entry, &mut File::create(into.join(target))?)?;
        }
    }
    Ok(())
}

fn main() -> Outcome {
    let project = PathBuf::from(env!("CARGO_MANIFEST_DIR"));
    // Another folder can be named, to try the tool downloads out.
    let chosen = std::env::args().nth(1).map(PathBuf::from);
    let dist = chosen.clone().unwrap_or_else(|| project.join("dist"));
    fs::create_dir_all(&dist)?;
    let temp = std::env::temp_dir().join(format!("tessa-package-{}", std::process::id()));
    fs::create_dir_all(&temp)?;

    if !dist.join("yt-dlp.exe").exists() {
        println!("Downloading yt-dlp...");
        save_listed(YTDLP, "yt-dlp.exe", "SHA2-256SUMS", &temp.join("yt-dlp.exe"))?;
        fs::copy(temp.join("yt-dlp.exe"), dist.join("yt-dlp.exe"))?;
    }
    if !dist.join("ffmpeg.exe").exists() {
        println!("Downloading FFmpeg (large, please wait)...");
        let name = "ffmpeg-master-latest-win64-gpl.zip";
        save_listed(FFMPEG, name, "checksums.sha256", &temp.join(name))?;
        let wanted = [("ffmpeg.exe", "ffmpeg.exe"), ("ffprobe.exe", "ffprobe.exe")];
        unpack(&temp.join(name), &wanted, &dist)?;
    }
    if !dist.join("aria2c.exe").exists() {
        println!("Downloading aria2 (splits videos into parts)...");
        save(ARIA2, &temp.join("aria2.zip"))?;
        check(&temp.join("aria2.zip"), ARIA2_SHA256)?;
        let wanted = [("aria2c.exe", "aria2c.exe"), ("COPYING", "aria2-LICENSE.txt")];
        unpack(&temp.join("aria2.zip"), &wanted, &dist)?;
    }
    fs::remove_dir_all(&temp)?;

    let extension = dist.join("browser-extension");
    fs::create_dir_all(&extension)?;
    for file in fs::read_dir(project.join("extension"))? {
        let file = file?;
        fs::copy(file.path(), extension.join(file.file_name()))?;
    }

    if chosen.is_some() {
        println!("Tools are in {}", dist.display());
        return Ok(());
    }
    let built = Command::new("cargo").args(["build", "--release"]).current_dir(&project).status()?;
    if !built.success() {
        return Err("Build failed".into());
    }
    let app = dist.join("Tessa Downloader.exe");
    fs::copy(project.join("target/release/tessa-downloader.exe"), &app)?;
    println!("Ready: {}", app.display());
    Ok(())
}
