// Publish the private catalog through Pi's own discovery. No hooks that run
// skills, no global install and no network. A remote copy has no local bundle.
import { existsSync, readFileSync } from "node:fs";
import { dirname, join } from "node:path";
import { fileURLToPath } from "node:url";

export default function bbcSkills(pi) {
	pi.on("resources_discover", () => {
		const [major, minor] = process.versions.node.split(".").map(Number);
		if (major < 22 || (major === 22 && minor < 18)) return;
		try {
			const root = join(dirname(fileURLToPath(import.meta.url)), "..", "toolchain", "bbc-skills");
			const version = readFileSync(join(root, "current"), "utf8").trim();
			if (!/^\d+\.\d+\.\d+$/.test(version)) return;
			const dist = join(root, version, "node_modules", "@bbcsoftwarefactory", "cli", "dist");
			const skillPaths = ["skills", "commands"].map(name => join(dist, "bundle", name));
			if (existsSync(join(dist, "bbc.js")) && skillPaths.every(path => existsSync(path))) {
				return { skillPaths };
			}
		} catch {
			// An unavailable catalog must not prevent an agent from starting.
		}
	});
}
