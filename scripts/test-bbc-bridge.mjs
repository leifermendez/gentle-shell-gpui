// node scripts/test-bbc-bridge.mjs (Node >= 22.18, tar): shipped validators, argv-checking fake CLI.
// Add --managed <toolchain directory> to exercise installed Pi and the offline CLI in isolation.
import assert from "node:assert/strict";
import { execFileSync } from "node:child_process";
import { copyFileSync, cpSync, mkdirSync, mkdtempSync, readdirSync, writeFileSync } from "node:fs";
import { rm } from "node:fs/promises";
import { homedir, tmpdir } from "node:os";
import { join, resolve } from "node:path";
import { pathToFileURL } from "node:url";

const app = join(import.meta.dirname, "../crates/app");
if (process.argv[2] === "--isolated-pi") {
	await checkPi();
	process.exit(0);
}
const dir = mkdtempSync(join(tmpdir(), "bbc bridge "));
const root = join(dir, "toolchain/bbc-skills");
if (process.argv[2] === "--managed") {
	try {
		const toolchain = resolve(process.argv[3]);
		const cwd = join(dir, "empty");
		const home = join(dir, "home");
		for (const path of [cwd, home, join(dir, "extensions")]) mkdirSync(path);
		copyFileSync(join(app, "src/features/setup/bbc-skills.ts"), join(dir, "extensions/bbc-skills.ts"));
		const version = "3.15.1";
		cpSync(join(toolchain, "bbc-skills", version, "node_modules"), join(root, version, "node_modules"), { recursive: true });
		writeFileSync(join(root, "current"), version);
		const node = join(toolchain, "node", process.platform === "win32" ? "node.exe" : "bin/node");
		const pi = join(toolchain, "node/node_modules/gentle-pi/node_modules/@earendil-works");
		execFileSync(node, [import.meta.filename, "--isolated-pi", pi, dir], {
			cwd, stdio: "inherit", timeout: 60_000, windowsHide: true,
			env: {
				SystemRoot: process.env.SystemRoot, PATH: cwd, TEMP: home, TMP: home, TMPDIR: home,
				HOME: home, USERPROFILE: home, APPDATA: home, LOCALAPPDATA: home, PI_CODING_AGENT_DIR: home,
				PI_OFFLINE: "1", JITI_FS_CACHE: "false", NODE_DISABLE_COMPILE_CACHE: "1",
			},
		});
	} finally {
		await rm(dir, { recursive: true, force: true, maxRetries: 5 });
	}
	process.exit(0);
}

async function checkPi() {
	const [, , , base, sandbox] = process.argv;
	const cwd = process.cwd();
	assert.equal(cwd, join(sandbox, "empty"));
	assert.equal(homedir(), join(sandbox, "home"));
	assert.equal(process.env.PI_OFFLINE, "1");
	assert.equal(process.env.PATH, cwd);
	assert.deepEqual(readdirSync(cwd), []);
	const core = path => import(pathToFileURL(join(base, "pi-coding-agent/dist/core", path)));
	const { loadExtensions } = await core("extensions/loader.js");
	const { ExtensionRunner } = await core("extensions/runner.js");
	const { wrapRegisteredTools } = await core("extensions/wrapper.js");
	const { buildSystemPrompt } = await core("system-prompt.js");
	const { validateToolArguments } = await import(pathToFileURL(join(base, "pi-ai/dist/utils/validation.js")));
	const loaded = await loadExtensions([join(sandbox, "extensions/bbc-skills.ts")], cwd);
	assert.deepEqual(loaded.errors, []);
	const runner = new ExtensionRunner(loaded.extensions, loaded.runtime, cwd);
	const tools = wrapRegisteredTools(runner.getAllRegisteredTools(), runner);
	const names = tools.map(tool => tool.name);
	assert.deepEqual(names, ["bbc_view", "bbc_summary"]);
	const active = ["powershell", ...names];
	runner.bindCore({ getActiveTools: () => active }, { isProjectTrusted: () => true, getSignal: () => undefined });
	const resources = await runner.emitResourcesDiscover(cwd, "startup");
	assert.equal(resources.skillPaths.length, 2);
	const prompt = await runner.emitBeforeAgentStart({ messageType: "user", prompt: "synthetic" },
		{ cwd, selectedTools: active, sections: { other: "preserved" } });
	const rendered = buildSystemPrompt(prompt.systemPromptOptions);
	assert.match(rendered, /<bbc>[^<]*bbc_view[^<]*bbc_summary[^<]*<\/bbc>/);
	assert.match(rendered, /<other>\s*preserved\s*<\/other>/);
	console.log(`Node ${process.version}: Pi jiti, ${names.join(", ")}, discovery and rendered prompt passed.`);
	async function invoke(name, input) {
		const tool = tools.find(tool => tool.name === name);
		const params = validateToolArguments(tool, { name, arguments: input });
		return tool.execute("offline", params, new AbortController().signal);
	}
	const diagnosis = {
		schema: "bbc.ticket-report/v1", ticket: { title: "Synthetic ticket" },
		project: { id: "00000000-0000-4000-8000-000000000000", verified: false },
		route: { owner: "example" }, chain: [{ link: "input", state: "unknown" }],
		hypotheses: [{ cause: "Missing data", outcome: "kept" }], gaps: ["No evidence"],
		verdict: "unconfirmed", owner: "example", summary: "More evidence needed.",
	};
	const decision = await invoke("bbc_summary", {
		lang: "es", title: "Resumen del agente", summary: "Dos opciones.",
		decision: "¿Qué prefieres?", choices: ["Continuar", "Pausar"],
	});
	assert.deepEqual(decision.details.bbc.actions, [{
		kind: "choice", id: "decision", label: "¿Qué prefieres?",
		options: [{ value: "1", label: "Continuar" }, { value: "2", label: "Pausar" }],
	}]);
	assert.match(decision.content[0].text, /pending/);
	console.log("Agent-authored Spanish choice passed without command or link.");
	for (const [input, expected] of [
		[{ operation: "version" }, "version"], [{ operation: "ticket-report", diagnosis }, "ticket"],
		[{ operation: "setup-status" }, "setup"], [{ operation: "preflight" }, "preflight"],
	]) {
		const result = await invoke("bbc_view", input);
		const doc = result.details.bbc;
		assert.equal(doc.schema, "bbc.view/v1");
		assert.equal(doc.command, expected);
		const text = result.content[0].text;
		assert.ok(text.length <= 450);
		if (expected === "version") {
			assert.equal(doc.meta.cli_version, "3.15.1");
			assert.match(text, /3\.15\.1/);
			assert.doesNotMatch(text, /Stale pins 0/);
			// Exercise the passive hook with real CLI data, without opening a shell.
			const content = [{ type: "text", text: JSON.stringify(doc) }];
			const attached = await runner.emitToolResult({
				type: "tool_result", toolName: "powershell", toolCallId: "offline-shell", isError: false,
				input: { command: "bbc version --format view" }, content, details: { kept: true },
			});
			assert.deepEqual(attached.details, { kept: true, bbc: doc });
			assert.deepEqual(attached.content, content);
		}
		if (expected === "ticket") {
			assert.match(text, /Unconfirmed/);
			assert.doesNotMatch(text, /synthetic|missing data|evidence|00000000/i);
		}
		if (expected === "preflight") assert.match(text, /exit 1/);
		if (expected === "preflight" || expected === "setup") assert.match(text, /No probes/);
		console.log(`${expected}: ${doc.blocks.length} blocks; ${text}`);
	}
	assert.deepEqual(readdirSync(cwd), []);
}

const modules = join(root, "9.8.7/node_modules/@bbcsoftwarefactory");
const cli = join(modules, "cli/dist/bbc.js");
const extension = join(dir, "extensions/bbc-skills.mts");
const view = {
	schema: "bbc.view/v1", command: "daily", locale: "es", title: "Informe",
	blocks: [
		{ type: "header", text: "Día", fallback: "Día" },
		{ type: "stats", items: [{ label: "Total", value: 4 }], fallback: "Total: 4" },
		{ type: "code", text: "Hidden", fallback: "Hidden" },
	], actions: [],
};
const output = {
	schema: "bbc.output/v1", command: "factory", status: "ok", exit_code: 0, error: null,
	data: {
		issue: "sample/repo#8", run_id: "issue-8", revision: 0, advanced: 0, until: "plan",
		state: "preview", next_stage: "issue-reviewer", lane: null, head_sha: null, pr: null,
		stages: [], receipts: [], repairs: 0, worktrees: [], budget: null, suggestions: [],
		metrics: { stages: [], tokens: 0, dispatched: 0, blocked: 0, duration_ms: 0, block_rate: 0 },
	},
};
const diagnosis = { schema: "bbc.ticket-report/v1", summary: "--apply is data, not argv" };
const routes = [
	[{ operation: "daily" }, "daily --no-fetch", "daily"],
	[{ operation: "setup-status" }, "setup status --redacted --no-probe", "setup"],
	[{ operation: "setup-validate" }, "setup validate --redacted --no-probe", "preflight"],
	[{ operation: "preflight" }, "setup validate --redacted --no-probe", "preflight"],
	[{ operation: "pipeline-trace", issue: 8 }, "pipeline trace --issue 8", "pipeline"],
	[{ operation: "pipeline-trace", pr: 9 }, "pipeline trace --pr 9", "pipeline"],
	[{ operation: "ticket-report", diagnosis }, "ticket-report --stdin", "ticket"],
	[{ operation: "version" }, "version", "version"],
	[{ operation: "factory-metrics" }, "factory-metrics --max-prs 10", "factory-metrics"],
];

try {
	mkdirSync(join(dir, "extensions"));
	copyFileSync(join(app, "src/features/setup/bbc-skills.ts"), extension);
	const { default: install } = await import(pathToFileURL(extension));
	const events = {}, tools = {};
	let active = ["bbc_summary", "bbc_view", "powershell"];
	const pi = {
		on: (name, handler) => { events[name] = handler; },
		registerTool: tool => { tools[tool.name] = tool; },
		getActiveTools: () => active,
	};
	install(pi);
	assert.deepEqual(events, {});
	for (const name of ["cli", "cli-core"]) {
		const target = join(modules, name);
		mkdirSync(target, { recursive: true });
		execFileSync("tar", ["-xzf", join(app, `assets/bbc-skills/${name}.tgz`), "--strip-components=1", "-C", target]);
	}
	writeFileSync(cli, `
		import assert from "node:assert/strict";
		import { readFileSync } from "node:fs";
		import "./view/check.js";
		const argv = process.argv.slice(2);
		if (argv[0] === "--contract") {
			assert.deepEqual(argv, "--contract factory run --issue 8 --dry-run --progress --lang en".split(" "));
			console.error("diagnostic");
			console.error(JSON.stringify({ issue: "other/repo#9", run_id: "issue-9", state: "preview" }));
			console.error(JSON.stringify(${JSON.stringify(output.data)}));
			console.log(JSON.stringify(${JSON.stringify(output)}));
		} else {
			const routes = ${JSON.stringify(routes)};
			const [, , command] = routes.find(([, path]) => argv.join(" ") === path + " --format view --lang es");
			if (command === "ticket") assert.deepEqual(JSON.parse(readFileSync(0, "utf8")), ${JSON.stringify(diagnosis)});
			if (command === "version") assert.equal(process.permission.has("child"), false);
			console.log(JSON.stringify({ ...${JSON.stringify(view)}, command }));
			if (command === "daily") process.exitCode = 1;
		}
	`);
	writeFileSync(join(root, "current"), "9.8.7");
	install(pi);
	assert.equal(events.resources_discover().skillPaths.length, 2);
	const ctx = { cwd: dir, isProjectTrusted: () => true };
	const options = { sections: { other: "preserved" } };
	events.before_agent_start({ messageType: "user", prompt: "untrusted text", systemPromptOptions: options }, ctx);
	assert.equal(options.sections.other, "preserved");
	assert.match(options.sections.bbc, /bbc_view/);
	assert.doesNotMatch(options.sections.bbc, /untrusted text/);
	const call = (input, update, signal) => tools.bbc_view.execute("1", input, signal, update, ctx);
	for (const [input, , command] of routes) {
		const result = await call({ ...input, lang: "es" });
		assert.deepEqual(result.details.bbc, { ...view, command });
		assert.equal(result.details.bbcExit, command === "daily" ? 1 : undefined);
		assert.match(result.content[0].text, /Total: 4/);
		assert.doesNotMatch(result.content[0].text, /Informe|Hidden/);
	}
	const updates = [];
	const preview = await call({ operation: "factory-preview", issue: 8 }, r => updates.push(r.details.bbc));
	assert.deepEqual(preview.details.bbc, output);
	assert.match(preview.content[0].text, /next_stage: issue-reviewer/);
	assert.doesNotMatch(preview.content[0].text, /sample|repo|issue-8/);
	assert.deepEqual(updates, [{
		schema: "bbc.progress/v1", issue: "sample/repo#8", run_id: "issue-8", state: "preview",
		next_stage: "issue-reviewer", revision: 0, advanced: 0, repairs: 0,
	}]);
	for (const input of [
		{ operation: "setup-apply" }, { operation: "version", args: [] }, { operation: "daily", lang: "--apply" },
		{ operation: "pipeline-trace", issue: 8, pr: 8 }, { operation: "pipeline-trace", pr: "9;echo" },
		{ operation: "factory-preview", issue: 0 }, { operation: "factory-preview", issue: 1, apply: true },
		{ operation: "ticket-report", diagnosis: { text: "ñ".repeat(33_000) } },
	]) await assert.rejects(call(input), /Invalid BBC/);
	active = ["bbc_view"];
	await assert.rejects(call({ operation: "daily" }), /not permitted/);
	active.push("bash");
	await assert.rejects(tools.bbc_view.execute("3", { operation: "daily" }, undefined, undefined,
		{ ...ctx, isProjectTrusted: () => false }), /not permitted/);
	await assert.rejects(call({ operation: "daily" }, undefined, AbortSignal.abort()), /not permitted/);
	const summary = input => tools.bbc_summary.execute("2", { title: "Agent summary", summary: "Pending", ...input });
	const agent = (await summary({ items: ["One"], decision: "Continue?" })).details.bbc;
	assert.equal(agent.command, "agent-summary");
	assert.deepEqual(agent.actions, []);
	await assert.rejects(summary({ actions: [] }));
	await assert.rejects(summary({ summary: "/home/somebody/private" }));
	await assert.rejects(summary({ choices: ["Yes", "No"] }));
	for (const choices of [["Yes"], ["Yes", " yes "], ["Yes", "https://example.org"], ["Yes", "bbc setup apply"],
		[{ label: "Yes", command: "bbc setup apply" }, "No"]]) {
		await assert.rejects(summary({ decision: "Continue?", choices }));
	}
	const picked = await summary({ decision: "Continue?", choices: ["Yes", "No"] });
	assert.deepEqual(picked.details.bbc.actions, [{
		id: "decision", kind: "choice", label: "Continue?",
		options: [{ value: "1", label: "Yes" }, { value: "2", label: "No" }],
	}]);

	const shell = (command, doc, extra) => events.tool_result({
		toolName: "bash", input: { command }, details: { kept: true },
		content: [{ type: "text", text: JSON.stringify(doc) }], ...extra,
	});
	const daily = "bbc daily --no-fetch --format view";
	assert.deepEqual(shell(daily, view), { details: { kept: true, bbc: view } });
	assert.deepEqual(shell(daily, null, {
		isError: true, structuredContent: { output: JSON.stringify(view), truncated: false, exit_code: 1 },
	}), { details: { kept: true, bbc: view } });
	assert.equal(shell(daily, view, { structuredContent: { truncated: true } }), undefined);
	assert.deepEqual(shell("bbc.cmd --contract factory run --issue 8 --dry-run", output, { toolName: "powershell" }),
		{ details: { kept: true, bbc: output } });
	const stream = row => shell("bbc --contract factory run --issue 8 --progress --dry-run", null, {
		content: [{ type: "text", text: `${JSON.stringify(row)}\n${JSON.stringify(output)}\n` }],
	});
	assert.deepEqual(stream(output.data), { details: { kept: true, bbc: output } });
	assert.equal(stream({ ...output.data, run_id: "issue-9" }), undefined);
	assert.equal(stream(output), undefined);
	assert.equal(shell(daily, view, { toolName: "read" }), undefined);
	assert.equal(shell(daily, view, { details: { bbc: {} } }), undefined);
	assert.equal(shell("bbc --contract factory", { ...output, data: {} }), undefined);
	assert.equal(shell(daily, { ...view, blocks: [] }), undefined);
	assert.equal(shell(daily, { ...view, command: "version" }), undefined);
	assert.equal(shell(daily, view, { content: [{ type: "text", text: JSON.stringify(view) + "\nextra" }] }), undefined);
	for (const command of ["cat file", "echo " + daily, daily + " | cat", daily + "\ncat file", "bbc daily"])
		assert.equal(shell(command, view), undefined);
	view.blocks[1].fallback = "Count ".repeat(150);
	writeFileSync(cli, `console.log(JSON.stringify(${JSON.stringify(view)}))`);
	const brief = (await call({ operation: "daily" })).content[0].text;
	assert.ok(brief.length <= 450 && brief.endsWith("…"));
	writeFileSync(cli, `console.log(JSON.stringify(${JSON.stringify(view)}) + " ".repeat(65536))`);
	await assert.rejects(call({ operation: "daily" }), /unavailable/);
	writeFileSync(cli, `setTimeout(() => process.exit(1), 5000)`);
	await assert.rejects(call({ operation: "daily" }, undefined, AbortSignal.timeout(100)), /unavailable/);
} finally {
	// Windows may still hold the working directory briefly after an abort.
	await rm(dir, { recursive: true, force: true, maxRetries: 5 });
}
console.log("BBC bridge: discovery, argv, policy, progress, validators, summaries and shell attachments passed.");
