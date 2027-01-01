// node chromium.mjs <folder> <name or address>…: pictures of pages in Chromium, to compare Ocelot with
import { spawn } from "node:child_process"; import fs from "node:fs"; import os from "node:os"; import path from "node:path";
const base = os.homedir() + "/.cache/ms-playwright/", kind = fs.readdirSync(base).find((name) => name.startsWith("chromium_headless"));
const program = base + kind + "/" + fs.readdirSync(base + kind).find((name) => name.startsWith("chrome")) + "/chrome-headless-shell";
const sites = new Map(fs.readFileSync(import.meta.dirname + "/sites.txt", "utf8").trim().split("\n").map((line) => line.split(" ")));
const [out, ...wanted] = process.argv.slice(2);
fs.mkdirSync(out, { recursive: true });
await Promise.all(wanted.map(async (name) => {
  const home = fs.mkdtempSync(os.tmpdir() + "/shot-"), file = path.resolve(out, name.replace(/\W+/g, "-") + "-chromium.png");
  const options = ["--user-data-dir=" + home, "--window-size=1200,800", "--force-dark-mode", "--hide-scrollbars", "--timeout=9000", "--screenshot=" + file, sites.get(name) ?? name];
  await new Promise((done) => {
    const child = spawn(program, options, { stdio: "ignore", env: { PATH: "/usr/bin", HOME: home, LANG: "en_US.UTF-8" } });
    const late = setTimeout(() => child.kill("SIGKILL"), 30000);
    child.on("close", () => { clearTimeout(late); done(); });
  });
  fs.rmSync(home, { recursive: true, force: true });
}));
