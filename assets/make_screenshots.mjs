// Retakes the README screenshots: builds the real interface, opens it in Playwright's Chromium with the
// made-up sample data in screenshot-mock.js, and saves each view in light and dark at 2x to assets/screenshots/.
// Works the same on Windows, macOS and Linux. Run from the project root: node assets/make_screenshots.mjs

import { execFileSync } from "node:child_process";
import { createReadStream, existsSync, mkdirSync, statSync } from "node:fs";
import { createServer } from "node:http";
import { dirname, extname, join, normalize, sep } from "node:path";
import { fileURLToPath } from "node:url";
import { chromium } from "playwright";

const root = join(dirname(fileURLToPath(import.meta.url)), "..");
const dist = join(root, "dist");
const outDir = join(root, "assets", "screenshots");
const SIZE = { width: 1120, height: 720 };

/** The newest release tag, so the screenshots don't look like a test build. Falls back before the first release. */
function releaseVersion() {
  try {
    const tags = execFileSync("git", ["tag", "--list", "v*", "--sort=-v:refname"], { cwd: root, encoding: "utf8" });
    const plain = tags.split("\n").find((t) => /^v\d+\.\d+\.\d+$/.test(t.trim()));
    if (plain) return plain.trim().slice(1);
  } catch {
    // No git: use the fallback.
  }
  return "1.0.0";
}

function serve(dir) {
  const types = { ".html": "text/html", ".js": "text/javascript", ".css": "text/css", ".svg": "image/svg+xml", ".png": "image/png", ".txt": "text/plain" };
  const server = createServer((req, res) => {
    const path = decodeURIComponent(new URL(req.url, "http://x").pathname);
    let file = normalize(join(dir, path));
    if (!file.startsWith(dir + sep) && file !== dir) return res.writeHead(403).end();
    if (!existsSync(file) || statSync(file).isDirectory()) file = join(dir, "index.html");
    res.writeHead(200, { "content-type": types[extname(file)] ?? "application/octet-stream" });
    createReadStream(file).pipe(res);
  });
  return new Promise((resolve) => server.listen(0, "127.0.0.1", () => resolve(server)));
}

/** Each view: a name and the clicks that reach it from the start page (the first device's Overview). */
const views = [
  { name: "overview", go: async () => {} },
  {
    name: "photos",
    go: async (page) => {
      await page.getByRole("tab", { name: "Photos" }).click();
      await page.waitForFunction(() => document.querySelectorAll("img").length >= 12);
    },
  },
  {
    name: "backups",
    go: async (page) => {
      await page.getByRole("button", { name: "Backups" }).click();
      await page.getByText("Kitchen iPad").first().waitFor();
    },
  },
  {
    name: "messages",
    go: async (page) => {
      await page.getByRole("button", { name: "Backups" }).click();
      await page.getByRole("button", { name: "Open", exact: true }).first().click();
      await page.getByRole("tab", { name: "Messages" }).click();
      await page.getByText("Priya Shah").first().click();
      await page.getByText("Perfect, see you at 7 then").last().waitFor();
    },
  },
];

const npm = process.platform === "win32" ? "npm.cmd" : "npm";
execFileSync(npm, ["run", "build"], { cwd: root, stdio: "inherit", shell: process.platform === "win32" });
mkdirSync(outDir, { recursive: true });
const server = await serve(dist);
const url = `http://127.0.0.1:${server.address().port}/`;
const version = releaseVersion();
const browser = await chromium.launch();
try {
  for (const scheme of ["light", "dark"]) {
    for (const view of views) {
      const page = await browser.newPage({ viewport: SIZE, deviceScaleFactor: 2, colorScheme: scheme });
      await page.addInitScript((v) => (window.__SCREENSHOT_VERSION__ = v), version);
      await page.addInitScript({ path: join(root, "assets", "screenshot-mock.js") });
      await page.goto(url);
      await page.getByText("Alex's iPhone").first().waitFor();
      await page.getByText("Battery").first().waitFor();
      await view.go(page);
      await page.mouse.move(0, SIZE.height - 1);
      await page.waitForTimeout(400);
      const file = join(outDir, `${view.name}-${scheme}.png`);
      await page.screenshot({ path: file });
      console.log(`Saved ${file}`);
      await page.close();
    }
  }
} finally {
  await browser.close();
  server.close();
}
