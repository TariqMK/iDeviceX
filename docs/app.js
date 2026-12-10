// iDeviceX product page: live app previews with made-up data, and download links from the latest GitHub release.
"use strict";

const REPO = "TariqMK/iDeviceX";
const ASSET = { windows: /windows-x64\.exe$/i, macos: /macos-arm64\.zip$/i, linux: /linux-x64\.tar\.gz$/i };
const OS_NAME = { windows: "Windows", macos: "macOS", linux: "Linux" };
const META_TAIL = "Free · Open source · Offline · No tracking";

const reduced = window.matchMedia("(prefers-reduced-motion: reduce)").matches;
const $ = (id) => document.getElementById(id);
const icon = (name, cls = "ic") => `<svg class="${cls}"><use href="#i-${name}"/></svg>`;
const rand = (base, spread) => base + (Math.random() * 2 - 1) * spread;

/* ---------- Downloads ---------- */

function detectOS() {
  const platform = (navigator.userAgentData?.platform || navigator.platform || "").toLowerCase();
  const ua = navigator.userAgent.toLowerCase();
  if (/android|iphone|ipad|ipod/.test(ua)) return null; // Phones and tablets get no direct download.
  if (platform.includes("win")) return "windows";
  if (platform.includes("mac")) return "macos";
  if (platform.includes("linux")) return "linux";
  return null;
}

async function wireDownloads() {
  const os = detectOS();
  const hero = $("hero-download");
  if (os) {
    hero.textContent = `Download for ${OS_NAME[os]}`;
    document.querySelector(`.platform[data-os="${os}"]`)?.classList.add("detected");
  }
  try {
    const res = await fetch(`https://api.github.com/repos/${REPO}/releases/latest`,
      { headers: { Accept: "application/vnd.github+json" } });
    if (!res.ok) return;
    const rel = await res.json();
    for (const [key, pattern] of Object.entries(ASSET)) {
      const asset = rel.assets?.find((a) => pattern.test(a.name));
      if (!asset) continue;
      const card = document.querySelector(`.platform[data-os="${key}"]`);
      card.querySelector(".get").href = asset.browser_download_url;
      card.querySelector(".size").textContent = `${Math.max(1, Math.round(asset.size / 1048576))} MB`;
      if (key === os) hero.href = asset.browser_download_url;
    }
    const date = new Date(rel.published_at).toLocaleDateString("en-GB",
      { day: "numeric", month: "short", year: "numeric" });
    $("dl-version").textContent = `${rel.tag_name} · released ${date} · Free`;
    $("hero-meta").textContent = `${rel.tag_name} · ${META_TAIL}`;
    $("app-version").textContent = rel.tag_name;
  } catch {
    // Offline, rate-limited (60 requests an hour) or no release yet: change nothing.
  }
}

/* ---------- Hero: a backup that lands as a new version ---------- */

const dateFmt = new Intl.DateTimeFormat("en-US",
  { month: "short", day: "numeric", year: "numeric", hour: "numeric", minute: "2-digit" });
const DAY = 86400000;

const backups = [
  { dev: "Alex's iPhone", model: "iPhone 15 Pro", date: new Date(2026, 10, 28, 9, 15), ios: "26.1", gb: 54, lock: true },
  { dev: "Kitchen iPad", model: "iPad Air (5th generation)", date: new Date(2026, 10, 25, 9, 15), ios: "26.1", gb: 19, lock: false },
  { dev: "Alex's iPhone", model: "iPhone 15 Pro", date: new Date(2026, 10, 21, 9, 15), ios: "26.1", gb: 54, lock: true },
  { dev: "Alex's iPhone", model: "iPhone 15 Pro", date: new Date(2026, 10, 7, 9, 15), ios: "26.0.1", gb: 53, lock: true },
];
let totalBackups = 4;

function isLatest(b) {
  return backups.find((x) => x.dev === b.dev) === b;
}

function rowHTML(b) {
  const kind = isLatest(b) ? `<span class="latest">Latest</span>` : "Version";
  return `
    <span class="two c-dev"><span>${b.dev}</span><span class="sub">${b.model}</span></span>
    <span class="two"><span class="date"><span>${dateFmt.format(b.date)}</span>${b.lock ? icon("lock") : ""}</span><span class="sub">${kind} · iOS ${b.ios}</span></span>
    <span class="size">${b.gb} GB</span>
    <span class="acts"><span>${icon("open")}<span class="lbl">Open</span></span><span>${icon("restore")}<span class="lbl">Restore</span></span><span>${icon("trash")}</span></span>`;
}

function renderRows() {
  const inner = document.createElement("div");
  inner.className = "rows-inner";
  for (const b of backups.slice(0, 5)) {
    const r = document.createElement("div");
    r.className = "row";
    r.innerHTML = rowHTML(b);
    inner.appendChild(r);
  }
  $("bk-rows").replaceChildren(inner);
  $("bk-count").textContent = `${totalBackups} backups`;
  return inner;
}

// One backup run: 50 ticks (seconds) long.
const CYCLE = 50;
const run = { t: 0, pct: 0, mb: 0, sizeMb: 0, files: 182406 };

function setOp(state) {
  const op = $("op");
  op.classList.toggle("show", state !== "hidden");
  op.classList.toggle("finished", state === "done");
  $("op-icon").className = state === "done" ? "op-icon done" : "op-icon";
  $("op-icon").innerHTML = state === "done" ? icon("check") : icon("spin", "ic spin");
  $("op-btn").textContent = state === "done" ? "" : "Cancel";
}

function tickBackup() {
  const t = run.t;
  if (t === 0) {
    setOp("hidden");
  } else if (t === 4) {
    run.pct = 0; run.mb = 0; run.sizeMb = Math.round(rand(1700, 500));
    $("op-bar").style.transform = "scaleX(0)";
    $("op-msg").textContent = "Starting backup. If the device asks for its passcode, enter it there.";
    $("op-amt").textContent = "0%";
    setOp("running");
  } else if (t > 6 && t <= 32) {
    // Progress moves at an uneven pace, as the device sends files of different sizes.
    const left = 100 - run.pct;
    run.pct = t === 32 ? 100 : Math.min(99, run.pct + Math.max(0.6, rand(left / (33 - t), left / (33 - t) * 0.6)));
    run.mb = Math.round(run.sizeMb * run.pct / 100);
    $("op-bar").style.transform = `scaleX(${run.pct / 100})`;
    $("op-msg").textContent = run.pct >= 100 ? "Saving this version…" : `Transferring… ${run.mb} MB so far`;
    $("op-amt").textContent = `${Math.floor(run.pct)}%`;
  } else if (t === 34) {
    const prev = backups.find((b) => b.dev === "Alex's iPhone");
    const date = new Date(prev.date.getTime() + 7 * DAY);
    const stamp = `${date.getFullYear()}-${String(date.getMonth() + 1).padStart(2, "0")}-${String(date.getDate()).padStart(2, "0")} 09.15.00`;
    run.files += Math.round(rand(300, 200));
    $("op-result").textContent = `Backup complete. Saved as version ${stamp} (${run.files} files).`;
    setOp("done");
    addBackup({ ...prev, date, gb: Math.round(rand(prev.gb + 0.3, 0.6)) });
  } else if (t === 44) {
    setOp("hidden");
  }
  run.t = (t + 1) % CYCLE;
}

function addBackup(b) {
  backups.unshift(b);
  if (backups.length > 8) backups.pop();
  totalBackups += 1;
  const inner = renderRows();
  const first = inner.firstElementChild;
  first.classList.add("fresh");
  // Slide the list down by one row inside its fixed box; the box itself never changes size.
  inner.style.transition = "none";
  inner.style.transform = "translateY(-56px)";
  first.style.opacity = "0";
  requestAnimationFrame(() => requestAnimationFrame(() => {
    inner.style.transition = "transform 600ms cubic-bezier(0.22, 1, 0.36, 1)";
    inner.style.transform = "translateY(0)";
    first.style.transition = "opacity 600ms cubic-bezier(0.22, 1, 0.36, 1), background-color 2400ms cubic-bezier(0.22, 1, 0.36, 1)";
    first.style.opacity = "1";
    setTimeout(() => first.classList.add("fade"), 1600);
  }));
}

/* ---------- Messages from a backup ---------- */

const convos = [
  { name: "Priya Shah", date: "11/28/26", msgs: [
    ["t", "7:00 AM"], ["me", "Yes! Table's booked for 7 at the Italian place on Park Row"],
    ["them", "Lovely. I'll bring the photos from the walk"], ["att", "IMG_4021.HEIC", "2.4 MB"],
    ["t", "8:33 AM"], ["me", "Running 10 minutes late, sorry"], ["them", "Perfect, see you at 7 then"]] },
  { name: "Climbing club", date: "11/28/26", msgs: [
    ["t", "Yesterday 6:12 PM"], ["them", "Wall's open late on Thursday"], ["me", "I can do 7 till 9"],
    ["them", "Bring the spare harness if you still have it"], ["me", "Will do"], ["t", "9:40 AM"],
    ["them", "Who's in for Thursday?"]] },
  { name: "Mum", date: "11/27/26", msgs: [
    ["t", "11/27/26 4:05 PM"], ["them", "Did you get the parcel?"], ["me", "Yes, thank you. The scarf is lovely"],
    ["att", "IMG_3988.HEIC", "3.1 MB"], ["them", "Looks good on you"], ["me", "Flying back Sunday"],
    ["them", "Call me when you land"]] },
  { name: "Northside Dental", date: "11/26/26", msgs: [
    ["t", "11/26/26 9:00 AM"], ["them", "Reminder: check-up on Mon 1 Dec at 10:30"],
    ["them", "Reply C to confirm or R to rearrange"], ["me", "C"], ["them", "Thank you, see you then"]] },
  { name: "Jordan Lee", date: "11/23/26", msgs: [
    ["t", "11/23/26 8:14 PM"], ["them", "Sent you the photos from the trip"], ["att", "IMG_3902.HEIC", "2.8 MB"],
    ["att", "IMG_3907.MOV", "41 MB"], ["me", "That view from the top is great"], ["them", "Next time we start earlier"]] },
];
let convoSel = 0;

function renderConvos() {
  $("convos").innerHTML = convos.map((c, i) => `
    <li class="${i === convoSel ? "sel" : ""}">
      <div class="c-top"><span class="c-name">${c.name}</span><span class="c-date">${c.date}</span></div>
      <div class="c-last">${lastText(c)}</div>
    </li>`).join("");
}

function lastText(c) {
  const m = [...c.msgs].reverse().find((x) => x[0] === "me" || x[0] === "them");
  return m[1];
}

function renderChat() {
  const c = convos[convoSel];
  $("chat").innerHTML = c.msgs.map((m) => {
    if (m[0] === "t") return `<span class="time">${m[1]}</span>`;
    if (m[0] === "att") return `<span class="bub att">${icon("clip")}<span>${m[1]}</span><span class="mono">${m[2]}</span></span>`;
    return `<span class="bub ${m[0] === "me" ? "me" : ""}">${m[1]}</span>`;
  }).join("");
}

let msgTick = 0;
function tickMessages() {
  msgTick = (msgTick + 1) % 6;
  if (msgTick !== 0) return;
  convoSel = (convoSel + 1) % 4;
  const chat = $("chat");
  chat.classList.add("swap");
  renderConvos();
  setTimeout(() => { renderChat(); chat.classList.remove("swap"); }, 220);
}

/* ---------- Device health ---------- */

const health = { totalGb: 256, usedGb: 165.3, charge: 76.0 };

function renderHealth() {
  const used = Math.round(health.usedGb);
  $("h-used").textContent = `${used} GB used of ${health.totalGb} GB`;
  $("h-free").textContent = `${health.totalGb - used} GB free`;
  $("h-bar").style.transform = `scaleX(${health.usedGb / health.totalGb})`;
  $("h-charge").textContent = `${Math.floor(health.charge)}%`;
}

function tickHealth() {
  // Charging on the cable: about 1% every 15 seconds, back to 76% after it fills.
  health.charge = health.charge >= 100 ? 76 : Math.min(100, health.charge + rand(0.067, 0.03));
  // A new backup's files arriving in the app's caches move storage use a little.
  health.usedGb = Math.min(166.4, Math.max(164.6, health.usedGb + rand(0, 0.08)));
  renderHealth();
}

/* ---------- Photos ---------- */

const PALETTES = [
  ["#9cc3d5", "#5d8a66", "#3f6b4a", "#f4e3b1"],
  ["#f2c6a0", "#c98b6b", "#8a5a4a", "#fff1d6"],
  ["#b8c7e0", "#7d8fb3", "#4e5d80", "#e8eef7"],
  ["#d9e4c8", "#9fb880", "#6d8a52", "#fffbe6"],
  ["#f0d7c0", "#d49a76", "#6f7f8c", "#fde9c9"],
  ["#c4dde3", "#86b0a3", "#476c66", "#fdf6e3"],
];
const VIDEOS = new Set([5, 13]);
const TILE_COUNT = 16;
const photo = { picked: [], step: 0, sizes: [] };

function tileSVG(i) {
  const [sky, hill, near, sun] = PALETTES[i % PALETTES.length];
  const sx = 22 + ((i * 37) % 56), sy = 22 + ((i * 13) % 14);
  const h1 = 52 + ((i * 7) % 10), h2 = 70 + ((i * 5) % 8);
  return `<svg viewBox="0 0 100 100" preserveAspectRatio="none">
    <rect width="100" height="100" fill="${sky}"/>
    <circle cx="${sx}" cy="${sy}" r="9" fill="${sun}"/>
    <path d="M0 ${h1 + 6} C 25 ${h1 - 8}, 60 ${h1 - 6}, 100 ${h1 + 4} V100 H0Z" fill="${hill}"/>
    <path d="M0 ${h2 + 4} C 30 ${h2 - 6}, 70 ${h2 + 2}, 100 ${h2 - 2} V100 H0Z" fill="${near}"/>
  </svg>`;
}

function renderPhotos() {
  const grid = $("ph-grid");
  grid.innerHTML = Array.from({ length: TILE_COUNT }, (_, i) =>
    `<div class="tile" data-i="${i}">${tileSVG(i)}<span class="sel-ring"></span><span class="tick">${icon("check")}</span>${VIDEOS.has(i) ? `<span class="vid">${icon("film")}</span>` : ""}</div>`).join("");
  photo.sizes = Array.from({ length: TILE_COUNT }, (_, i) => VIDEOS.has(i) ? rand(38, 12) : rand(2.6, 0.9));
}

const PICK_ORDER = [0, 2, 3, 6, 8, 9, 11];

function photoCountText() {
  if (!photo.picked.length) return "30 items";
  const mb = photo.picked.reduce((a, i) => a + photo.sizes[i], 0);
  return `30 items · ${photo.picked.length} selected (${mb.toFixed(1)} MB)`;
}

function setTiles() {
  for (const el of $("ph-grid").children) el.classList.toggle("on", photo.picked.includes(+el.dataset.i));
  $("ph-count").textContent = photoCountText();
}

// 30-tick loop: pick photos one by one, export them, then clear the selection.
function tickPhotos() {
  const s = photo.step;
  if (s >= 2 && s < 2 + PICK_ORDER.length) {
    photo.picked.push(PICK_ORDER[s - 2]);
    setTiles();
    $("ph-status").textContent = `HEIC photos are converted to JPEG on your computer (${photo.picked.length} selected)`;
  } else if (s >= 11 && s < 11 + PICK_ORDER.length) {
    $("ph-status").textContent = `Exporting ${s - 10} of ${PICK_ORDER.length}`;
  } else if (s === 11 + PICK_ORDER.length) {
    $("ph-status").textContent = `Exported ${PICK_ORDER.length} photos as JPEG`;
  } else if (s === 26) {
    photo.picked = [];
    setTiles();
    $("ph-status").textContent = "Photos on the device are never changed";
  }
  photo.step = (s + 1) % 30;
}

/* ---------- Start ---------- */

function prefill() {
  renderRows();
  // Start part-way into a backup, so the first frame already shows the app at work.
  for (let i = 0; i < 16; i++) tickBackup();
  renderConvos();
  renderChat();
  renderHealth();
  renderPhotos();
  setTiles();
}

let timer = null;
function tick() {
  tickBackup();
  tickMessages();
  tickHealth();
  tickPhotos();
}
function start() {
  if (reduced || timer) return;
  timer = setInterval(tick, 1000);
}
function stop() {
  clearInterval(timer);
  timer = null;
}

prefill();
wireDownloads();
if (reduced) {
  // One still frame: a backup part-way through, and two photos picked.
  run.sizeMb = 1840; run.pct = 64; run.mb = 1178;
  $("op-bar").style.transform = "scaleX(0.64)";
  $("op-msg").textContent = "Transferring… 1178 MB so far";
  $("op-amt").textContent = "64%";
  setOp("running");
  photo.picked = [0, 3];
  setTiles();
} else {
  start();
  document.addEventListener("visibilitychange", () => (document.hidden ? stop() : start()));
}
