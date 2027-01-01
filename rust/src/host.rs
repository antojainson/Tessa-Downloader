//! Lets the browser extension open the app when it is closed. The browser runs this program
//! as a "native messaging host", which starts the app and ends. Windows only.

/// Our extension, as its ID comes from the "key" in its manifest.
const ORIGIN: &str = "chrome-extension://nppiomgafpmjdcgnbkfelofcgcnkoiam/";

/// Set up in the registry so that the browser can find this program. Only our own
/// extension may run it.
#[cfg(windows)]
pub fn register(data: &std::path::Path) {
    use std::process::Command;

    const NAME: &str = "app.tessa.downloader";
    let Ok(exe) = std::env::current_exe() else { return };
    let path = exe.to_string_lossy().replace('\\', "\\\\").replace('"', "\\\"");
    let manifest = format!(
        r#"{{"name":"{NAME}","description":"Opens Tessa Downloader","path":"{path}","type":"stdio","allowed_origins":["{ORIGIN}"]}}"#
    );
    let file = data.join("browser-host.json");
    if std::fs::write(&file, manifest).is_err() {
        return;
    }
    // Brave reads Chrome's key.
    for browser in [r"Google\Chrome", r"Microsoft\Edge"] {
        let key = format!(r"HKCU\Software\{browser}\NativeMessagingHosts\{NAME}");
        let mut add = Command::new("reg");
        add.args(["add", &key, "/ve", "/t", "REG_SZ", "/f", "/d"]).arg(&file);
        let _ = crate::platform::quiet(&mut add).output();
    }
}

#[cfg(not(windows))]
pub fn register(_data: &std::path::Path) {}

/// Starts the app, minimised, when the user signs in to Windows, or stops doing so.
#[cfg(windows)]
pub fn set_startup(on: bool) {
    use std::process::Command;

    const KEY: &str = r"HKCU\Software\Microsoft\Windows\CurrentVersion\Run";
    const NAME: &str = "Tessa Downloader";
    let mut reg = Command::new("reg");
    if on {
        let Ok(exe) = std::env::current_exe() else { return };
        let command = format!("\"{}\" {BACKGROUND}", exe.display());
        reg.args(["add", KEY, "/v", NAME, "/t", "REG_SZ", "/f", "/d", &command]);
    } else {
        reg.args(["delete", KEY, "/v", NAME, "/f"]);
    }
    let _ = crate::platform::quiet(&mut reg).output();
}

#[cfg(not(windows))]
pub fn set_startup(_on: bool) {}

/// How Windows starts the app at sign-in.
pub const BACKGROUND: &str = "--background";

/// True if a copy of the app is already open. That one is asked to show itself,
/// unless this is the start at sign-in.
pub fn already_open(background: bool) -> bool {
    use std::io::{Read, Write};
    use std::net::{Ipv4Addr, TcpStream};
    use std::time::Duration;

    let address = (Ipv4Addr::LOCALHOST, crate::bridge::PORT).into();
    let Ok(mut app) = TcpStream::connect_timeout(&address, Duration::from_millis(500)) else {
        return false;
    };
    if background {
        return true;
    }
    let _ = app.set_read_timeout(Some(Duration::from_secs(3)));
    let request = format!(
        "POST /show HTTP/1.1\r\nOrigin: {ORIGIN}\r\nContent-Length: 4\r\n\r\nshow"
    );
    let mut reply = [0; 15];
    // Anything else on the port, or an older version, does not answer 200.
    app.write_all(request.as_bytes()).is_ok()
        && app.read_exact(&mut reply).is_ok()
        && &reply == b"HTTP/1.1 200 OK"
}

/// True if the browser started this run, which then only opens the app.
pub fn run() -> bool {
    let from_browser =
        std::env::args().nth(1).is_some_and(|first| first.starts_with("chrome-extension://"));
    if from_browser {
        open_app();
    }
    from_browser
}

fn open_app() {
    use std::io::{Read, Write};
    use std::process::{Command, Stdio};

    // A message is its length in four bytes, then JSON. What it says does not matter.
    let mut input = std::io::stdin().lock();
    let mut length = [0; 4];
    if input.read_exact(&mut length).is_ok() {
        let length = u64::from(u32::from_ne_bytes(length).min(4096));
        let _ = std::io::copy(&mut input.take(length), &mut std::io::sink());
    }
    let Ok(exe) = std::env::current_exe() else { return };
    let mut app = Command::new(exe);
    app.stdin(Stdio::null()).stdout(Stdio::null()).stderr(Stdio::null());
    #[cfg(windows)]
    let started = {
        use std::os::windows::process::CommandExt;
        // Its own process, so it stays open when the browser ends this one.
        const DETACHED: u32 = 0x8 | 0x200;
        const BREAK_AWAY: u32 = 0x0100_0000;
        app.creation_flags(DETACHED | BREAK_AWAY).spawn().is_ok()
            || app.creation_flags(DETACHED).spawn().is_ok()
    };
    #[cfg(not(windows))]
    let started = app.spawn().is_ok();
    let reply: &[u8] = if started { br#"{"ok":true}"# } else { br#"{"ok":false}"# };
    let mut output = std::io::stdout().lock();
    let _ = output.write_all(&(reply.len() as u32).to_ne_bytes());
    let _ = output.write_all(reply);
    let _ = output.flush();
}
