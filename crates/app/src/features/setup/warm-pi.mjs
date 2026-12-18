// Run only with the managed node.exe from its installation directory with a
// clean environment. Keep the same TEMP as Pi; no agent home or credentials
// are needed. Match Pi's async Jiti loader without importing any TS.
import { lstatSync, readFileSync, readdirSync } from "node:fs";
import { createRequire } from "node:module";
import { tmpdir } from "node:os";
import { dirname, join } from "node:path";

// Don't follow junctions out of the managed installation or resolve modules
// from the working directory. Directory entries below also skip symlinks.
function directory(parent, name) {
  const path = join(parent, name);
  if (!lstatSync(path).isDirectory()) throw new Error(`Expected managed directory: ${path}`);
  return path;
}

const modules = directory(dirname(process.execPath), "node_modules");
const core = directory(modules, "gentle-pi");
const jitiPath = directory(directory(core, "node_modules"), "jiti");
const { createJiti } = createRequire(import.meta.url)(jitiPath);
const jiti = createJiti(join(core, "package.json"), {
  moduleCache: false,
  tryNative: false,
  fsCache: join(tmpdir(), "jiti"),
});

let count = 0;
function warm(dir) {
  for (const entry of readdirSync(dir, { withFileTypes: true })) {
    const filename = join(dir, entry.name);
    if (entry.isDirectory() && entry.name !== "node_modules") {
      warm(filename);
    } else if (entry.isFile() && entry.name.endsWith(".ts") && !entry.name.endsWith(".d.ts")) {
      // Jiti's import path uses forward slashes for cache keys even on Windows.
      jiti.transform({
        source: readFileSync(filename, "utf8"),
        filename: filename.replaceAll("\\", "/"),
        ts: true,
        async: true,
      });
      count++;
    }
  }
}
warm(directory(core, "extensions"));
warm(directory(core, "lib"));
console.log(`${count} managed TS files; peak RSS ${Math.round(process.resourceUsage().maxRSS / 1024)} MiB`);
