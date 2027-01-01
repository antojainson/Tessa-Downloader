<p align="center">
  <img src="rust/assets/logo.png" alt="Tessa Downloader logo" width="128">
</p>

<h1 align="center">Tessa Downloader</h1>

<p align="center">A video, photo, file and torrent downloader for Windows, Linux and Mac, and for Android.</p>

<p align="center">
  <a href="https://github.com/antojainson/Tessa-Downloader/releases/latest/download/Tessa-Downloader-setup.exe"><img src="https://img.shields.io/badge/Download-for%20Windows-7EBA3A?style=for-the-badge" alt="Download for Windows" height="40"></a>
  &nbsp;
  <a href="#install-on-linux"><img src="https://img.shields.io/badge/Download-for%20Linux-E8A317?style=for-the-badge" alt="Download for Linux" height="40"></a>
  &nbsp;
  <a href="#install-on-mac"><img src="https://img.shields.io/badge/Download-for%20Mac-555555?style=for-the-badge" alt="Download for Mac" height="40"></a>
  &nbsp;
  <a href="#android"><img src="https://img.shields.io/badge/Download-for%20Android-2b7489?style=for-the-badge" alt="Download for Android" height="40"></a>
  &nbsp;
  <a href="https://discord.gg/uv6tG258Vv"><img src="https://img.shields.io/badge/Discord-Join%20us-5865F2?style=for-the-badge&logo=discord&logoColor=white" alt="Join our Discord server" height="40"></a>
</p>

## Screenshots

<p align="center">
  <img src="docs/windows.png" alt="Tessa Downloader on Windows" width="640">
  &nbsp;
  <img src="docs/android.png" alt="Tessa Downloader on Android" width="220">
</p>

## New in 1.2

- **Update notice** on the computer and on Android when a new version is released
- **Browser downloads go to Tessa**, and on Windows the extension opens the app if it is closed
- **8K** at 60 and 30 fps, for videos that have it
- **Split** up to 32 under **Advanced** for file downloads
- **Start with Windows** in the background, which you can turn off
- **Home screen widget** on Android
- **Clear download list** at the top of the **Downloads** page

## Features on Windows, Linux and Mac

- **Video and audio** from YouTube, Instagram and many other sites, in the site's original quality or as MP4, MP3 and other formats
- **Videos from other web pages**: if a site is not recognised, the app looks for the video inside the page
- **Choose the quality** up to 8K, the frame rate, or just a clip of a video (type the times into 00:00 boxes)
- **Video or Audio**: paste a link and choose one; there is nothing to set up first
- **Original quality**: chosen at first, it takes the best streams the site has and keeps them without converting
- **Your language**: 15 under **Settings**, including Tamil, Hindi, Telugu, Malayalam and Kannada
- **Photos** from Instagram and other websites
- **Full speed without setting anything**: files are split over 16 connections automatically, with pause and resume; under **Advanced** you can choose from no split up to 32 for a file, and limit its speed
- **Torrents** from a magnet link or a `.torrent` file
- **Queue** several downloads, choose how many run at a time, and limit the speed
- **Downloads list** with progress, size, speed, time left, search and **Clear download list**
- **Browser extension** that sends links and downloads to the app, with a **Download** button on videos
- **Animations**: watch a new download fly to the list, a little runner follow its progress and a tick draw itself when it is done

DRM-protected services such as Netflix and Spotify are not supported.

## Install on Windows

1. Download [Tessa-Downloader-setup.exe](https://github.com/antojainson/Tessa-Downloader/releases/latest/download/Tessa-Downloader-setup.exe).
2. Run it. The setup is not signed, so Windows may warn you: click **More info**, then **Run anyway**.
3. Open **Tessa Downloader** from the Start menu.

No administrator password is needed.

## Install on Linux

For 64-bit Intel and AMD PCs with Ubuntu 22.04, or another system at least as new.

1. Download [Tessa-Downloader-linux.AppImage](https://github.com/antojainson/Tessa-Downloader/releases/latest/download/Tessa-Downloader-linux.AppImage).
2. Allow it to run: right-click it, open **Properties**, and turn on **Executable as Program**. In Terminal: `chmod +x Tessa-Downloader-linux.AppImage`
3. Double-click it.

To split large downloads into parts, or use FTP links, also install aria2 (on Ubuntu: `sudo apt install aria2`).

## Install on Mac

For both Apple and Intel chips.

1. Install [Homebrew](https://brew.sh), then in Terminal run `brew install ffmpeg aria2`.
2. Download [Tessa-Downloader-mac.dmg](https://github.com/antojainson/Tessa-Downloader/releases/latest/download/Tessa-Downloader-mac.dmg) and open it.
3. Drag **Tessa Downloader** onto the **Applications** folder beside it.
4. Open it. The app is not signed with an Apple developer account, so macOS blocks it the first time. Go to **System Settings → Privacy & Security** and click **Open Anyway**.

The Linux and Mac versions are new. They pass the automated tests but have not been tried by a person yet, so please report problems on Discord.

## Use

1. Paste a link into the box.
2. Choose **Video** or **Audio**. Direct file links, pictures and torrents skip this step.
3. Pick the quality. **Original** is already chosen.
4. Click **Download**, and follow it on the **Downloads** page.

**Which format do I get?** **Original** keeps the file type the site uses, so it may be `.webm` or `.opus` rather than `.mp4` or `.mp3`. To get a particular type, pick any other quality, then choose it under **Format**.

**Only a part of a video?** Type the times into **Start** and **End**. The digits fill `00:00` from the left, so `0130` is 1 minute 30 seconds. Leave both empty for the whole video.

**Another language?** Choose it under **Settings**: at the top right on a computer, and at the top on Android. The computer app has English, Tamil, Hindi, Telugu, Malayalam, Kannada, Bengali, Spanish, French, German, Portuguese, Russian, Chinese, Japanese and Indonesian. Android also has Arabic. On Linux and Mac, a language is listed only if the computer has a font for it. Messages from the download tools stay in English.

For torrents, open the **Torrents** page and paste a magnet link or select a `.torrent` file.

**Slow download?** The app already downloads as fast as it can. Very high quality makes very large files (4K is several times the size of 1080p), so choose a lower quality to finish sooner. Your internet connection and the site you download from limit the speed. Check that no speed limit is set, under **Settings**.

Some YouTube downloads also need [Node.js](https://nodejs.org) installed. If a site stops working, open **Settings** and click **Check for update**.

**Start with Windows.** The app starts minimised when you sign in, so browser downloads reach it at once. To stop this, open **Settings** and untick **Start with Windows, in the background**.

**Updates.** When a newer version is released, the app says so as it opens, and when you click **Check for update** under **Settings**. **Update** downloads the new installer or APK; open it to install.

## Browser extension

For Brave, Chrome and Edge. If you added the extension before version 1.2, remove it first, then add it again:

1. Open `brave://extensions`, `chrome://extensions` or `edge://extensions`.
2. Turn on **Developer mode**.
3. Click **Load unpacked** and choose the extension folder. To find it, open the **Browser** page in Tessa and click **Open extension folder**.

Press the **Download** button on a video, or right-click a link, video or page and choose **Download with Tessa Downloader**. After updating Tessa, press the reload button on the extension's card. The extension also sends your browser's downloads to the app, where they start at once. On Windows, the extension opens the app if it is closed (run the app once first, so that the browser can find it). On Linux and Mac the app must be open. To stop that, right-click the extension's button and untick **Send my downloads to Tessa**.

The extension asks for access to all sites and their cookies, so that the app can download files that need your sign-in.

## Android

A separate app for Android 10 or newer. It works on its own, without the PC.

1. Open the [Releases page](https://github.com/antojainson/Tessa-Downloader/releases) on your phone and download `Tessa-Downloader-android.apk`. For an older 32-bit phone, take `Tessa-Downloader-android-32bit.apk`.
2. Open the file and allow your browser to install apps when Android asks.
3. Paste a link, or use **Share** in another app and choose **Tessa Downloader**.
4. Choose **Video** or **Audio**, pick the quality, then tap **Download**.

The Android app has the same look, animations and options as the computer app:

- Video and audio in all the same formats, with quality, frame rate, clips and whole playlists
- Torrents from a magnet link or a `.torrent` file
- Automatic splitting for full speed, **Split** under **Advanced** for file links (at most 16 connections at once), a speed limit, a queue and a start time
- Videos found inside web pages from sites that are not recognised
- A small home screen widget, the size of an app icon, with buttons to open the app, paste, see downloads and clear the list
- Pictures from YouTube community posts
- A downloads list with pause, resume, search and delete
- Subtitles, chapters and sponsor removal
- A choice of 16 languages under **Settings**, including Tamil, Hindi, Telugu, Malayalam and Kannada

Files are saved in `Download/Tessa`, or a folder you choose under **Settings**. The app updates its downloader once a day, as sites change often. If a site stops working, open **Settings** and tap **Check for update**.

For private videos, Android can only use a `cookies.txt` file, not your browser's sign-in. There is no browser extension, and no iPhone app.

## Build from source

You need [Rust](https://rustup.rs).

**Windows** (MSVC toolchain). This downloads yt-dlp, FFmpeg and aria2 and puts the finished app in `rust/dist/`:

```
cd rust
cargo run --release --example package
```

**Linux and Mac.** Install yt-dlp, FFmpeg and aria2 on your system, then run `cargo run --release` in the `rust` folder. The exact steps that make the release files are in [linux-mac.yml](.github/workflows/linux-mac.yml).

**Android.** You need JDK 17 or newer and the Android SDK. In the `android` folder, run `gradle assembleDebug`.

## Built with

[youtubedl-android](https://github.com/yausername/youtubedl-android), [egui](https://github.com/emilk/egui), [yt-dlp](https://github.com/yt-dlp/yt-dlp), [FFmpeg](https://ffmpeg.org), [aria2](https://aria2.github.io), [librqbit](https://github.com/ikatson/rqbit) and the [Inter](https://github.com/rsms/inter) font.

Please download only what you have the right to.

## Licence

Copyright (C) 2026 antojainson

Tessa Downloader is free software under the [GNU General Public License, version 3 or later](LICENSE). You may use, share and change it, and if you pass it on, you must share your source under the same licence. It comes with no warranty.

The tools and the font it ships with keep their own licences. The [Inter licence](rust/assets/Inter-OFL.txt) is included.
