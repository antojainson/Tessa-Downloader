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

/// Where the app keeps its own files: beside itself, except inside a Mac app,
/// which should not be written to.
pub fn saved(tools: &Path, name: &str) -> PathBuf {
    if cfg!(target_os = "macos") && tools.ends_with("Contents/MacOS") {
        if let Some(home) = std::env::var_os("HOME") {
            let folder = PathBuf::from(home).join("Library/Application Support/Tessa Downloader");
            if std::fs::create_dir_all(&folder).is_ok() {
                return folder.join(name);
            }
        }
    }
    tools.join(name)
}
