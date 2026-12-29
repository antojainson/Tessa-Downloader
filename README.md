<p align="center">
  <img src="rust/assets/logo.png" alt="Tessa Downloader logo" width="128">
</p>

<h1 align="center">Tessa Downloader</h1>

<p align="center">A video, photo, file and torrent downloader for Windows, written in Rust.</p>

<p align="center">
  <a href="https://github.com/antojainson/-Tessa-Downloader/releases/latest"><img src="https://img.shields.io/badge/Download-for%20Windows-7EBA3A?style=for-the-badge" alt="Download for Windows" height="40"></a>
  &nbsp;
  <a href="#mobile"><img src="https://img.shields.io/badge/Mobile-iPhone%20%26%20Android-2b7489?style=for-the-badge" alt="Use it on your phone" height="40"></a>
  &nbsp;
  <a href="https://discord.gg/uv6tG258Vv"><img src="https://img.shields.io/badge/Discord-Join%20us-5865F2?style=for-the-badge&logo=discord&logoColor=white" alt="Join our Discord server" height="40"></a>
</p>

## Features

- **Video and audio** from YouTube, Instagram and many other sites, as MP4 or MP3
- **Choose the quality**, frame rate, or just a clip of a video
- **Photos** from Instagram and other websites
- **Large files** split into parts, with pause and resume
- **Torrents** from a magnet link or a `.torrent` file
- **Queue** several downloads, choose how many run at a time, and limit the speed
- **Downloads list** with progress, size, speed, time left and search
- **Browser extension** that sends links and downloads to the app
- **Phone page** to send links from a phone on the same Wi-Fi

DRM-protected services such as Netflix and Spotify are not supported.

## Install

1. Open the [Releases page](https://github.com/antojainson/-Tessa-Downloader/releases) and download `Tessa-Downloader-windows.zip`.
2. Extract the whole ZIP into a folder.
3. Run `Tessa Downloader.exe`.

Keep the files together, because the app uses the tools beside it. Some YouTube downloads also need [Node.js](https://nodejs.org) installed.

## Use

1. Paste a link into the box.
2. Pick video or audio and the quality.
3. Start the download, and follow it on the **Downloads** page.

For torrents, open the **Torrents** page and paste a magnet link or select a `.torrent` file.

## Browser extension

For Brave, Chrome and Edge:

1. Open `brave://extensions`, `chrome://extensions` or `edge://extensions`.
2. Turn on **Developer mode**.
3. Click **Load unpacked** and choose the `browser-extension` folder.

With the app open, right-click a link, video or page and choose **Download with Tessa Downloader**. The extension also sends your browser's downloads to the app. To stop that, right-click the extension's button and untick **Send my downloads to Tessa**.

The extension asks for access to all sites and their cookies, so that the app can download files that need your sign-in.

## Mobile

There is no separate mobile app. Your iPhone or Android phone uses a web page served by the app on your PC, so the PC must be on with Tessa open. From that page you can send links and save finished files to your phone.

Open the **Phone** page in the app, turn it on, and scan the QR code with your phone. Both devices must be on the same Wi-Fi.

Anyone with that address can send downloads to your PC, so use it only on your own network.

## Build from source

You need [Rust](https://rustup.rs) with the MSVC toolchain.

```
cd rust
cargo run --release --example package
```

This downloads yt-dlp, FFmpeg and aria2 and puts the finished app in `rust/dist/`.

## Built with

[egui](https://github.com/emilk/egui), [yt-dlp](https://github.com/yt-dlp/yt-dlp), [FFmpeg](https://ffmpeg.org), [aria2](https://aria2.github.io), [librqbit](https://github.com/ikatson/rqbit) and the [Inter](https://github.com/rsms/inter) font.

Please download only what you have the right to.
