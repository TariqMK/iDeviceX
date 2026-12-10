// Rebuilds every brand image from assets/icon/idevicex.svg (and idevicex-small.svg for 16 to 32 px) and brand.json:
// the icon as PNG, .ico and .icns, Tauri's icons in src-tauri/icons, the README banner and the GitHub social card.
// Run from the project root: node assets/make_assets.mjs  (uses Playwright's Chromium to draw).

import { execFileSync } from "node:child_process";
import { readFileSync, writeFileSync } from "node:fs";
import { dirname, join } from "node:path";
import { fileURLToPath } from "node:url";
import { chromium } from "playwright";

const root = join(dirname(fileURLToPath(import.meta.url)), "..");
const assets = join(root, "assets");
const brand = JSON.parse(readFileSync(join(assets, "brand.json"), "utf8"));
const svgUrl = (file) => `data:image/svg+xml;base64,${readFileSync(join(assets, "icon", file)).toString("base64")}`;
const MASTER = svgUrl("idevicex.svg");
const SMALL = svgUrl("idevicex-small.svg");
const esc = (s) => s.replace(/&/g, "&amp;").replace(/</g, "&lt;");

const browser = await chromium.launch();

/** Renders HTML at a CSS size and scale, with a transparent background. */
async function render(html, width, height, scale = 1) {
  const page = await browser.newPage({ viewport: { width, height }, deviceScaleFactor: scale });
  await page.setContent(`<!doctype html><html><body style="margin:0;background:transparent">${html}</body></html>`);
  await page.evaluate(() => document.fonts.ready);
  const png = await page.screenshot({ omitBackground: true, clip: { x: 0, y: 0, width, height } });
  await page.close();
  return png;
}

/** The icon at a pixel size: the simplified master up to 32 px, the full one above. */
const icon = (px) => render(`<img src="${px <= 32 ? SMALL : MASTER}" width="${px}" height="${px}" style="display:block">`, px, px);

/** A Windows .ico holding PNG images. */
function ico(images) {
  const head = Buffer.alloc(6 + 16 * images.length);
  head.writeUInt16LE(0, 0);
  head.writeUInt16LE(1, 2);
  head.writeUInt16LE(images.length, 4);
  let offset = head.length;
  images.forEach(({ px, png }, i) => {
    const e = 6 + 16 * i;
    head.writeUInt8(px >= 256 ? 0 : px, e);
    head.writeUInt8(px >= 256 ? 0 : px, e + 1);
    head.writeUInt16LE(1, e + 4);
    head.writeUInt16LE(32, e + 6);
    head.writeUInt32LE(png.length, e + 8);
    head.writeUInt32LE(offset, e + 12);
    offset += png.length;
  });
  return Buffer.concat([head, ...images.map((i) => i.png)]);
}

/** A macOS .icns holding PNG images, with the Retina (@2x) types. */
function icns(byPx) {
  const types = [["icp4", 16], ["icp5", 32], ["ic11", 32], ["ic12", 64], ["ic07", 128], ["ic08", 256], ["ic13", 256], ["ic09", 512], ["ic14", 512], ["ic10", 1024]];
  const chunks = types.map(([type, px]) => {
    const h = Buffer.alloc(8);
    h.write(type, 0, "ascii");
    h.writeUInt32BE(byPx[px].length + 8, 4);
    return Buffer.concat([h, byPx[px]]);
  });
  const body = Buffer.concat(chunks);
  const h = Buffer.alloc(8);
  h.write("icns", 0, "ascii");
  h.writeUInt32BE(body.length + 8, 4);
  return Buffer.concat([h, body]);
}

try {
  // Icon files.
  const sizes = [16, 20, 24, 30, 32, 40, 44, 48, 50, 64, 71, 89, 107, 128, 142, 150, 256, 284, 310, 512, 1024];
  const px = {};
  for (const s of sizes) px[s] = await icon(s);
  writeFileSync(join(assets, "icon", "idevicex.png"), px[1024]);
  const icoFile = ico([16, 20, 24, 32, 40, 48, 64, 128, 256].map((s) => ({ px: s, png: px[s] })));
  const icnsFile = icns(px);
  writeFileSync(join(assets, "icon", "idevicex.ico"), icoFile);
  writeFileSync(join(assets, "icon", "idevicex.icns"), icnsFile);

  // Tauri's icons: the window and taskbar icon, the .exe icon and the .app icon.
  const t = join(root, "src-tauri", "icons");
  writeFileSync(join(t, "icon.png"), px[512]);
  writeFileSync(join(t, "32x32.png"), px[32]);
  writeFileSync(join(t, "128x128.png"), px[128]);
  writeFileSync(join(t, "128x128@2x.png"), px[256]);
  writeFileSync(join(t, "icon.ico"), icoFile);
  writeFileSync(join(t, "icon.icns"), icnsFile);
  for (const s of [30, 44, 71, 89, 107, 142, 150, 284, 310]) writeFileSync(join(t, `Square${s}x${s}Logo.png`), px[s]);
  writeFileSync(join(t, "StoreLogo.png"), px[50]);

  const p = brand.palette;
  const ui = brand.fonts.ui.replace(/"/g, "'");
  const mono = brand.fonts.mono.replace(/"/g, "'");

  // Banner: 1280 x 320 at 2x. A rounded panel in the darkest background, icon left, name and tagline right.
  const banner = await render(
    `<div style="box-sizing:border-box;width:1280px;height:320px;border-radius:24px;background:${p.background};border:1px solid ${p.border};display:flex;align-items:center;justify-content:center;gap:36px">
      <img src="${MASTER}" width="176" height="176" style="margin:0 -8px 0 -16px">
      <div>
        <div style="font:600 96px/1 ${ui};color:${p.text};letter-spacing:-1px">${esc(brand.name)}</div>
        <div style="font:400 24px/1.2 ${mono};color:${p.text2};margin-top:18px">${esc(brand.tagline)}</div>
      </div>
    </div>`,
    1280,
    320,
    2,
  );
  writeFileSync(join(assets, "banner.png"), banner);

  // Social card: 1280 x 640, full bleed. Everything stays 80 px inside each edge.
  const card = await render(
    `<div id="card" style="width:1280px;height:640px;background:${p.background};display:flex;flex-direction:column;align-items:center;justify-content:center">
      <div id="safe" style="display:flex;flex-direction:column;align-items:center;max-width:1120px">
        <div style="display:flex;align-items:center;gap:28px">
          <img src="${MASTER}" width="168" height="168" style="margin:-16px">
          <div style="font:600 112px/1 ${ui};color:${p.text};letter-spacing:-1px;padding-left:12px">${esc(brand.name)}</div>
        </div>
        <div style="font:400 34px/1.2 ${mono};color:${p.text2};margin-top:44px">${esc(brand.tagline)}</div>
        <div style="font:400 24px/1.2 ${mono};color:${p.muted};margin-top:20px">${esc(brand.subline)}</div>
      </div>
    </div>`,
    1280,
    640,
  );
  writeFileSync(join(assets, "social-card.png"), card);
  console.log("Wrote the icon files, src-tauri/icons, assets/banner.png and assets/social-card.png");
} finally {
  await browser.close();
}

// Show the result of git's own check that nothing else changed, if git is there.
try {
  execFileSync("git", ["status", "--short", "assets", "src-tauri/icons"], { cwd: root, stdio: "inherit" });
} catch {
  // No git: nothing to show.
}
