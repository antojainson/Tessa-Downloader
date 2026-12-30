// Puts a "Download" button on videos, which sends the page to Tessa Downloader.
(() => {
  // Never two sets of buttons. A copy left by an earlier load of the extension does not count.
  if (window.tessaVideoAlive?.()) return;
  window.tessaVideoAlive = () => !!chrome.runtime?.id;
  const buttons = new Map();
  // A closed shadow root keeps the page's styles and scripts away from the buttons.
  const host = document.createElement("tessa-video");
  const root = host.attachShadow({ mode: "closed" });
  const style = document.createElement("style");
  style.textContent = `button{position:fixed;z-index:2147483647;font:600 12px "Segoe UI",sans-serif;
    color:#0e1608;background:#7eba3a;border:0;border-radius:6px;padding:6px 10px;cursor:pointer;
    box-shadow:0 2px 8px #0008;opacity:.92}button:hover{opacity:1}`;
  root.append(style);

  // In a feed or a preview the address of the page is not the video's. Null if none is found.
  function address(video) {
    const site = location.hostname;
    if (site.endsWith("youtube.com")) {
      // The page's own player, as opposed to a preview playing over a thumbnail.
      if (video.closest("#movie_player, #shorts-player") && /^\/(watch|shorts|live|embed)\b/.test(location.pathname)) {
        return location.href;
      }
      // The thumbnail's link lies in or under the preview.
      const box = video.getBoundingClientRect();
      for (const element of document.elementsFromPoint(box.x + box.width / 2, box.y + box.height / 2)) {
        const link = element.closest('a[href*="/watch?v="], a[href*="/shorts/"]');
        if (link) return link.href;
      }
      return null;
    }
    if (site === "x.com" || site.endsWith("twitter.com")) {
      const post = video.closest("article")?.querySelector('a[href*="/status/"]');
      if (post) return post.href;
    }
    if (site.endsWith("instagram.com")) {
      for (let node = video; node; node = node.parentElement) {
        const post = node.querySelector('a[href*="/p/"], a[href*="/reel/"]');
        if (post) return post.href;
      }
    }
    return location.href;
  }

  function add(video) {
    const button = document.createElement("button");
    button.textContent = "\u2913 Download";
    button.title = "Download with Tessa Downloader";
    button.addEventListener("click", async (event) => {
      event.preventDefault();
      event.stopPropagation();
      // Only a real click, not one made by a script.
      if (!event.isTrusted) return;
      const url = address(video);
      let ok = false;
      try {
        ok = url && (await chrome.runtime.sendMessage({ url }));
      } catch {
        // The extension was reloaded; this copy of the script is about to remove itself.
      }
      button.textContent = ok ? "Sent to Tessa" : url ? "Open Tessa first" : "Open the video first";
      setTimeout(() => (button.textContent = "\u2913 Download"), 2500);
    });
    root.append(button);
    buttons.set(video, button);
  }

  function place() {
    // Reloading or removing the extension leaves this copy behind with buttons that do nothing.
    if (!chrome.runtime?.id) {
      clearInterval(timer);
      host.remove();
      return;
    }
    const videos = [...document.querySelectorAll("video")];
    for (const [video, button] of buttons) {
      if (!videos.includes(video)) {
        button.remove();
        buttons.delete(video);
      }
    }
    for (const video of videos) {
      const box = video.getBoundingClientRect();
      // Small previews are skipped, and protected (DRM) videos, which cannot be saved.
      const shown = box.width >= 200 && box.height >= 120 && box.bottom > 40 &&
        box.top < innerHeight && !video.mediaKeys && getComputedStyle(video).visibility !== "hidden";
      if (shown && !buttons.has(video)) add(video);
      const button = buttons.get(video);
      if (!button) continue;
      button.style.display = shown ? "block" : "none";
      button.style.top = `${Math.max(box.top + 8, 8)}px`;
      button.style.left = `${Math.max(box.right - 110, 8)}px`;
    }
    // In full screen only the full-screen element is drawn.
    const parent = document.fullscreenElement || document.documentElement;
    if (buttons.size && host.parentNode !== parent) parent.append(host);
  }

  const timer = setInterval(place, 700);
  addEventListener("scroll", place, { passive: true, capture: true });
  addEventListener("resize", place, { passive: true });
})();
