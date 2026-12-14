// UI tests. Run `npm run test:ui`, which builds the interface first.
// Opens the real interface (dist/) in Playwright's Chromium with the made-up sample data in
// assets/screenshot-mock.js standing in for the Rust side, and checks that the main screens
// work and that no page error happens. Uses Node's own test runner.

import { after, before, describe, test } from "node:test";
import assert from "node:assert/strict";
import { createReadStream, existsSync, statSync } from "node:fs";
import { createServer } from "node:http";
import { dirname, extname, join, normalize, sep } from "node:path";
import { fileURLToPath } from "node:url";
import { chromium } from "playwright";

const root = join(dirname(fileURLToPath(import.meta.url)), "..");
const dist = join(root, "dist");
const mock = join(root, "assets", "screenshot-mock.js");
const types = { ".html": "text/html", ".js": "text/javascript", ".css": "text/css", ".svg": "image/svg+xml", ".txt": "text/plain" };

let server;
let browser;
let url;

before(async () => {
  assert.ok(existsSync(join(dist, "index.html")), "Build the interface first: npm run build");
  server = createServer((req, res) => {
    let file = normalize(join(dist, decodeURIComponent(new URL(req.url, "http://x").pathname)));
    if (!file.startsWith(dist + sep) && file !== dist) return res.writeHead(403).end();
    if (!existsSync(file) || statSync(file).isDirectory()) file = join(dist, "index.html");
    res.writeHead(200, { "content-type": types[extname(file)] ?? "application/octet-stream" });
    createReadStream(file).pipe(res);
  });
  await new Promise((r) => server.listen(0, "127.0.0.1", r));
  url = `http://127.0.0.1:${server.address().port}/`;
  browser = await chromium.launch();
});

after(async () => {
  await browser?.close();
  server?.close();
});

/**
 * Opens the app on the first device's Overview. `overrides` replaces stand-in commands:
 * { command: (args) => value }, or a value to return. Returns the page and its page errors.
 */
async function openApp(overrides = {}) {
  const page = await browser.newPage({ viewport: { width: 1120, height: 760 } });
  const errors = [];
  page.on("pageerror", (e) => errors.push(String(e)));
  await page.addInitScript({ path: mock });
  await page.addInitScript((o) => {
    const real = window.__TAURI_INTERNALS__.invoke;
    window.__TAURI_INTERNALS__.invoke = async (cmd, args) => {
      if (cmd in o) {
        const v = o[cmd];
        if (v && typeof v === "object" && "throw" in v) throw v.throw;
        return v;
      }
      return real(cmd, args);
    };
  }, overrides);
  await page.goto(url);
  await page.getByText("Battery").first().waitFor();
  return { page, errors };
}

async function openBackup(page) {
  await page.getByRole("button", { name: "Backups" }).click();
  await page.getByRole("button", { name: "Open", exact: true }).first().click();
  await page.getByRole("tab", { name: "Calendars" }).waitFor();
}

describe("start", () => {
  test("both Overview cards have their inner padding", async () => {
    const { page } = await openApp();
    const pad = (sel) => page.locator(sel).first().evaluate((el) => getComputedStyle(el).paddingLeft);
    assert.equal(await pad("section.plate"), "24px", "storage card");
    assert.equal(await pad("section.battery"), "24px", "battery card");
    await page.close();
  });

  test("shows the device and its Overview", async () => {
    const { page, errors } = await openApp();
    await page.getByText("Alex's iPhone").first().waitFor();
    assert.deepEqual(errors, []);
    await page.close();
  });
});

describe("backups", () => {
  test("lists each backup with Verify, Open and Restore", async () => {
    const { page, errors } = await openApp();
    await page.getByRole("button", { name: "Backups" }).click();
    await page.getByText("Kitchen iPad").first().waitFor();
    assert.equal(await page.getByRole("button", { name: "Verify" }).count(), 4);
    assert.equal(await page.getByRole("button", { name: "Open", exact: true }).count(), 4);
    assert.deepEqual(errors, []);
    await page.close();
  });

  test("every backup's buttons fit in the window, down to the 900-px minimum", async () => {
    const { page } = await openApp();
    await page.getByRole("button", { name: "Backups" }).click();
    await page.getByText("Kitchen iPad").first().waitFor();
    for (const width of [1120, 900]) {
      await page.setViewportSize({ width, height: 760 });
      await page.waitForTimeout(100);
      const card = page.locator(".card.scroll").first();
      const { inner, needed } = await card.evaluate((el) => ({ inner: el.clientWidth, needed: el.scrollWidth }));
      assert.ok(needed <= inner, `at ${width} px the table needs ${needed} px but has ${inner} px`);
    }
    await page.close();
  });

  test("Verify asks for the password of an encrypted backup when none is saved", async () => {
    const { page } = await openApp({ saved_password: false });
    await page.getByRole("button", { name: "Backups" }).click();
    await page.getByRole("button", { name: "Verify" }).first().click();
    await page.getByText("This backup is encrypted, so the check needs its password").waitFor();
    await page.getByText("Forgot the password?").waitFor();
    await page.getByLabel("Backup password").fill("secret");
    await page.getByRole("button", { name: "Verify", exact: true }).last().click();
    await page.getByText("Verified: all 182,406 files are complete.").waitFor();
    await page.close();
  });

  test("an encrypted backup asks for its password, with help for a forgotten one", async () => {
    const { page } = await openApp({ backup_open: { throw: "This backup is encrypted. Enter its password." } });
    await page.getByRole("button", { name: "Backups" }).click();
    await page.getByRole("button", { name: "Open", exact: true }).first().click();
    await page.getByText("Unlock the backup of").waitFor();
    await page.getByText("Forgot the password?").click();
    await page.getByText("Reset All Settings").first().waitFor();
    await page.close();
  });
});

describe("an open backup", () => {
  const tabs = [
    ["Messages", "Perfect, see you at 7 then"],
    ["Contacts", "Northside Dental"],
    ["Calendars", "Team planning"],
    ["Notes", "Trip ideas"],
    ["Calls", "Northside Dental"],
    ["Voicemail", "Priya Shah"],
    ["Voice Memos", "Band practice"],
    ["Safari", "Leeds weather forecast"],
  ];
  for (const [tab, text] of tabs) {
    test(`the ${tab} tab shows its data`, async () => {
      const { page, errors } = await openApp();
      await openBackup(page);
      await page.getByRole("tab", { name: tab, exact: true }).click();
      await page.getByText(text).first().waitFor();
      assert.deepEqual(errors, []);
      await page.close();
    });
  }

  test("Check data lists each kind of data", async () => {
    const { page, errors } = await openApp();
    await openBackup(page);
    await page.getByRole("button", { name: "Check data" }).click();
    await page.getByText("6 conversations (904 messages)").waitFor();
    await page.getByText("Not in this backup").waitFor();
    assert.equal(await page.getByRole("button", { name: "Report a Problem" }).count(), 0, "no errors, no report button");
    assert.deepEqual(errors, []);
    await page.close();
  });

  test("Check data offers Report a Problem when data cannot be read", async () => {
    const { page } = await openApp({
      backup_check: [{ name: "Notes", state: "error", detail: "Could not read notes: no such table" }],
    });
    await openBackup(page);
    await page.getByRole("button", { name: "Check data" }).click();
    await page.getByText("Could not read notes: no such table").waitFor();
    await page.getByRole("button", { name: "Report a Problem" }).waitFor();
    await page.close();
  });

  test("Restore selected data needs at least one kind ticked", async () => {
    const { page, errors } = await openApp();
    await openBackup(page);
    await page.getByRole("button", { name: "Restore selected data…" }).click();
    const go = page.getByRole("button", { name: "Restore to device…" });
    await go.waitFor();
    assert.equal(await go.isDisabled(), true);
    await page.getByLabel("Contacts").check();
    assert.equal(await go.isDisabled(), false);
    await go.click();
    await page.getByText("will be replaced with the copy from this backup").waitFor();
    assert.deepEqual(errors, []);
    await page.close();
  });

  test("Export everything refuses a start date after the end date", async () => {
    const { page } = await openApp();
    await openBackup(page);
    await page.getByRole("button", { name: "Export everything…" }).click();
    await page.locator('input[type="date"]').first().fill("2026-12-10");
    await page.locator('input[type="date"]').last().fill("2026-12-01");
    await page.getByText("The start date is after the end date.").waitFor();
    assert.equal(await page.getByRole("button", { name: "Choose folder…" }).isDisabled(), true);
    await page.close();
  });

  test("only one panel is open at a time", async () => {
    const { page } = await openApp();
    await openBackup(page);
    await page.getByRole("button", { name: "Check data" }).click();
    await page.getByText("6 conversations (904 messages)").waitFor();
    await page.getByRole("button", { name: "Export everything…" }).click();
    await page.getByText("Saves the chosen data into one new folder").waitFor();
    assert.equal(await page.getByText("6 conversations (904 messages)").count(), 0);
    await page.close();
  });
});

describe("the Backup tab", () => {
  test("warns that the device encrypts its backups when no password is saved", async () => {
    const { page } = await openApp({ saved_password: false });
    await page.getByRole("tab", { name: "Backup", exact: true }).click();
    await page.getByText("This device encrypts its backups").waitFor();
    await page.close();
  });

  test("warns before a backup when the drive is nearly full", async () => {
    const { page } = await openApp({ backup_space: { free: 3e9, needed: 110e9, first: true } });
    await page.getByRole("tab", { name: "Backup", exact: true }).click();
    await page.getByRole("button", { name: "Back up now" }).click();
    await page.getByText("Not much space for this backup").waitFor();
    await page.getByText("can need up to 110 GB").waitFor();
    await page.getByRole("button", { name: "Cancel" }).click();
    await page.close();
  });

  test("backs up without asking when there is room, and reports the check", async () => {
    const { page } = await openApp();
    await page.getByRole("tab", { name: "Backup", exact: true }).click();
    await page.getByRole("button", { name: "Back up now" }).click();
    await page.getByText("Verified: all 182,406 files are complete.").waitFor();
    assert.equal(await page.getByText("Not much space for this backup").count(), 0);
    await page.close();
  });
});

describe("versions", () => {
  test("an open backup has a Photos tab with its photos and albums", async () => {
    const { page, errors } = await openApp();
    await openBackup(page);
    await page.getByRole("tab", { name: "Photos", exact: true }).click();
    await page.getByText("18 items").waitFor();
    await page.getByRole("combobox", { name: "Album" }).waitFor();
    await page.locator(".tile").first().click();
    await page.getByText("1 selected").waitFor();
    await page.getByText("does not change or delete photos in the backup").waitFor();
    assert.deepEqual(errors, []);
    await page.close();
  });

  test("keep-rules are off by default and saved when turned on", async () => {
    const { page, errors } = await openApp();
    await page.evaluate(() => {
      window.__saved = [];
      const real = window.__TAURI_INTERNALS__.invoke;
      window.__TAURI_INTERNALS__.invoke = async (cmd, args) => {
        if (cmd === "set_keep_rules") window.__saved.push(args.rules);
        return real(cmd, args);
      };
    });
    await page.getByRole("button", { name: "Settings" }).click();
    const box = page.getByLabel("Use keep-rules");
    await box.waitFor();
    assert.equal(await box.isChecked(), false);
    assert.equal(await page.locator('input[type="number"]').first().isDisabled(), true);
    await box.check();
    const saved = await page.evaluate(() => window.__saved);
    assert.equal(saved.at(-1).enabled, true);
    assert.equal(saved.at(-1).days, 14);
    assert.deepEqual(errors, []);
    await page.close();
  });

  test("Tidy up shows the versions first and moves them only after confirming", async () => {
    const { page, errors } = await openApp({ keep_rules: { enabled: true, days: 14, weeks: 12, months: 24, yearly: true } });
    await page.getByRole("button", { name: "Backups" }).click();
    await page.getByRole("button", { name: "Tidy up versions…" }).click();
    await page.getByText("Move 1 old version to the").waitFor();
    await page.getByText("Alex's iPhone · ").first().waitFor();
    await page.getByRole("dialog").getByRole("button", { name: /^Move to/ }).click();
    await page.getByText("Moved 1 old version to the Trash.").waitFor();
    assert.deepEqual(errors, []);
    await page.close();
  });

  test("Tidy up is hidden while keep-rules are off", async () => {
    const { page } = await openApp();
    await page.getByRole("button", { name: "Backups" }).click();
    await page.getByText("Kitchen iPad").first().waitFor();
    assert.equal(await page.getByRole("button", { name: "Tidy up versions…" }).count(), 0);
    await page.close();
  });

  test("Compare shows what was added and removed between two backups", async () => {
    const { page, errors } = await openApp();
    await page.getByRole("button", { name: "Backups" }).click();
    await page.getByRole("button", { name: "Compare" }).first().click();
    await page.getByText("Compare backups of Alex's iPhone").waitFor();
    await page.getByRole("button", { name: "Compare", exact: true }).click();
    await page.getByText("4 added · 2 removed").waitFor();
    await page.getByText("− IMG_4105.HEIC (14 Nov 2026, 10:21)").waitFor();
    await page.getByText("No changes: Contacts.").waitFor();
    await page.getByText("In neither backup: WhatsApp Business.").waitFor();
    assert.deepEqual(errors, []);
    await page.close();
  });

  test("Compare asks for the password when the backups are encrypted", async () => {
    const { page } = await openApp({ saved_password: false, compare_backups: { throw: "This backup is encrypted. Enter its password." } });
    await page.getByRole("button", { name: "Backups" }).click();
    await page.getByRole("button", { name: "Compare" }).first().click();
    await page.getByLabel("Backup password").waitFor();
    assert.equal(await page.getByRole("button", { name: "Compare", exact: true }).isDisabled(), true);
    await page.getByLabel("Backup password").fill("secret");
    assert.equal(await page.getByRole("button", { name: "Compare", exact: true }).isDisabled(), false);
    await page.close();
  });
});

describe("more data and device tools", () => {
  test("the Reminders tab shows open reminders first and can show completed ones", async () => {
    const { page, errors } = await openApp();
    await openBackup(page);
    await page.getByRole("tab", { name: "Reminders", exact: true }).click();
    await page.getByText("Buy milk and eggs").waitFor();
    assert.equal(await page.getByText("Send the report").count(), 0, "completed are hidden at first");
    await page.getByRole("combobox", { name: "Show" }).selectOption("all");
    await page.getByText("Send the report").waitFor();
    assert.deepEqual(errors, []);
    await page.close();
  });

  test("the Health tab lists kinds and charts the chosen one per day", async () => {
    const { page, errors } = await openApp();
    await openBackup(page);
    await page.getByRole("tab", { name: "Health", exact: true }).click();
    await page.getByText("Total per day, last 30 days with data").waitFor();
    assert.equal(await page.locator("svg.chart rect").count(), 30);
    await page.getByText("Health data type 141").waitFor();
    await page.getByRole("button", { name: /Heart rate/ }).click();
    await page.getByText("Average per day").waitFor();
    assert.deepEqual(errors, []);
    await page.close();
  });

  test("the Overview shows battery health over time", async () => {
    const { page, errors } = await openApp();
    await page.getByText("Battery health over time").waitFor();
    await page.getByText("2026-02-01 · 96%").waitFor();
    await page.getByText("2026-12-01 · 91%").waitFor();
    assert.deepEqual(errors, []);
    await page.close();
  });

  test("the Apps tab lists the largest apps first", async () => {
    const { page, errors } = await openApp();
    await page.getByRole("tab", { name: "Apps", exact: true }).click();
    await page.getByText("Chatter").waitFor();
    const names = await page.locator(".app-text span:first-child").allTextContents();
    assert.deepEqual(names, ["Chatter", "Photo Studio", "Trail Maps", "Notebook"]);
    await page.getByRole("combobox", { name: "Sort" }).selectOption("name");
    const byName = await page.locator(".app-text span:first-child").allTextContents();
    assert.deepEqual(byName, ["Chatter", "Notebook", "Photo Studio", "Trail Maps"]);
    assert.deepEqual(errors, []);
    await page.close();
  });

  test("Wi-Fi sync can be turned on from the Backup tab", async () => {
    const { page, errors } = await openApp();
    await page.getByRole("tab", { name: "Backup", exact: true }).click();
    await page.getByText("Off. Turn it on to back up over Wi-Fi").waitFor();
    await page.getByRole("button", { name: "Turn on" }).last().click();
    await page.getByText("you can back it up without the cable").waitFor();
    assert.deepEqual(errors, []);
    await page.close();
  });
});
