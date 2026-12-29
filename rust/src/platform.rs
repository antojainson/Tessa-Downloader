//! The few things that differ between Windows, Linux and macOS.

use std::ffi::OsStr;
use std::path::{Path, PathBuf};
use std::process::Command;

/// A program's file name on this system.
pub fn program(name: &str) -> String {
    if cfg!(windows) { format!("{name}.exe") } else { name.to_string() }
}

/// Where an installed program is found, if it is.
pub fn installed(name: &str) -> Option<PathBuf> {
    let file = program(name);
    let mut folders: Vec<PathBuf> =
        std::env::var_os("PATH").map(|path| std::env::split_paths(&path).collect()).unwrap_or_default();
    // An app opened from the Mac's Finder is not told where Homebrew puts things.
    if cfg!(target_os = "macos") {
        folders.extend(["/opt/homebrew/bin", "/usr/local/bin"].map(PathBuf::from));
    }
    folders.into_iter().map(|folder| folder.join(&file)).find(|path| path.is_file())
}

/// A tool the app uses: the copy beside the app, or else one installed on the system.
pub fn tool(tools: &Path, name: &str) -> PathBuf {
    let beside = tools.join(program(name));
    // yt-dlp updates itself, so a packaged app runs a copy it is able to change.
    if name == "yt-dlp"
        && let Some(folder) = data_folder(tools)
        && let Some(copy) = newer_copy(&beside, &folder.join(name))
    {
        return copy;
    }
    if cfg!(windows) || beside.is_file() {
        return beside;
    }
    installed(name).unwrap_or(beside)
}

/// Runs a tool without a console window, and able to be stopped with its helpers.
pub fn quiet(command: &mut Command) -> &mut Command {
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        const CREATE_NO_WINDOW: u32 = 0x0800_0000;
        command.creation_flags(CREATE_NO_WINDOW);
    }
    #[cfg(unix)]
    {
        use std::os::unix::process::CommandExt;
        command.process_group(0);
    }
    command
}

/// Stops a program started with `quiet`, together with the programs it started.
pub fn kill_tree(pid: u32) {
    #[cfg(windows)]
    {
        let _ = quiet(Command::new("taskkill").args(["/T", "/F", "/PID", &pid.to_string()])).output();
    }
    #[cfg(unix)]
    if let Ok(group) = i32::try_from(pid) {
        // SAFETY: a plain system call. The negative number means the whole group.
        unsafe { libc::kill(-group, libc::SIGKILL) };
    }
}

/// Opens a file or folder in the system's own app for it.
pub fn open(path: impl AsRef<OsStr>) {
    let opener = if cfg!(windows) {
        "explorer"
    } else if cfg!(target_os = "macos") {
        "open"
    } else {
        "xdg-open"
    };
    let _ = Command::new(opener).arg(path).spawn();
}

/// Opens a web address in the default browser, without a shell.
pub fn open_page(address: &str) {
    if cfg!(windows) {
        let _ = Command::new("rundll32").args(["url.dll,FileProtocolHandler", address]).spawn();
    } else {
        open(address);
    }
}

/// Inside a Mac app or a Linux AppImage nothing should be written, so their
/// files go in a folder of the user's. `None` means beside the app.
fn data_folder(tools: &Path) -> Option<PathBuf> {
    let place = if cfg!(target_os = "macos") && tools.ends_with("Contents/MacOS") {
        "Library/Application Support/Tessa Downloader"
    } else if cfg!(target_os = "linux")
        && std::env::var_os("APPDIR").is_some_and(|app| tools.starts_with(app))
    {
        ".local/share/tessa-downloader"
    } else {
        return None;
    };
    let folder = PathBuf::from(std::env::var_os("HOME")?).join(place);
    std::fs::create_dir_all(&folder).ok()?;
    Some(folder)
}

/// Copies `from` to `to` unless `to` is already at least as new.
fn newer_copy(from: &Path, to: &Path) -> Option<PathBuf> {
    let changed = |path: &Path| path.metadata().and_then(|file| file.modified()).ok();
    if changed(to).is_none_or(|have| changed(from).is_some_and(|shipped| shipped > have)) {
        // Copied under another name first, so a half-written file is never run.
        let part = to.with_extension("new");
        std::fs::copy(from, &part).ok()?;
        std::fs::rename(&part, to).ok()?;
    }
    Some(to.to_path_buf())
}

/// Where the app keeps its own files, such as its settings.
pub fn saved(tools: &Path, name: &str) -> PathBuf {
    data_folder(tools).unwrap_or_else(|| tools.to_path_buf()).join(name)
}

/// The browser extension's folder. The browser keeps reading it, so a packaged
/// app copies it somewhere that stays put.
pub fn extension(tools: &Path) -> PathBuf {
    let shipped = tools.join("browser-extension");
    let Some(folder) = data_folder(tools) else { return shipped };
    let copy = folder.join("browser-extension");
    if std::fs::create_dir_all(&copy).is_ok()
        && let Ok(files) = std::fs::read_dir(&shipped)
    {
        for file in files.flatten() {
            let _ = std::fs::copy(file.path(), copy.join(file.file_name()));
        }
    }
    copy
}
