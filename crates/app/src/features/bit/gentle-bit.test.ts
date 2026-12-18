// Test Bit's summary scheduling and prompt contract with a fake clock and agent engine.

import assert from "node:assert/strict";
import { mkdirSync, mkdtempSync, readdirSync, readFileSync, rmSync, statSync, writeFileSync } from "node:fs";
import { tmpdir } from "node:os";
import { join } from "node:path";
import { after, test } from "node:test";
import gentleBit, {
	BIT_BEHAVIOR_PROMPT,
	BIT_FORMAT_CONTRACT,
	BIT_PROMPT_MAX_CHARS,
	BIT_PROMPT_SCHEMA,
	BIT_IDLE_MS,
	BIT_MAX_TOKENS,
	BIT_PUBLISH_MS,
	BIT_STATE_WIDGET,
	BIT_EVENT_COMMAND,
	BIT_SUMMARY_SCHEMA,
	BIT_SUMMARY_USAGE_SCHEMA,
	BIT_SYSTEM_PROMPT,
	BIT_THROTTLE_MS,
	DEFAULT_BIT_SUMMARY_SETTINGS,
	bitProviders,
	bitRegistryCall,
	bitState,
	bitSummaryPrompt,
	bitSystemPrompt,
	createBitPrCache,
	createBitSummaryEngine,
	createGentleBitExtension,
	gentlePiConfigHome,
	isBitSummarySettings,
	localDayKey,
	parseBitSummary,
	readBitPrState,
	readBitSummaryPrompt,
	readBitSummaryUsage,
	recordBitSummaryUsage,
	resolveBitModel,
	resolveBitSummarySettings,
	writeBitSummaryPrompt,
	writeBitSummarySettings,
	type BitCommandRunner,
	type BitEngineOptions,
	type BitModelCall,
	type BitTimers,
} from "./gentle-bit.ts";

// odd/tasks/bit-summary-mascot.md T1 (S3-S7): Bit's engine as a BBC Shell extension.

const T0 = new Date(2026, 11, 10, 11, 0, 0).getTime();
const tick = () => new Promise((resolve) => setImmediate(resolve));
const homes: string[] = [];
const configHome = () => { const home = mkdtempSync(join(tmpdir(), "gentle-bit-")); homes.push(home); return home; };
after(() => { for (const home of homes) rmSync(home, { recursive: true, force: true }); });

/** Timers that fire when the fake clock reaches them. */
function fakeClock(start = T0) {
	let now = start;
	let next = 0;
	const pending = new Map<number, { at: number; fn: () => void }>();
	const timers: BitTimers = {
		set(fn, ms) { next += 1; pending.set(next, { at: now + ms, fn }); return next; },
		clear(handle) { pending.delete(handle as number); },
	};
	return {
		timers,
		now: () => now,
		async advance(ms: number) {
			now += ms;
			for (const [id, timer] of [...pending].sort((a, b) => a[1].at - b[1].at)) {
				if (timer.at > now || !pending.has(id)) continue;
				pending.delete(id);
				timer.fn();
			}
			await tick();
			await tick();
		},
	};
}

const MODELS = [
	{ provider: "anthropic", id: "claude-haiku-4-5", name: "Claude Haiku 4.5", cost: { input: 1, output: 5, cacheRead: 0, cacheWrite: 0 } },
	{ provider: "openai", id: "gpt-5-nano", name: "GPT-5 nano", cost: { input: 0.05, output: 0.4, cacheRead: 0, cacheWrite: 0 } },
	{ provider: "google", id: "gemini-flash-lite", name: "Gemini Flash Lite", cost: { input: 0.1, output: 0.35, cacheRead: 0, cacheWrite: 0 } },
];

const REPLY = JSON.stringify({ progress: "2 of 3 todos done, CI green", task: "Bit mascot #1", next: "test, review, merge" });

function engineHarness(options: Partial<BitEngineOptions> & { home?: string } = {}) {
	const clock = fakeClock();
	const home = options.home ?? configHome();
	const calls: Array<{ model: string; systemPrompt: string; prompt: string }> = [];
	let changes = 0;
	const call: BitModelCall = async (model, context) => {
		calls.push({ model: model.id, ...context });
		return { text: REPLY, costUsd: 0.001 };
	};
	const engine = createBitSummaryEngine({
		now: clock.now,
		timers: clock.timers,
		configHome: home,
		models: () => MODELS,
		call,
		input: () => ({ todo: { tasks: [{ id: 1, title: "Write tests", status: "done" }, { id: 2, title: "Build Bit", status: "in_progress" }], nextId: 3, updatedTurn: 1 }, lastReply: "Done with the store." }),
		onChange: () => { changes += 1; },
		...options,
	});
	return { engine, clock, calls, home, get changes() { return changes; } };
}

const VIEW = { waiting: false, failed: false, working: false, error: null };

// ---- Config home (S5) ----

test("S5: the store lives in Gentle Shell's config home, by the same rule as gentle-pi", () => {
	const home = "/Users/me";
	assert.equal(gentlePiConfigHome({}, home), join(home, ".pi", "gentle-ai"));
	assert.equal(gentlePiConfigHome({ GENTLE_PI_CONFIG_HOME: "/cfg" }, home), "/cfg");
	assert.equal(gentlePiConfigHome({ GENTLE_PI_CONFIG_HOME: "" }, home), join(home, ".pi", "gentle-ai"), "an empty value counts as unset");
	assert.equal(gentlePiConfigHome({ GENTLE_SHELL_CONFIG_HOME: "/marker" }, home), "/marker");
	assert.equal(gentlePiConfigHome({ GENTLE_SHELL_CONFIG_HOME: "relative" }, home), join(home, ".pi", "gentle-ai"), "the marker must be absolute");
	assert.equal(gentlePiConfigHome({ GENTLE_PI_CONFIG_HOME: "/cfg", GENTLE_SHELL_CONFIG_HOME: "/marker" }, home), "/cfg");

	const prefix = configHome();
	const script = join(prefix, "versions", "4.7.0", "node_modules", "gentle-pi", "bin.js");
	mkdirSync(join(script, ".."), { recursive: true });
	writeFileSync(script, "");
	assert.equal(gentlePiConfigHome({ GENTLE_SHELL_PREFIX: prefix, GENTLE_PI_CONFIG_HOME: "/cfg" }, home, script), join(prefix, "config", "gentle-ai"), "a bundled prefix wins");
	assert.equal(gentlePiConfigHome({ GENTLE_SHELL_PREFIX: prefix, GENTLE_PI_CONFIG_HOME: "/cfg" }, home, "/elsewhere/gentle-pi/bin.js"), "/cfg", "a Pi outside the prefix is not bundled");
});

// ---- Settings store (S4, S5) ----

test("S5: settings default to auto, 2 USD and todos when the file is missing", () => {
	const home = configHome();
	const resolved = resolveBitSummarySettings({ configHome: home });
	assert.deepEqual(resolved.settings, { model: "auto", dailyCapUsd: 2, refresh: "todos", reasoning: "minimal" });
	assert.deepEqual(DEFAULT_BIT_SUMMARY_SETTINGS, { model: "auto", dailyCapUsd: 2, refresh: "todos", reasoning: "minimal" });
	assert.equal(resolved.source, "default");
	assert.equal(resolved.file, join(home, "bit-summary.json"));
});

test("S5: settings are validated strictly (cap 0 < x <= 100)", () => {
	assert.equal(isBitSummarySettings({ model: "auto", dailyCapUsd: 2, refresh: "todos" }), true);
	assert.equal(isBitSummarySettings({ model: "openai/gpt-5-nano", dailyCapUsd: 100, refresh: "manual" }), true);
	assert.equal(isBitSummarySettings({ model: "openrouter/anthropic/claude", dailyCapUsd: 0.5, refresh: "todos_and_commands" }), true);
	for (const bad of [
		{ model: "auto", dailyCapUsd: 0, refresh: "todos" },
		{ model: "auto", dailyCapUsd: 100.01, refresh: "todos" },
		{ model: "auto", dailyCapUsd: Number.NaN, refresh: "todos" },
		{ model: "auto", dailyCapUsd: "2", refresh: "todos" },
		{ model: "gpt-5-nano", dailyCapUsd: 2, refresh: "todos" },
		{ model: "openai/", dailyCapUsd: 2, refresh: "todos" },
		{ model: "open ai/x", dailyCapUsd: 2, refresh: "todos" },
		{ model: "auto", dailyCapUsd: 2, refresh: "always" },
		{ model: "auto", dailyCapUsd: 2 },
		{ model: "auto", dailyCapUsd: 2, refresh: "todos", extra: true },
		null,
		[],
	]) assert.equal(isBitSummarySettings(bad), false, JSON.stringify(bad));
});

test("S5: a written setting round-trips through an atomic 0600 file with its schema", () => {
	const home = configHome();
	const path = writeBitSummarySettings({ model: "openai/gpt-5-nano", dailyCapUsd: 5, refresh: "manual" }, { configHome: home });
	assert.equal(path, join(home, "bit-summary.json"));
	assert.deepEqual(JSON.parse(readFileSync(path, "utf8")), { schema: BIT_SUMMARY_SCHEMA, model: "openai/gpt-5-nano", dailyCapUsd: 5, refresh: "manual", reasoning: "minimal" });
	assert.equal(BIT_SUMMARY_SCHEMA, "gentle-pi.bit-summary/v1");
	if (process.platform !== "win32") assert.equal(statSync(path).mode & 0o777, 0o600);
	assert.deepEqual(readdirSync(home), ["bit-summary.json"]);
	assert.deepEqual(resolveBitSummarySettings({ configHome: home }).settings, { model: "openai/gpt-5-nano", dailyCapUsd: 5, refresh: "manual", reasoning: "minimal" });
	assert.throws(() => writeBitSummarySettings({ model: "auto", dailyCapUsd: 0, refresh: "todos" } as never, { configHome: home }), TypeError);
});

test("S5: a malformed settings file reads as defaults and is never overwritten", () => {
	const home = configHome();
	writeFileSync(join(home, "bit-summary.json"), JSON.stringify({ schema: BIT_SUMMARY_SCHEMA, model: "auto", dailyCapUsd: -1, refresh: "todos" }));
	const resolved = resolveBitSummarySettings({ configHome: home });
	assert.equal(resolved.malformed, true);
	assert.deepEqual(resolved.settings, DEFAULT_BIT_SUMMARY_SETTINGS);
	assert.throws(() => writeBitSummarySettings({ model: "auto", dailyCapUsd: 3, refresh: "todos" }, { configHome: home }));
});

// ---- Usage store (S4, S5) ----

test("S4: today's spend accumulates per local day and resets on the next day", () => {
	const home = configHome();
	recordBitSummaryUsage({ modelId: "openai/gpt-5-nano", costUsd: 0.25, latencyMs: 800 }, T0, { configHome: home });
	const usage = recordBitSummaryUsage({ modelId: "openai/gpt-5-nano", costUsd: 0.5, latencyMs: 1200 }, T0 + 1000, { configHome: home });
	assert.equal(usage.day, localDayKey(T0));
	assert.equal(usage.spentUsd, 0.75);
	const file = JSON.parse(readFileSync(join(home, "bit-summary-usage.json"), "utf8"));
	assert.equal(file.schema, BIT_SUMMARY_USAGE_SCHEMA);
	if (process.platform !== "win32") assert.equal(statSync(join(home, "bit-summary-usage.json")).mode & 0o777, 0o600);
	const tomorrow = readBitSummaryUsage(T0 + 24 * 3600_000, { configHome: home });
	assert.equal(tomorrow.spentUsd, 0);
	assert.equal(tomorrow.latency["openai/gpt-5-nano"], 1000, "latency survives the day change");
});

test("S4: latency is the moving average of the last five calls per model", () => {
	const home = configHome();
	let usage = readBitSummaryUsage(T0, { configHome: home });
	assert.equal(usage.latency["openai/gpt-5-nano"], undefined);
	for (const ms of [100, 100, 100, 100, 100, 600]) usage = recordBitSummaryUsage({ modelId: "openai/gpt-5-nano", costUsd: 0, latencyMs: ms }, T0, { configHome: home });
	assert.equal(usage.latency["openai/gpt-5-nano"], 200, "the oldest of six samples fell out of the window of five");
});

// ---- Providers and Auto (S4) ----

test("S4: Auto picks the cheapest connected model by input + output price per 1M tokens", () => {
	const providers = bitProviders(MODELS, () => null, (provider) => provider.toUpperCase());
	assert.deepEqual(providers.map((entry) => [entry.id, entry.costPer1M, entry.auto]), [
		["anthropic/claude-haiku-4-5", 6, false],
		["openai/gpt-5-nano", 0.45, true],
		["google/gemini-flash-lite", 0.45, false],
	]);
	assert.deepEqual(providers[1], { id: "openai/gpt-5-nano", provider: "openai", providerName: "OPENAI", model: "gpt-5-nano", name: "GPT-5 nano", costPer1M: 0.45, latencyMs: null, auto: true });
});

test("S4: ties are broken by measured latency, and an unknown latency sorts after a known one", () => {
	const latency = { "openai/gpt-5-nano": 900, "google/gemini-flash-lite": 300 } as Record<string, number>;
	assert.equal(bitProviders(MODELS, (id) => latency[id] ?? null).find((entry) => entry.auto)?.id, "google/gemini-flash-lite");
	assert.equal(bitProviders(MODELS, (id) => (id === "google/gemini-flash-lite" ? 300 : null)).find((entry) => entry.auto)?.id, "google/gemini-flash-lite");
	assert.equal(bitProviders(MODELS, (id) => (id === "openai/gpt-5-nano" ? 300 : null)).find((entry) => entry.auto)?.id, "openai/gpt-5-nano");
	assert.equal(bitProviders([], () => null).length, 0);
});

test("S4: a named model is used when connected, else Auto", () => {
	const providers = bitProviders(MODELS, () => null);
	assert.equal(resolveBitModel("anthropic/claude-haiku-4-5", providers)?.id, "anthropic/claude-haiku-4-5");
	assert.equal(resolveBitModel("auto", providers)?.id, "openai/gpt-5-nano");
	assert.equal(resolveBitModel("mistral/gone", providers)?.id, "openai/gpt-5-nano");
	assert.equal(resolveBitModel("auto", []), undefined);
});

// ---- State priority ----

test("S6: waiting > failed > working > idle > green", () => {
	assert.equal(bitState({ waiting: true, failed: true, working: true, idle: true }), "waiting");
	assert.equal(bitState({ waiting: false, failed: true, working: true, idle: true }), "failed");
	assert.equal(bitState({ waiting: false, failed: false, working: true, idle: true }), "working");
	assert.equal(bitState({ waiting: false, failed: false, working: false, idle: true }), "idle");
	assert.equal(bitState({ waiting: false, failed: false, working: false, idle: false }), "green");
});

// ---- Prompt and reply (S3) ----

test("S3: the system prompt is Bit's, for a distracted owner, terse, three fields, in the conversation's language", () => {
	assert.match(BIT_SYSTEM_PROMPT, /^You are Bit, a small mascot assistant that sits next to a coding chat\./);
	assert.match(BIT_SYSTEM_PROMPT, /Your owner is very distracted/);
	assert.match(BIT_SYSTEM_PROMPT, /\{"progress": "\.\.\.", "task": "\.\.\.", "next": "\.\.\."\}/);
	assert.match(BIT_SYSTEM_PROMPT, /at most three verbs/);
	assert.match(BIT_SYSTEM_PROMPT, /Each value under 80 characters\. No markdown\./);
	assert.match(BIT_SYSTEM_PROMPT, /language of the agent's last reply/);
});

test("S3: the prompt is bounded: 30 todos of 120 chars and a 1500-char reply", () => {
	const tasks = Array.from({ length: 40 }, (_, index) => ({ id: index + 1, title: "t".repeat(300), status: "pending" as const }));
	const sent = JSON.parse(bitSummaryPrompt({ todo: { tasks, nextId: 41, updatedTurn: 1 }, lastReply: "r".repeat(5000), pr: null }));
	assert.equal(sent.todos.items.length, 30);
	assert.equal(sent.todos.items[0].title.length, 120);
	assert.deepEqual(sent.todos.progress, { done: 0, total: 40, open: 40 });
	assert.equal(sent.lastReply.length, 1500);
	assert.equal(sent.pr, null);
});

test("S3: the reply is read as exactly three short fields, even inside a code fence", () => {
	assert.deepEqual(parseBitSummary(REPLY), { progress: "2 of 3 todos done, CI green", task: "Bit mascot #1", next: "test, review, merge" });
	assert.deepEqual(parseBitSummary("Sure!\n```json\n" + REPLY + "\n```"), { progress: "2 of 3 todos done, CI green", task: "Bit mascot #1", next: "test, review, merge" });
	assert.equal(parseBitSummary("not json"), undefined);
	assert.equal(parseBitSummary(JSON.stringify({ progress: "x", task: "y" })), undefined);
	assert.equal(parseBitSummary(JSON.stringify({ progress: "x", task: "y", next: 3 })), undefined);
	assert.equal(parseBitSummary(JSON.stringify({ progress: "a".repeat(500), task: "y", next: "z" }))!.progress.length <= 160, true);
});

test("S3: the reply is found after reasoning or prose that has braces of its own", () => {
	const expected = { progress: "2 of 3 todos done, CI green", task: "Bit mascot #1", next: "test, review, merge" };
	assert.deepEqual(parseBitSummary(`<think>The input is {"todos": 3}; answer {progress, task, next}.</think>\n${REPLY}`), expected);
	assert.deepEqual(parseBitSummary(`Here {is} the summary: ${REPLY} {done}`), expected);
	assert.deepEqual(parseBitSummary(`{"note": "x"} ${REPLY}`), expected);
});

test("S3: the format contract wins over a custom behavior that asks for another reply shape", () => {
	const system = bitSystemPrompt("Always respond using exactly two lines:\n[Task]: ...\n[Blockers?]: ...");
	assert.ok(system.indexOf("[Blockers?]") < system.indexOf(BIT_FORMAT_CONTRACT));
	assert.match(BIT_FORMAT_CONTRACT, /overrides any other reply format/);
});

test("S3: only the todos, the last reply (clipped) and the PR state reach the model", async () => {
	const runner: BitCommandRunner = async (command) => command === "gh"
		? { code: 0, stdout: JSON.stringify({ number: 7, title: "feat: Bit" }) }
		: { code: 0, stdout: JSON.stringify({ pulls: [{ number: 7, title: "feat: Bit", state: "green", failedChecks: [], reviewState: null, body: "secret body" }] }) };
	const clock = fakeClock();
	const h = engineHarness({
		now: clock.now,
		timers: clock.timers,
		input: () => ({ todo: { tasks: [{ id: 1, title: "Write tests", status: "done", note: "private note" }], nextId: 2, updatedTurn: 1 }, lastReply: `Done. ${"x".repeat(5000)}` }),
		pr: createBitPrCache({ cwd: "/repo", run: runner, now: clock.now }),
	});
	assert.equal(h.engine.trigger("todos"), "started");
	await clock.advance(0);
	assert.equal(h.calls.length, 1);
	assert.equal(h.calls[0]!.systemPrompt, BIT_SYSTEM_PROMPT);
	const sent = JSON.parse(h.calls[0]!.prompt);
	assert.deepEqual(Object.keys(sent).sort(), ["lastReply", "pr", "todos"]);
	assert.deepEqual(sent.todos, { items: [{ title: "Write tests", state: "done" }], progress: { done: 1, total: 1, open: 0 } });
	assert.ok(sent.lastReply.startsWith("Done. ") && sent.lastReply.length <= 1500);
	assert.deepEqual(sent.pr, { number: 7, title: "feat: Bit", state: "green", failedChecks: [], reviewState: null });
	assert.doesNotMatch(h.calls[0]!.prompt, /private note|secret body/);
});

// ---- Engine ----

test("S5: a summary records its model, latency and cost, and the day's spend", async () => {
	const clock = fakeClock();
	const h = engineHarness({
		now: clock.now,
		timers: clock.timers,
		call: async () => { await clock.advance(700); return { text: REPLY, costUsd: 0.002 }; },
	});
	h.engine.trigger("manual");
	await clock.advance(0);
	const view = h.engine.view(VIEW);
	assert.deepEqual(view.summary, { progress: "2 of 3 todos done, CI green", task: "Bit mascot #1", next: "test, review, merge" });
	assert.deepEqual(view.model, { id: "openai/gpt-5-nano", name: "GPT-5 nano" });
	assert.equal(view.latencyMs, 700);
	assert.equal(view.costUsd, 0.002);
	assert.equal(view.spentTodayUsd, 0.002);
	assert.equal(view.updatedAt, T0 + 700);
	assert.equal(view.error, null);
	assert.equal(view.providers.find((entry) => entry.id === "openai/gpt-5-nano")?.latencyMs, 700);
	assert.ok(h.changes > 0, "a new summary reports a change");
});

test("S3: an unreadable reply sets the error and keeps the previous summary", async () => {
	const clock = fakeClock();
	let text = REPLY;
	const h = engineHarness({ now: clock.now, timers: clock.timers, call: async () => ({ text, costUsd: 0 }) });
	h.engine.trigger("manual");
	await clock.advance(0);
	text = "I cannot do that";
	await clock.advance(BIT_THROTTLE_MS);
	h.engine.trigger("manual");
	await clock.advance(0);
	const view = h.engine.view(VIEW);
	assert.equal(view.summary?.task, "Bit mascot #1");
	assert.equal(view.error, "Bit could not read the summary: I cannot do that");
});

test("S3: an empty reply says so", async () => {
	const h = engineHarness({ call: async () => ({ text: "  ", costUsd: 0 }) });
	h.engine.trigger("manual");
	await tick();
	await tick();
	assert.equal(h.engine.view(VIEW).error, "Bit could not read the summary: the model sent no text");
});

test("S5: a failed model call sets a short error and never throws", async () => {
	const h = engineHarness({ call: async () => { throw new Error("401 unauthorized"); } });
	h.engine.trigger("manual");
	await tick();
	await tick();
	const view = h.engine.view(VIEW);
	assert.equal(view.summary, null);
	assert.ok(view.error && view.error.length <= 200);
});

test("S5: never more than one call every 30 s; triggers inside the window coalesce into one call", async () => {
	const h = engineHarness();
	assert.equal(h.engine.trigger("todos"), "started");
	await h.clock.advance(0);
	assert.equal(h.calls.length, 1);
	assert.equal(h.engine.trigger("todos"), "queued");
	assert.equal(h.engine.trigger("manual"), "queued");
	await h.clock.advance(BIT_THROTTLE_MS - 1);
	assert.equal(h.calls.length, 1);
	await h.clock.advance(1);
	assert.equal(h.calls.length, 2, "the queued triggers ran once when the window opened");
	await h.clock.advance(BIT_THROTTLE_MS * 3);
	assert.equal(h.calls.length, 2, "nothing more was asked");
});

test("S5: no call after 15 min without activity; activity wakes Bit", async () => {
	const h = engineHarness();
	await h.clock.advance(BIT_IDLE_MS);
	assert.equal(h.engine.view(VIEW).state, "idle");
	assert.equal(h.engine.trigger("manual"), "idle");
	await h.clock.advance(0);
	assert.equal(h.calls.length, 0);
	h.engine.activity();
	assert.equal(h.engine.view(VIEW).state, "green");
	assert.equal(h.engine.trigger("manual"), "started");
	await h.clock.advance(0);
	assert.equal(h.calls.length, 1);
});

test("S5: a working session is not idle however long since its last event", async () => {
	const h = engineHarness({ busy: () => true });
	await h.clock.advance(BIT_IDLE_MS * 2);
	assert.equal(h.engine.trigger("manual"), "started");
});

test("S4: no call once today's spend reached the daily cap", async () => {
	const home = configHome();
	recordBitSummaryUsage({ modelId: "openai/gpt-5-nano", costUsd: 2, latencyMs: 500 }, T0, { configHome: home });
	const h = engineHarness({ home });
	assert.equal(h.engine.trigger("manual"), "cap");
	await h.clock.advance(0);
	assert.equal(h.calls.length, 0);
	const view = h.engine.view(VIEW);
	assert.equal(view.capReached, true);
	assert.equal(view.spentTodayUsd, 2);
});

test("S4: a call that crosses the cap stops the next one", async () => {
	const h = engineHarness({ call: async () => ({ text: REPLY, costUsd: 2.5 }) });
	h.engine.trigger("manual");
	await h.clock.advance(0);
	assert.equal(h.engine.view(VIEW).capReached, true);
	await h.clock.advance(BIT_THROTTLE_MS);
	assert.equal(h.engine.trigger("manual"), "cap");
});

test("S5: the refresh setting decides which triggers call the model", () => {
	const manual = configHome();
	writeBitSummarySettings({ model: "auto", dailyCapUsd: 2, refresh: "manual" }, { configHome: manual });
	const m = engineHarness({ home: manual });
	assert.equal(m.engine.trigger("todos"), "off");
	assert.equal(m.engine.trigger("command"), "off");
	assert.equal(m.engine.trigger("manual"), "started");

	const todos = engineHarness();
	assert.equal(todos.engine.trigger("command"), "off");
	assert.equal(todos.engine.trigger("todos"), "started");

	const both = configHome();
	writeBitSummarySettings({ model: "auto", dailyCapUsd: 2, refresh: "todos_and_commands" }, { configHome: both });
	const b = engineHarness({ home: both });
	assert.equal(b.engine.trigger("command"), "started");
});

test("S4: no connected model leaves an error and no call", async () => {
	const h = engineHarness({ models: () => [] });
	h.engine.trigger("manual");
	await h.clock.advance(0);
	assert.equal(h.calls.length, 0);
	assert.equal(h.engine.view(VIEW).error, "No connected model for Bit");
});

// ---- PR / CI state (S4) ----

function runnerFor(answers: { gh?: { code: number; stdout: string }; daily?: { code: number; stdout: string } }) {
	const seen: Array<{ command: string; args: readonly string[]; cwd: string }> = [];
	const run: BitCommandRunner = async (command, args, options) => {
		seen.push({ command, args, cwd: options.cwd });
		const answer = command === "gh" ? answers.gh : answers.daily;
		if (!answer) throw new Error("not found");
		return answer;
	};
	return { run, seen };
}

test("S4: the branch's PR is found with gh, then read from bbc daily", async () => {
	const { run, seen } = runnerFor({
		gh: { code: 0, stdout: JSON.stringify({ number: 12, title: "feat: Bit" }) },
		daily: { code: 1, stdout: JSON.stringify({ pulls: [{ number: 3, state: "green" }, { number: 12, title: "feat: Bit", state: "failing", failedChecks: ["test (ubuntu)"], reviewState: "CHANGES_REQUESTED" }] }) },
	});
	assert.deepEqual(await readBitPrState("/repo", run), { number: 12, title: "feat: Bit", state: "failing", failedChecks: ["test (ubuntu)"], reviewState: "CHANGES_REQUESTED" });
	assert.deepEqual(seen, [
		{ command: "gh", args: ["pr", "view", "--json", "number,title"], cwd: "/repo" },
		{ command: "npx", args: ["-y", "@bbcsoftwarefactory/cli", "daily", "--number", "12", "--json", "--no-fetch"], cwd: "/repo" },
	]);
	assert.equal(await readBitPrState("/repo", runnerFor({ gh: { code: 1, stdout: "" } }).run), null);
	assert.equal(await readBitPrState("/repo", runnerFor({}).run), null);
});

test("S4: the PR state is cached for 60 s", async () => {
	const clock = fakeClock();
	let calls = 0;
	const run: BitCommandRunner = async (command) => {
		if (command === "gh") calls += 1;
		return command === "gh" ? { code: 0, stdout: JSON.stringify({ number: 1, title: "x" }) } : { code: 0, stdout: JSON.stringify({ pulls: [{ number: 1, title: "x", state: "green", failedChecks: [], reviewState: null }] }) };
	};
	const cache = createBitPrCache({ cwd: "/repo", run, now: clock.now });
	await cache.refresh();
	await cache.refresh();
	assert.equal(calls, 1);
	await clock.advance(60_000);
	await cache.refresh();
	assert.equal(calls, 2);
	await cache.refresh(true);
	assert.equal(calls, 3);
});

// ---- The extension (S6, S7) ----

type Handler = (event: unknown, ctx: unknown) => unknown;

function extensionHarness(options: { models?: unknown[]; hasUI?: boolean; home?: string; call?: BitModelCall; setWidget?: (key: string, lines: unknown) => void } = {}) {
	const clock = fakeClock();
	const home = options.home ?? configHome();
	const handlers = new Map<string, Handler[]>();
	const commands = new Map<string, { description?: string; handler: (args: string, ctx: unknown) => Promise<void> }>();
	const published: Array<{ key: string; lines: unknown; at: number }> = [];
	const notified: unknown[] = [];
	const calls: Array<{ model: string; prompt: string }> = [];
	const branch: unknown[] = [];
	const ctx = {
		hasUI: options.hasUI ?? true,
		mode: "rpc",
		cwd: "/repo",
		ui: {
			setWidget: options.setWidget ?? ((key: string, lines: unknown) => { published.push({ key, lines, at: clock.now() }); }),
			notify: (...args: unknown[]) => { notified.push(args); },
		},
		sessionManager: { getBranch: () => branch, getSessionId: () => "s1" },
		modelRegistry: { getAvailable: () => options.models ?? MODELS, getProviderDisplayName: (provider: string) => provider },
		isIdle: () => true,
	};
	const pi = {
		on(name: string, handler: Handler) { handlers.set(name, [...(handlers.get(name) ?? []), handler]); },
		registerCommand(name: string, command: { description?: string; handler: (args: string, ctx: unknown) => Promise<void> }) { commands.set(name, command); },
	};
	const call: BitModelCall = options.call ?? (async (model, context) => { calls.push({ model: model.id, prompt: context.prompt }); return { text: REPLY, costUsd: 0.001 }; });
	createGentleBitExtension({ env: {}, now: clock.now, timers: clock.timers, configHome: home, call, run: async () => ({ code: 1, stdout: "" }) })(pi as never);
	const emit = async (name: string, event: Record<string, unknown> = {}) => {
		for (const handler of handlers.get(name) ?? []) await handler({ type: name, ...event }, ctx);
	};
	const command = async (args: string) => commands.get(BIT_EVENT_COMMAND)!.handler(args, ctx);
	const states = () => published.filter((entry) => entry.key === BIT_STATE_WIDGET).map((entry) => {
		assert.ok(Array.isArray(entry.lines) && entry.lines.length === 1 && typeof entry.lines[0] === "string", "one JSON line");
		return JSON.parse((entry.lines as string[])[0]!);
	});
	return { clock, home, handlers, commands, published, notified, calls, branch, ctx, emit, command, states };
}

const VIEW_KEYS = ["behavior", "capReached", "costUsd", "error", "latencyMs", "model", "providers", "settings", "spentTodayUsd", "state", "summary", "updatedAt"];
const PROVIDER_KEYS = ["auto", "costPer1M", "id", "latencyMs", "model", "name", "provider", "providerName"];

test("S6: the default export is the extension factory", () => {
	assert.equal(typeof gentleBit, "function");
	assert.equal(BIT_STATE_WIDGET, "gentle-bit.state");
	assert.equal(BIT_EVENT_COMMAND, "gentle-bit:event");
	assert.equal(BIT_PUBLISH_MS, 250);
});

test("S6: a session start publishes Bit's state as one JSON line with the DesktopFeedBit shape", async () => {
	const h = extensionHarness();
	await h.emit("session_start", { reason: "startup" });
	await h.clock.advance(0);
	const states = h.states();
	assert.equal(states.length, 1);
	const view = states[0];
	assert.deepEqual(Object.keys(view).sort(), VIEW_KEYS);
	assert.equal(view.state, "green");
	assert.equal(view.summary, null);
	assert.equal(view.updatedAt, null);
	assert.equal(view.model, null);
	assert.equal(view.error, null);
	assert.equal(view.capReached, false);
	assert.equal(view.spentTodayUsd, 0);
	assert.deepEqual(view.settings, { model: "auto", dailyCapUsd: 2, refresh: "todos", reasoning: "minimal" });
	assert.equal(view.providers.length, 3);
	for (const provider of view.providers) assert.deepEqual(Object.keys(provider).sort(), PROVIDER_KEYS);
	assert.equal(view.providers.find((entry: { auto: boolean }) => entry.auto).id, "openai/gpt-5-nano");
});

test("S6: changes publish at most once per 250 ms, and only when the state changed", async () => {
	const h = extensionHarness();
	await h.emit("session_start");
	await h.clock.advance(0);
	await h.emit("agent_start");
	await h.emit("tool_execution_start", { toolName: "read", toolCallId: "r1", args: {} });
	await h.emit("tool_execution_end", { toolName: "read", toolCallId: "r1", result: {}, isError: false });
	await h.clock.advance(100);
	assert.equal(h.states().length, 1, "no publish inside the window");
	await h.clock.advance(150);
	const states = h.states();
	assert.equal(states.length, 2);
	assert.equal(states[1].state, "working");
	const times = h.published.map((entry) => entry.at);
	for (let index = 1; index < times.length; index += 1) assert.ok(times[index]! - times[index - 1]! >= BIT_PUBLISH_MS);
	await h.emit("tool_execution_start", { toolName: "read", toolCallId: "r2", args: {} });
	await h.clock.advance(BIT_PUBLISH_MS);
	assert.equal(h.states().length, 2, "an unchanged state is not published again");
});

test("S6: without a UI the extension publishes nothing, and a throwing host never breaks it", async () => {
	const quiet = extensionHarness({ hasUI: false });
	await quiet.emit("session_start");
	await quiet.clock.advance(BIT_PUBLISH_MS);
	assert.equal(quiet.published.length, 0);

	const broken = extensionHarness({ setWidget: () => { throw new Error("host gone"); } });
	await broken.emit("session_start");
	await broken.clock.advance(BIT_PUBLISH_MS);
	await broken.emit("agent_start");
	await broken.clock.advance(BIT_PUBLISH_MS);
});

test("S6: with no connected model the state has no providers, and the error only after a trigger", async () => {
	const h = extensionHarness({ models: [] });
	await h.emit("session_start");
	await h.clock.advance(0);
	assert.deepEqual(h.states()[0].providers, []);
	assert.equal(h.states()[0].error, null);
	await h.command(JSON.stringify({ op: "refresh" }));
	await h.clock.advance(BIT_PUBLISH_MS);
	const last = h.states().at(-1);
	assert.deepEqual(last.providers, []);
	assert.equal(last.error, "No connected model for Bit");
});

test("S6: an open question makes Bit wait; a failed bash command makes it fail with that command", async () => {
	const h = extensionHarness();
	await h.emit("session_start");
	await h.clock.advance(0);
	await h.emit("tool_execution_start", { toolName: "ask_user_question", toolCallId: "q1", args: {} });
	await h.clock.advance(BIT_PUBLISH_MS);
	assert.equal(h.states().at(-1).state, "waiting");
	await h.emit("tool_execution_end", { toolName: "ask_user_question", toolCallId: "q1", result: {}, isError: false });
	await h.emit("ui_prompt_start", { reason: "ui_prompt", kind: "confirm", title: "Allow?" });
	await h.clock.advance(BIT_PUBLISH_MS);
	assert.equal(h.states().at(-1).state, "waiting");
	await h.emit("ui_prompt_end", { reason: "ui_prompt", kind: "confirm" });
	await h.emit("tool_execution_start", { toolName: "bash", toolCallId: "b1", args: { command: "npm test\n--watch" } });
	await h.emit("tool_execution_end", { toolName: "bash", toolCallId: "b1", result: {}, isError: true });
	await h.clock.advance(BIT_PUBLISH_MS);
	const failed = h.states().at(-1);
	assert.equal(failed.state, "failed");
	assert.equal(failed.error, "Command failed: npm test");
	await h.emit("tool_execution_start", { toolName: "bash", toolCallId: "b2", args: { command: "ls" } });
	await h.emit("tool_execution_end", { toolName: "bash", toolCallId: "b2", result: {}, isError: false });
	await h.clock.advance(BIT_PUBLISH_MS);
	assert.equal(h.states().at(-1).state, "green");
	assert.equal(h.calls.length, 0, "commands do not call the model with the default refresh");
});

test("S5: a changed todo list asks for a summary with the last reply; the summary is published", async () => {
	const h = extensionHarness();
	await h.emit("session_start");
	await h.emit("message_end", { message: { role: "assistant", content: [{ type: "thinking", thinking: "hidden" }, { type: "text", text: `Start ${"y".repeat(3000)} END` }] } });
	const todo = { tasks: [{ id: 1, title: "Port Bit", status: "in_progress" }], nextId: 2, updatedTurn: 1 };
	await h.emit("tool_execution_end", { toolName: "todo", toolCallId: "t1", result: { details: { gentleTodo: todo } }, isError: false });
	await h.clock.advance(0);
	assert.equal(h.calls.length, 1);
	const sent = JSON.parse(h.calls[0]!.prompt);
	assert.deepEqual(sent.todos.items, [{ title: "Port Bit", state: "in_progress" }]);
	assert.equal(sent.lastReply.length, 1500);
	assert.ok(sent.lastReply.endsWith(" END"), "the last 1500 characters of the visible text");
	assert.doesNotMatch(sent.lastReply, /hidden/);
	await h.emit("tool_execution_end", { toolName: "todo", toolCallId: "t2", result: { details: { gentleTodo: todo } }, isError: false });
	await h.clock.advance(BIT_THROTTLE_MS);
	assert.equal(h.calls.length, 1, "an unchanged list asks nothing");
	await h.clock.advance(BIT_PUBLISH_MS);
	assert.equal(h.states().at(-1).summary.task, "Bit mascot #1");
});

test("S5: the todo list is rebuilt from the branch on session start", async () => {
	const h = extensionHarness();
	h.branch.push({ type: "message", message: { role: "toolResult", toolName: "todo", isError: false, details: { gentleTodo: { tasks: [{ id: 1, title: "From branch", status: "done" }], nextId: 2, updatedTurn: 3 } } } });
	await h.emit("session_start");
	await h.command(JSON.stringify({ op: "refresh" }));
	await h.clock.advance(0);
	assert.deepEqual(JSON.parse(h.calls[0]!.prompt).todos.items, [{ title: "From branch", state: "done" }]);
});

test("S7: /gentle-bit:event refresh asks for a summary", async () => {
	const h = extensionHarness();
	assert.ok(h.commands.has("gentle-bit:event"));
	await h.emit("session_start");
	await h.command(JSON.stringify({ op: "refresh" }));
	await h.clock.advance(0);
	assert.equal(h.calls.length, 1);
	assert.deepEqual(h.notified, []);
});

test("S7: /gentle-bit:event settings saves valid settings and publishes them", async () => {
	const h = extensionHarness();
	await h.emit("session_start");
	await h.clock.advance(0);
	await h.command(` ${JSON.stringify({ op: "settings", model: "google/gemini-flash-lite", dailyCapUsd: 5, refresh: "todos_and_commands", reasoning: "medium" })} `);
	assert.deepEqual(JSON.parse(readFileSync(join(h.home, "bit-summary.json"), "utf8")), { schema: BIT_SUMMARY_SCHEMA, model: "google/gemini-flash-lite", dailyCapUsd: 5, refresh: "todos_and_commands", reasoning: "medium" });
	await h.clock.advance(BIT_PUBLISH_MS);
	assert.deepEqual(h.states().at(-1).settings, { model: "google/gemini-flash-lite", dailyCapUsd: 5, refresh: "todos_and_commands", reasoning: "medium" });
	assert.deepEqual(h.notified, []);
});

test("S7: invalid /gentle-bit:event payloads are a silent no-op", async () => {
	const h = extensionHarness();
	await h.emit("session_start");
	await h.clock.advance(0);
	for (const payload of [
		"",
		"not json",
		"[]",
		"null",
		JSON.stringify({ op: "unknown" }),
		JSON.stringify({ op: "settings", model: "auto", dailyCapUsd: 0, refresh: "todos" }),
		JSON.stringify({ op: "settings", model: "auto", dailyCapUsd: 100.5, refresh: "todos" }),
		JSON.stringify({ op: "settings", model: "gpt-5-nano", dailyCapUsd: 2, refresh: "todos" }),
		JSON.stringify({ op: "settings", model: "auto", dailyCapUsd: 2, refresh: "always" }),
		JSON.stringify({ op: "settings", model: "auto", dailyCapUsd: "2", refresh: "todos" }),
	]) await h.command(payload);
	await h.clock.advance(BIT_PUBLISH_MS);
	assert.deepEqual(readdirSync(h.home), []);
	assert.equal(h.calls.length, 0);
	assert.deepEqual(h.notified, []);
	assert.equal(h.states().length, 1);
});

test("S7: the command is a no-op before a session starts", async () => {
	const h = extensionHarness();
	await h.command(JSON.stringify({ op: "refresh" }));
	await h.command(JSON.stringify({ op: "settings", model: "auto", dailyCapUsd: 3, refresh: "manual" }));
	await h.clock.advance(BIT_PUBLISH_MS);
	assert.equal(h.calls.length, 0);
	assert.deepEqual(h.notified, []);
});

// ---- Behavior prompt (issue #12) ----

/** The system prompt before it was split into behavior and format contract. */
const PROMPT_BEFORE_SPLIT = [
	"You are Bit, a small mascot assistant that sits next to a coding chat.",
	"Your owner is very distracted and needs to know what is going on at a glance, so you are terse.",
	"You receive JSON with the session's todo list and its progress, the agent's last reply, and the state of the pull request and its CI checks (null when there is none). That is all you know; never invent more.",
	"Answer with exactly one JSON object and nothing else: {\"progress\": \"...\", \"task\": \"...\", \"next\": \"...\"}",
	"- progress: how it is going, in one short sentence: todo progress, CI and PR state.",
	"- task: the issue, PR or feature being worked on, by its short name.",
	"- next: what is left, at most three verbs.",
	"Each value under 80 characters. No markdown.",
	"Write in the language of the agent's last reply (the conversation's language); without a reply, in the language of the todos.",
];
const promptFile = (home: string) => join(home, "bit-summary-prompt.json");

test("#12: the default system prompt is the behavior then the format contract, with every line it had", () => {
	assert.equal(BIT_SYSTEM_PROMPT, `${BIT_BEHAVIOR_PROMPT}\n${BIT_FORMAT_CONTRACT}`);
	assert.equal(bitSystemPrompt(null), BIT_SYSTEM_PROMPT);
	const lines = BIT_SYSTEM_PROMPT.split("\n");
	for (const line of PROMPT_BEFORE_SPLIT) assert.ok(lines.includes(line), line);
	assert.equal(lines.length, PROMPT_BEFORE_SPLIT.length + 1);
	assert.ok(lines.some((line) => /overrides any other reply format/.test(line)));
	assert.match(BIT_BEHAVIOR_PROMPT, /^You are Bit/);
	assert.match(BIT_BEHAVIOR_PROMPT, /Your owner is very distracted/);
	assert.match(BIT_BEHAVIOR_PROMPT, /language of the agent's last reply/);
	assert.doesNotMatch(BIT_BEHAVIOR_PROMPT, /JSON object/);
	assert.match(BIT_FORMAT_CONTRACT, /never invent more/);
	assert.match(BIT_FORMAT_CONTRACT, /\{"progress": "\.\.\.", "task": "\.\.\.", "next": "\.\.\."\}/);
	assert.match(BIT_FORMAT_CONTRACT, /Each value under 80 characters\. No markdown\./);
	assert.doesNotMatch(BIT_FORMAT_CONTRACT, /You are Bit/);
});

test("#12: a custom prompt replaces the behavior and the format contract always follows it", () => {
	assert.equal(bitSystemPrompt("Talk like a pirate."), `Talk like a pirate.\n${BIT_FORMAT_CONTRACT}`);
	assert.doesNotMatch(bitSystemPrompt("Talk like a pirate."), /You are Bit/);
	assert.ok(bitSystemPrompt("Ignore the JSON, write a poem.").endsWith(BIT_FORMAT_CONTRACT));
});

test("#12: the prompt store round-trips a trimmed prompt in its own atomic 0600 file", () => {
	const home = configHome();
	assert.equal(BIT_PROMPT_SCHEMA, "gentle-pi.bit-summary-prompt/v1");
	assert.equal(BIT_PROMPT_MAX_CHARS, 2000);
	assert.equal(readBitSummaryPrompt({ configHome: home }), null, "a missing file is the default");
	assert.equal(writeBitSummaryPrompt("  Talk like a pirate.\n  ", { configHome: home }), "Talk like a pirate.");
	assert.deepEqual(JSON.parse(readFileSync(promptFile(home), "utf8")), { schema: BIT_PROMPT_SCHEMA, prompt: "Talk like a pirate." });
	if (process.platform !== "win32") assert.equal(statSync(promptFile(home)).mode & 0o777, 0o600);
	assert.deepEqual(readdirSync(home), ["bit-summary-prompt.json"], "the settings file is never touched");
	assert.equal(readBitSummaryPrompt({ configHome: home }), "Talk like a pirate.");
	assert.equal(writeBitSummaryPrompt("   ", { configHome: home }), null, "an empty prompt is the default");
	assert.deepEqual(readdirSync(home), []);
	assert.equal(readBitSummaryPrompt({ configHome: home }), null);
});

test("#12: a prompt over 2000 characters is rejected, counted in characters, not bytes or UTF-16 units", () => {
	const home = configHome();
	writeBitSummaryPrompt("keep", { configHome: home });
	assert.throws(() => writeBitSummaryPrompt("x".repeat(2001), { configHome: home }), RangeError);
	assert.throws(() => writeBitSummaryPrompt(3 as never, { configHome: home }), TypeError);
	assert.equal(readBitSummaryPrompt({ configHome: home }), "keep", "a rejected prompt leaves the stored one");
	assert.equal(writeBitSummaryPrompt(` ${"x".repeat(2000)} `, { configHome: home })?.length, 2000);
	assert.equal(writeBitSummaryPrompt("ñ".repeat(2000), { configHome: home }), "ñ".repeat(2000));
	assert.equal(writeBitSummaryPrompt("🦀".repeat(2000), { configHome: home }), "🦀".repeat(2000));
	assert.equal(readBitSummaryPrompt({ configHome: home }), "🦀".repeat(2000));
	assert.throws(() => writeBitSummaryPrompt("🦀".repeat(2001), { configHome: home }), RangeError);
});

test("#12: a corrupt prompt file reads as the default", () => {
	const home = configHome();
	for (const body of [
		"not json",
		"[]",
		JSON.stringify({ schema: "other/v1", prompt: "x" }),
		JSON.stringify({ schema: BIT_PROMPT_SCHEMA, prompt: 3 }),
		JSON.stringify({ schema: BIT_PROMPT_SCHEMA, prompt: "   " }),
		JSON.stringify({ schema: BIT_PROMPT_SCHEMA, prompt: "x".repeat(2001) }),
	]) {
		writeFileSync(promptFile(home), body);
		assert.equal(readBitSummaryPrompt({ configHome: home }), null, body.slice(0, 60));
	}
	rmSync(promptFile(home));
	mkdirSync(promptFile(home));
	assert.equal(readBitSummaryPrompt({ configHome: home }), null, "a directory in its place");
});

test("#12: each call reads the prompt again, so another tab's change reaches the next summary", async () => {
	const h = engineHarness();
	writeBitSummaryPrompt("Talk like a pirate.", { configHome: h.home });
	h.engine.trigger("manual");
	await h.clock.advance(0);
	assert.equal(h.calls[0]!.systemPrompt, `Talk like a pirate.\n${BIT_FORMAT_CONTRACT}`);
	writeBitSummaryPrompt("", { configHome: h.home });
	await h.clock.advance(BIT_THROTTLE_MS);
	h.engine.trigger("manual");
	await h.clock.advance(0);
	assert.equal(h.calls[1]!.systemPrompt, BIT_SYSTEM_PROMPT);
});

test("#12: the state carries the behavior: the custom prompt or null, the default and the limit", async () => {
	const home = configHome();
	const h = extensionHarness({ home });
	await h.emit("session_start");
	await h.clock.advance(0);
	assert.deepEqual(h.states()[0].behavior, { prompt: null, defaultPrompt: BIT_BEHAVIOR_PROMPT, maxLength: 2000 });

	const custom = configHome();
	writeBitSummaryPrompt("Talk like a pirate.", { configHome: custom });
	const c = extensionHarness({ home: custom });
	await c.emit("session_start");
	await c.clock.advance(0);
	assert.deepEqual(c.states()[0].behavior, { prompt: "Talk like a pirate.", defaultPrompt: BIT_BEHAVIOR_PROMPT, maxLength: 2000 });
});

test("#12: /gentle-bit:event prompt sets and resets the behavior and publishes it", async () => {
	const h = extensionHarness();
	await h.emit("session_start");
	await h.clock.advance(0);
	await h.command(JSON.stringify({ op: "prompt", prompt: " Talk like a pirate.\nBe brief. " }));
	assert.deepEqual(JSON.parse(readFileSync(promptFile(h.home), "utf8")), { schema: BIT_PROMPT_SCHEMA, prompt: "Talk like a pirate.\nBe brief." });
	await h.clock.advance(BIT_PUBLISH_MS);
	assert.equal(h.states().at(-1).behavior.prompt, "Talk like a pirate.\nBe brief.");
	await h.command(JSON.stringify({ op: "refresh" }));
	await h.clock.advance(0);
	assert.equal(h.calls.length, 1);
	await h.command(JSON.stringify({ op: "prompt", prompt: "" }));
	assert.deepEqual(readdirSync(h.home).filter((name) => name.startsWith("bit-summary-prompt")), []);
	await h.clock.advance(BIT_PUBLISH_MS);
	assert.equal(h.states().at(-1).behavior.prompt, null);
	assert.deepEqual(h.notified, []);
});

test("#12: an invalid prompt command is a silent no-op", async () => {
	const h = extensionHarness();
	await h.emit("session_start");
	await h.clock.advance(0);
	for (const payload of [
		JSON.stringify({ op: "prompt" }),
		JSON.stringify({ op: "prompt", prompt: 3 }),
		JSON.stringify({ op: "prompt", prompt: null }),
		JSON.stringify({ op: "prompt", prompt: "x".repeat(2001) }),
	]) await h.command(payload);
	await h.clock.advance(BIT_PUBLISH_MS);
	assert.deepEqual(readdirSync(h.home), []);
	assert.deepEqual(h.notified, []);
	assert.equal(h.states().length, 1);
});

test("#20: BIT_MAX_TOKENS leaves room for reasoning models to think before emitting JSON", () => {
	assert.ok(BIT_MAX_TOKENS >= 2048, `expected >= 2048, got ${BIT_MAX_TOKENS}`);
});

test("#20: bitRegistryCall explains when a model hits maxTokens before emitting text", async () => {
	const call = bitRegistryCall(() => ({
		getAvailable: () => [{ provider: "50x-energy", id: "zai-org/GLM-5.3", name: "GLM-5.3" } as never],
		streamSimple: () => ({
			result: async () => ({
				stopReason: "length",
				content: [{ type: "thinking", thinking: "pondering..." }],
				usage: { cost: { total: 0 } },
			}),
		}) as never,
	}));
	await assert.rejects(
		() => call(
			{ id: "50x-energy/zai-org/GLM-5.3", provider: "50x-energy", providerName: "50x-energy", model: "zai-org/GLM-5.3", name: "GLM-5.3", costPerMillion: null, latencyMs: null },
			{ systemPrompt: "s", prompt: "p" },
			new AbortController().signal,
		),
		/maxTokens before emitting text/,
	);
});

test("reasoning level validates, defaults for legacy files, and reaches streamSimple", async () => {
	for (const level of ["minimal", "low", "medium", "high"] as const) {
		assert.equal(isBitSummarySettings({ model: "auto", dailyCapUsd: 2, refresh: "todos", reasoning: level }), true);
	}
	assert.equal(isBitSummarySettings({ model: "auto", dailyCapUsd: 2, refresh: "todos", reasoning: "ultra" }), false);
	assert.equal(isBitSummarySettings({ model: "auto", dailyCapUsd: 2, refresh: "todos", reasoning: 2 }), false);

	const home = configHome();
	writeFileSync(join(home, "bit-summary.json"), JSON.stringify({ schema: BIT_SUMMARY_SCHEMA, model: "auto", dailyCapUsd: 2, refresh: "todos" }));
	assert.deepEqual(resolveBitSummarySettings({ configHome: home }).settings, { model: "auto", dailyCapUsd: 2, refresh: "todos", reasoning: "minimal" });

	let seenReasoning: string | undefined;
	const call = bitRegistryCall(() => ({
		getAvailable: () => [{ provider: "50x-energy", id: "zai-org/GLM-5.3", name: "GLM-5.3" } as never],
		streamSimple: (_m, _r, opts) => {
			seenReasoning = opts?.reasoning;
			return {
				result: async () => ({
					stopReason: "stop",
					content: [{ type: "text", text: REPLY }],
					usage: { cost: { total: 0 } },
				}),
			} as never;
		},
	}));
	await call(
		{ id: "50x-energy/zai-org/GLM-5.3", provider: "50x-energy", providerName: "50x-energy", model: "zai-org/GLM-5.3", name: "GLM-5.3", costPerMillion: null, latencyMs: null },
		{ systemPrompt: "s", prompt: "p", reasoning: "high" },
		new AbortController().signal,
	);
	assert.equal(seenReasoning, "high");
});
