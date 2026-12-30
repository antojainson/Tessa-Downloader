// Sends links and downloads to the Tessa Downloader app, which must be open on this PC.
const APP = "http://127.0.0.1:47613";

// Whether the browser's own downloads go to the app. On unless switched off.
async function catching() {
  return (await chrome.storage.local.get({ catch: true })).catch;
}

// Tabs that were already open get the video button without being reloaded.
async function addButtons() {
  const [script] = chrome.runtime.getManifest().content_scripts;
  // "*://*.netflix.com/*" leaves out netflix.com and everything under it.
  const left = script.exclude_matches.map((pattern) => pattern.split("*.")[1].split("/")[0]);
  for (const tab of await chrome.tabs.query({ url: script.matches })) {
    const site = new URL(tab.url).hostname;
    if (left.some((name) => site === name || site.endsWith("." + name))) continue;
    chrome.scripting
      .executeScript({ target: { tabId: tab.id, allFrames: true }, files: script.js })
      .catch(() => {}); // Some pages, such as the extension store, refuse scripts.
  }
}

chrome.runtime.onInstalled.addListener(async () => {
  addButtons();
  const checked = await catching();
  chrome.contextMenus.removeAll(() => {
    chrome.contextMenus.create({
      id: "send",
      title: "Download with Tessa Downloader",
      contexts: ["page", "link", "video", "audio", "image"],
    });
    // Shown when right-clicking the extension's button.
    chrome.contextMenus.create({
      id: "catch",
      type: "checkbox",
      checked,
      title: "Send my downloads to Tessa",
      contexts: ["action"],
    });
  });
});

async function post(path, body) {
  try {
    return (await fetch(APP + path, { method: "POST", body })).ok;
  } catch {
    return false; // The app is not running.
  }
}

function badge(ok) {
  chrome.action.setBadgeText({ text: ok ? "OK" : "!" });
  chrome.action.setBadgeBackgroundColor({ color: ok ? "#7eba3a" : "#d0454c" });
  setTimeout(() => chrome.action.setBadgeText({ text: "" }), 3000);
}

async function send(url) {
  badge(await post("/add", url));
}

// One line of a cookies.txt file.
function cookieLine(c) {
  const flag = (yes) => (yes ? "TRUE" : "FALSE");
  return [
    (c.httpOnly ? "#HttpOnly_" : "") + c.domain,
    flag(!c.hostOnly),
    c.path,
    flag(c.secure),
    Math.floor(c.expirationDate || 0),
    c.name,
    c.value,
  ].join("\t");
}

// The download waits while the app tries the same address with the same sign-in.
// Only if that works is it removed from the browser; otherwise it carries on here.
chrome.downloads.onCreated.addListener(async (item) => {
  const url = item.finalUrl || item.url;
  if (item.state !== "in_progress" || item.incognito || item.byExtensionId) return;
  if (!/^https?:/i.test(url) || !(await catching())) return;
  try {
    await chrome.downloads.pause(item.id);
  } catch {
    return; // Already finished.
  }
  let taken = false;
  try {
    const cookies = await chrome.cookies.getAll({ url });
    // The browser may know the file's name by now.
    const [latest] = await chrome.downloads.search({ id: item.id });
    const name = ((latest && latest.filename) || "").split(/[\\/]/).pop();
    taken = await post("/download", [
      url,
      item.referrer || "",
      navigator.userAgent,
      ...cookies.map(cookieLine),
      "name=" + name,
      "size=" + Math.max(item.totalBytes || 0, 0),
    ].join("\n"));
  } finally {
    if (taken) {
      await chrome.downloads.cancel(item.id);
      await chrome.downloads.erase({ id: item.id });
      badge(true);
    } else {
      await chrome.downloads.resume(item.id);
    }
  }
});

// A link first, then a media file that has a real address, then the page.
chrome.contextMenus.onClicked.addListener((info) => {
  if (info.menuItemId === "catch") {
    chrome.storage.local.set({ catch: info.checked });
    return;
  }
  const source = info.srcUrl && info.srcUrl.startsWith("http") ? info.srcUrl : null;
  send(info.linkUrl || source || info.pageUrl);
});

// The button on videos (video.js). It may only send the page it is on, or a post linked there.
chrome.runtime.onMessage.addListener((message, sender, reply) => {
  if (sender.id !== chrome.runtime.id || !/^https?:/i.test(message.url || "")) return;
  post("/add", message.url).then((ok) => {
    badge(ok);
    reply(ok);
  });
  return true; // The reply comes later.
});

chrome.action.onClicked.addListener((tab) => send(tab.url));
