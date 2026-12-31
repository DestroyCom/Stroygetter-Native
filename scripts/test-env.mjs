#!/usr/bin/env node
/**
 * Runs the app of a pull request, to test it by hand. See docs/test-env.md.
 *
 *   node scripts/test-env.mjs up 17
 *   node scripts/test-env.mjs report|down 17
 *   node scripts/test-env.mjs list|clean
 *
 * Each environment is a git worktree next to the repo. The app gets its own identifier, so
 * its history, settings and logs are not those of an installed StroyGetter.
 */
import { spawnSync } from "node:child_process";
import crypto from "node:crypto";
import fs from "node:fs";
import { createRequire } from "node:module";
import os from "node:os";
import path from "node:path";

const IDENTIFIER = "eu.stroyco.stroygetter-native.test";
const CONFIG_FILE = "test-env.tauri.json";
const YTDLP_MAX_AGE_MS = 24 * 60 * 60 * 1000;
const RELEASES = {
  ytdlp: "https://github.com/yt-dlp/yt-dlp/releases/latest/download",
  bgutil: "https://github.com/jim60105/bgutil-ytdlp-pot-provider-rs/releases/latest/download",
};
// Same files as .github/workflows/release.yml
const TARGETS = {
  "darwin-arm64": { triple: "aarch64-apple-darwin", ytdlp: "yt-dlp_macos", bgutil: "bgutil-pot-macos-aarch64", ext: "" },
  "win32-x64": { triple: "x86_64-pc-windows-msvc", ytdlp: "yt-dlp.exe", bgutil: "bgutil-pot-windows-x86_64.exe", ext: ".exe" },
  "linux-x64": { triple: "x86_64-unknown-linux-gnu", ytdlp: "yt-dlp_linux", bgutil: "bgutil-pot-linux-x86_64", ext: "" },
};
const USAGE = `Usage: node scripts/test-env.mjs <command>
  up <pr|branch>      Start the app (again: update it to the latest commit first)
  report <pr|branch>  Write a test report to fill in
  down <pr|branch>    Remove its files
  list                List the environments
  clean               Remove the shared binaries and Rust build cache (several GB)`;

function fail(message) {
  console.error(message);
  process.exit(1);
}

function run(cmd, args, { cwd, env, capture = false } = {}) {
  // On Windows, npm and npx are .cmd files, which only start through a shell
  const shell = process.platform === "win32" && (cmd === "npm" || cmd === "npx");
  const res = spawnSync(cmd, args, {
    cwd,
    shell,
    env: { ...process.env, ...env },
    encoding: "utf8",
    stdio: capture ? ["ignore", "pipe", "pipe"] : "inherit",
  });
  if (res.error) fail(`Could not run ${cmd}: ${res.error.message}`);
  if (res.status !== 0) fail(`${cmd} ${args[0]} failed (exit code ${res.status})\n${res.stderr ?? ""}`);
  return capture ? res.stdout.trim() : "";
}

// The main checkout, even when this runs from another worktree
const repo = path.dirname(
  run("git", ["rev-parse", "--path-format=absolute", "--git-common-dir"], {
    cwd: import.meta.dirname,
    capture: true,
  }),
);
const envsRoot = path.join(path.dirname(repo), `${path.basename(repo)}-test-envs`);
const cacheDir = path.join(envsRoot, ".cache");

function getEnv(target) {
  if (!target || !/^\w[\w./-]*$/.test(target)) fail(USAGE);
  const isPr = /^\d+$/.test(target);
  // The hash tells apart branches with the same slug (feat/a, feat-a)
  const slug = target.toLowerCase().replace(/[^a-z0-9]+/g, "-");
  const hash = crypto.createHash("sha256").update(target).digest("hex").slice(0, 6);
  const name = isPr ? `pr-${target}` : `branch-${slug}-${hash}`;
  return { name, dir: path.join(envsRoot, name), ref: isPr ? `pull/${target}/head` : target };
}

function requireEnv(env) {
  if (!fs.existsSync(env.dir)) fail(`No environment "${env.name}". Create it with: up <pr|branch>`);
}

async function get(url) {
  const res = await fetch(url);
  if (!res.ok) fail(`Download failed (HTTP ${res.status}): ${url}`);
  return Buffer.from(await res.arrayBuffer());
}

/** Writes through a temporary name, so an interrupted download is never reused. */
function saveExecutable(file, data) {
  fs.writeFileSync(`${file}.part`, data, { mode: 0o755 });
  fs.renameSync(`${file}.part`, file);
}

async function installSidecars(dir) {
  const target = TARGETS[`${process.platform}-${process.arch}`];
  if (!target) fail(`Unsupported system: ${process.platform} ${process.arch}`);
  const fileName = (bin) => `${bin}-${target.triple}${target.ext}`;
  const cached = (bin) => path.join(cacheDir, fileName(bin));
  fs.mkdirSync(cacheDir, { recursive: true });

  // Sites change often: test with the yt-dlp a release would ship today
  const ytdlp = cached("yt-dlp");
  if (!fs.existsSync(ytdlp) || Date.now() - fs.statSync(ytdlp).mtimeMs > YTDLP_MAX_AGE_MS) {
    console.log("Downloading yt-dlp…");
    const [data, sums] = await Promise.all([
      get(`${RELEASES.ytdlp}/${target.ytdlp}`),
      get(`${RELEASES.ytdlp}/SHA2-256SUMS`),
    ]);
    const line = sums.toString().split("\n").find((l) => l.trim().split(/\s+/)[1] === target.ytdlp);
    const actual = crypto.createHash("sha256").update(data).digest("hex");
    if (line?.trim().split(/\s+/)[0] !== actual) fail("yt-dlp: the checksum does not match");
    saveExecutable(ytdlp, data);
  }
  if (!fs.existsSync(cached("bgutil-pot"))) {
    console.log("Downloading bgutil-pot…");
    saveExecutable(cached("bgutil-pot"), await get(`${RELEASES.bgutil}/${target.bgutil}`));
  }

  const binaries = path.join(dir, "src-tauri", "binaries");
  for (const bin of ["yt-dlp", "bgutil-pot"]) fs.copyFileSync(cached(bin), path.join(binaries, fileName(bin)));
  // Installed by `npm ci`
  const ffmpeg = createRequire(path.join(dir, "package.json"))("ffmpeg-static");
  fs.copyFileSync(ffmpeg, path.join(binaries, fileName("ffmpeg")));
  // Declared in tauri.linux.conf.json. Empty here: the system's OpenSSL 3 is used.
  if (process.platform === "linux") {
    fs.mkdirSync(path.join(binaries, "bgutil-pot-libs"), { recursive: true });
    fs.writeFileSync(path.join(binaries, "bgutil-pot-libs", ".placeholder"), "");
  }
}

async function up(env) {
  run("git", ["fetch", "origin", env.ref], { cwd: repo });
  const sha = run("git", ["rev-parse", "FETCH_HEAD"], { cwd: repo, capture: true });
  if (fs.existsSync(env.dir)) {
    run("git", ["checkout", "--detach", sha], { cwd: env.dir });
  } else {
    run("git", ["worktree", "add", "--detach", env.dir, sha], { cwd: repo });
  }
  run("npm", ["ci"], { cwd: env.dir });
  await installSidecars(env.dir);

  const config = { productName: "StroyGetter Test", identifier: IDENTIFIER };
  fs.writeFileSync(path.join(env.dir, CONFIG_FILE), JSON.stringify(config));
  console.log(`\nStarting ${env.name} (${sha.slice(0, 7)}). Close the app to stop.`);
  run("npx", ["tauri", "dev", "--config", CONFIG_FILE], {
    cwd: env.dir,
    // Rust cache shared by all environments: only the first build compiles every dependency.
    // Empty DSNs and Umami ID, even if the developer exports them: tests must send nothing
    env: {
      CARGO_TARGET_DIR: path.join(cacheDir, "target"),
      GLITCHTIP_DSN: "",
      VITE_GLITCHTIP_DSN: "",
      VITE_UMAMI_WEBSITE_ID: "",
    },
  });
}

/** Where tauri-plugin-log writes, per system. */
function appLogDir() {
  const home = os.homedir();
  if (process.platform === "darwin") return path.join(home, "Library", "Logs", IDENTIFIER);
  if (process.platform === "win32") {
    return path.join(process.env.LOCALAPPDATA ?? path.join(home, "AppData", "Local"), IDENTIFIER, "logs");
  }
  return path.join(process.env.XDG_DATA_HOME ?? path.join(home, ".local", "share"), IDENTIFIER, "logs");
}

function readLog() {
  const file = path.join(appLogDir(), "stroygetter.log");
  return fs.existsSync(file) ? fs.readFileSync(file, "utf8") : null;
}

function report(env) {
  requireEnv(env);
  const commit = run("git", ["log", "-1", "--format=%h %s"], { cwd: env.dir, capture: true });
  const log = readLog();
  const problems = (log ?? "")
    .split("\n")
    .filter((line) => /\b(?:WARN|ERROR)\b/.test(line))
    .slice(-40)
    .map((line) => line.slice(0, 1000));
  const now = new Date();
  const stamp = now.toISOString().slice(0, 19).replace(/[:T]/g, "-");
  const file = path.join(envsRoot, "reports", `native-${env.name}-${stamp}.md`);
  fs.mkdirSync(path.dirname(file), { recursive: true });
  fs.writeFileSync(
    file,
    `# Test report: StroyGetter Native, ${env.name}

- Date: ${now.toISOString()}
- Commit: ${commit}
- System: ${os.type()} ${os.release()} (${os.arch()})

## Results

| Test | Link | Result | Notes |
| --- | --- | --- | --- |

## Warnings and errors in the logs

The log is shared by all test environments: check the times.

\`\`\`\`text
${log === null ? "No log file found" : problems.join("\n") || "None"}
\`\`\`\`
`,
    { flag: "wx" }, // never replace a report already filled in
  );
  console.log(file);
}

function down(env) {
  requireEnv(env);
  run("git", ["worktree", "remove", "--force", env.dir], { cwd: repo });
  console.log(`${env.name} removed`);
}

function list() {
  const entries = fs.existsSync(envsRoot) ? fs.readdirSync(envsRoot) : [];
  const envs = entries.filter((e) => fs.existsSync(path.join(envsRoot, e, ".git")));
  console.log(envs.join("\n") || "No test environment");
}

const [command, target] = process.argv.slice(2);
switch (command) {
  case "up":
    await up(getEnv(target));
    break;
  case "report":
    report(getEnv(target));
    break;
  case "down":
    down(getEnv(target));
    break;
  case "list":
    list();
    break;
  case "clean":
    fs.rmSync(cacheDir, { recursive: true, force: true });
    console.log("Cache removed");
    break;
  default:
    fail(USAGE);
}
