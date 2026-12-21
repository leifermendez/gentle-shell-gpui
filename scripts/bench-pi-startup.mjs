// Windows: node scripts/bench-pi-startup.mjs [--canvas]
// Only the bundled RPC runtime is exercised. Never launch a shell or send a prompt.
import { execFileSync, spawn } from "node:child_process";
import { createHash } from "node:crypto";
import { once } from "node:events";
import { lstatSync, mkdirSync, mkdtempSync, readdirSync, readFileSync, rmSync } from "node:fs";
import { tmpdir } from "node:os";
import { join } from "node:path";
import { createInterface } from "node:readline";
import { fileURLToPath } from "node:url";

if (process.platform !== "win32" || process.argv.slice(2).some(arg => arg !== "--canvas")) {
  throw new Error("Windows only: node scripts/bench-pi-startup.mjs [--canvas]");
}
const app = join(process.env.APPDATA, "bbc-shell");
const runtime = join(app, "toolchain", "node");
const node = join(runtime, "node.exe");
const core = join(runtime, "node_modules", "gentle-pi");
const cli = join(core, "node_modules", "@earendil-works", "pi-coding-agent", "dist", "bundle", "cli.js");
const extensions = ["gentle-ui", "gentle-browser", "gentle-screen"];
if (process.argv.includes("--canvas")) extensions.push("gentle-canvas");
extensions.push("bbc-skills");
const args = [
  cli, "--mode", "rpc", "--offline", "--no-session", "--no-context-files",
  "--provider", "openai", "--model", "gpt-4o", "-e", core,
  ...extensions.flatMap(name => ["--extension", join(app, "extensions", `${name}.ts`)]),
];
for (const file of [node, cli, ...args.filter(arg => arg.endsWith(".ts"))]) {
  if (!lstatSync(file).isFile()) throw new Error(`Expected managed file: ${file}`);
}

function isolated(root) {
  const cwd = join(root, "empty");
  mkdirSync(cwd);
  const env = {
    SystemRoot: process.env.SystemRoot, PATH: `${runtime};${process.env.SystemRoot}\\System32`,
    TEMP: root, TMP: root, APPDATA: root, LOCALAPPDATA: root, HOME: root, USERPROFILE: root,
    PI_CODING_AGENT_DIR: join(root, "agent"), PI_TIMING: "1", PI_OFFLINE: "1",
    GENTLE_SHELL_INTERACTIVE_HOST: "1", OPENAI_API_KEY: "offline-test-not-a-key",
  };
  return { cwd, env, windowsHide: true, timeout: 90000 };
}

async function probe(label, options) {
  const start = performance.now();
  const child = spawn(node, args, options);
  let elapsed;
  let stderr = "";
  child.stderr.setEncoding("utf8").on("data", chunk => { stderr += chunk; });
  child.stdin.on("error", () => {}); // Early exit is reported with stderr below.
  createInterface({ input: child.stdout }).on("line", line => {
    if (!line.startsWith("{")) return;
    let message;
    try {
      message = JSON.parse(line);
    } catch {
      child.kill();
      return;
    }
    if (message.type !== "response" || message.id !== "bench") return;
    if (message.command === "get_state" && message.success === true &&
        message.data?.model?.provider === "openai" && message.data.model.id === "gpt-4o") {
      elapsed = performance.now() - start;
    }
    child.stdin.end();
  });
  child.stdin.write('{"id":"bench","type":"get_state"}\n');
  const [code, signal] = await once(child, "close");
  const imports = ["gentle-shell", "gentle-desktop-rpc", ...extensions];
  if (code !== 0 || !elapsed || /failed to load extension/i.test(stderr) ||
      !imports.every(name => stderr.includes(`${name}.ts factory:`))) {
    throw new Error(`${label}: invalid get_state or child exit ${code ?? signal}\n${stderr}`);
  }
  const files = cache(options);
  console.log(`${label}: ${elapsed.toFixed(0)} ms to get_state; ${files.size} Jiti cache files`);
  return files;
}

function cache(options) {
  const dir = join(options.env.TEMP, "jiti");
  return new Map(readdirSync(dir).map(name => [
    name, createHash("sha256").update(readFileSync(join(dir, name))).digest("hex"),
  ]));
}

const root = mkdtempSync(join(tmpdir(), "pi-startup-"));
try {
  const prepared = isolated(mkdtempSync(join(root, "prepared-")));
  const helper = fileURLToPath(new URL("../crates/app/src/features/setup/warm-pi.mjs", import.meta.url));
  const start = performance.now();
  const { SystemRoot, TEMP, TMP } = prepared.env;
  const result = execFileSync(node, [
    "--max-old-space-size=96", "--max-semi-space-size=4",
    "--input-type=module", "--eval", readFileSync(helper, "utf8"),
  ], { ...prepared, cwd: runtime, env: { SystemRoot, TEMP, TMP }, encoding: "utf8" });
  console.log(`precompile: ${(performance.now() - start).toFixed(0)} ms; ${result.trim()}`);
  const cached = cache(prepared);
  await probe("precompiled", prepared);
  const baseline = isolated(mkdtempSync(join(root, "baseline-")));
  const cold = await probe("cold", baseline);
  await probe("warm", baseline);
  const common = [...cold.keys()].filter(name => cached.has(name));
  console.log(`cache coverage: ${common.length}/${cold.size}`);
  const mismatches = common.filter(name => cached.get(name) !== cold.get(name));
  // Only the explicitly requested app extensions should need new transforms.
  if (mismatches.length || common.length < cold.size - extensions.length || !common.length) {
    throw new Error(`Invalid Jiti cache overlap; ${mismatches.length} differing transforms`);
  }
} finally {
  rmSync(root, { recursive: true, force: true, maxRetries: 3 });
}
