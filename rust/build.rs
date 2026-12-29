fn main() {
    // Puts the logo inside the .exe, for Explorer and shortcuts.
    println!("cargo:rerun-if-changed=assets/logo.ico");
    winresource::WindowsResource::new()
        .set_icon("assets/logo.ico")
        .set("ProductName", "Tessa Downloader")
        .set("FileDescription", "Tessa Downloader")
        .compile()
        .expect("could not add the icon to the program");
}
