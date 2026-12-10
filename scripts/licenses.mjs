// Writes public/THIRD-PARTY-LICENSES.txt: the licence notices of every Rust crate and JavaScript package
// built into iDeviceX. The release workflow runs it before building; Settings > Licences shows the file.
// Usage: node scripts/licenses.mjs [rust target triple, default: this computer's]

import { execFileSync } from "node:child_process";
import { createHash } from "node:crypto";
import { existsSync, mkdirSync, readdirSync, readFileSync, writeFileSync } from "node:fs";
import { dirname, join } from "node:path";
import { fileURLToPath } from "node:url";

const root = join(dirname(fileURLToPath(import.meta.url)), "..");
const out = join(root, "public", "THIRD-PARTY-LICENSES.txt");
const LICENCE_FILE = /^(licen[cs]e|copying|notice|unlicense)([-._].*)?$/i;

/** Licence and notice files in a package folder, as { name, text }. */
function licenceFiles(dir) {
  if (!existsSync(dir)) return [];
  return readdirSync(dir)
    .filter((f) => LICENCE_FILE.test(f))
    .sort()
    .map((f) => ({ name: f, text: readFileSync(join(dir, f), "utf8").replace(/\r\n/g, "\n").trim() }))
    .filter((f) => f.text);
}

/** Rust crates linked into the app for the target: normal dependencies only, not build or test tools. */
function rustPackages(target) {
  const meta = JSON.parse(
    execFileSync(
      "cargo",
      ["metadata", "--format-version", "1", "--manifest-path", join(root, "src-tauri", "Cargo.toml"), "--filter-platform", target],
      { maxBuffer: 256 * 1024 * 1024 },
    ),
  );
  const byId = new Map(meta.packages.map((p) => [p.id, p]));
  const nodes = new Map(meta.resolve.nodes.map((n) => [n.id, n]));
  const seen = new Set();
  const queue = [meta.resolve.root];
  while (queue.length) {
    const id = queue.pop();
    for (const dep of nodes.get(id)?.deps ?? []) {
      if (!dep.dep_kinds.some((k) => k.kind === null)) continue;
      if (!seen.has(dep.pkg)) {
        seen.add(dep.pkg);
        queue.push(dep.pkg);
      }
    }
  }
  return [...seen].map((id) => {
    const p = byId.get(id);
    return {
      name: p.name,
      version: p.version,
      licence: p.license ?? (p.license_file ? "see licence file" : "not stated"),
      url: p.repository ?? "",
      files: licenceFiles(dirname(p.manifest_path)),
    };
  });
}

/** JavaScript packages bundled into the interface: the dependencies, plus the Svelte runtime. */
function jsPackages() {
  const pkg = JSON.parse(readFileSync(join(root, "package.json"), "utf8"));
  const start = [...Object.keys(pkg.dependencies ?? {}), "svelte"];
  const seen = new Map();
  const queue = [...start];
  while (queue.length) {
    const name = queue.pop();
    if (seen.has(name)) continue;
    const dir = join(root, "node_modules", name);
    const file = join(dir, "package.json");
    if (!existsSync(file)) continue;
    const p = JSON.parse(readFileSync(file, "utf8"));
    const url = typeof p.repository === "string" ? p.repository : (p.repository?.url ?? "");
    seen.set(name, { name, version: p.version, licence: p.license ?? "not stated", url, files: licenceFiles(dir) });
    queue.push(...Object.keys(p.dependencies ?? {}));
  }
  return [...seen.values()];
}

function render(packages) {
  packages.sort((a, b) => a.name.localeCompare(b.name) || a.version.localeCompare(b.version));
  // The same text (Apache-2.0 above all) is printed once, with every package that uses it.
  const texts = new Map();
  const lines = [
    "iDeviceX third-party licences",
    "",
    "iDeviceX is free software under the GNU General Public License v3 or later.",
    `It is built with the ${packages.length} open-source packages listed below. Their licence notices follow the list.`,
    "",
    "Packages",
    "--------",
  ];
  for (const p of packages) {
    lines.push(`${p.name} ${p.version}: ${p.licence}${p.url ? `, ${p.url}` : ""}`);
    if (!p.files.length) continue;
    for (const f of p.files) {
      const key = createHash("sha256").update(f.text).digest("hex");
      if (!texts.has(key)) texts.set(key, { text: f.text, users: [] });
      texts.get(key).users.push(`${p.name} ${p.version} (${f.name})`);
    }
  }
  const missing = packages.filter((p) => !p.files.length);
  if (missing.length) {
    lines.push("", `${missing.length} packages ship no licence file. Their licence is named in the list above.`);
  }
  lines.push("", "Licence texts", "-------------");
  for (const { text, users } of texts.values()) {
    lines.push("", "=".repeat(72), `Used by: ${users.join(", ")}`, "=".repeat(72), "", text);
  }
  return lines.join("\n") + "\n";
}

const target =
  process.argv[2] ??
  execFileSync("rustc", ["-vV"], { encoding: "utf8" })
    .split("\n")
    .find((l) => l.startsWith("host:"))
    .slice(5)
    .trim();
/** Fonts built into the app (src-tauri/fonts) for PDF export, with the licence file kept beside them. */
function fonts() {
  const dir = join(root, "src-tauri", "fonts");
  const file = (name) => [{ name, text: readFileSync(join(dir, name), "utf8").replace(/\r\n/g, "\n").trim() }];
  return [
    { name: "Noto Sans (font)", version: "2.x", licence: "OFL-1.1", url: "https://github.com/notofonts/latin-greek-cyrillic", files: file("OFL.txt") },
    { name: "Noto Sans Arabic (font)", version: "2.x", licence: "OFL-1.1", url: "https://github.com/notofonts/arabic", files: file("OFL-Arabic.txt") },
  ];
}

const packages = [...rustPackages(target), ...jsPackages(), ...fonts()];
mkdirSync(dirname(out), { recursive: true });
writeFileSync(out, render(packages));
console.log(`Wrote ${out}: ${packages.length} packages for ${target}`);
