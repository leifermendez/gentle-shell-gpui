// Gentle Shell GPUI: Bit, the summary mascot. Bit reads the session's todos,
// the agent's last reply and its PR/CI state (`bbc daily`), and asks the
// cheapest connected model for three short lines: how it is going, the task,
// what is next. The app draws Bit from `gentle-bit.state` (one JSON line,
// published on every change) and talks back with `/gentle-bit:event {json}`.
// Ported from gentle-shell's Herdr Bit (lib/bit-summary*.ts): same throttle,
// idle and cap gates, and the same settings and usage files, so both share
// them. Copied alone into the app's extensions folder, so it imports nothing
// relative. Written by the app; edits here are overwritten.
import type { ExtensionAPI, ExtensionContext, ModelRegistry } from "@earendil-works/pi-coding-agent";
import type { AssistantMessage, Context } from "@earendil-works/pi-ai";
import { execFile } from "node:child_process";
import { randomUUID } from "node:crypto";
import { closeSync, constants, fstatSync, mkdirSync, openSync, readSync, realpathSync, renameSync, rmSync, writeFileSync } from "node:fs";
import { homedir } from "node:os";
import { isAbsolute, join, relative, resolve } from "node:path";

export const BIT_STATE_WIDGET = "gentle-bit.state";
export const BIT_EVENT_COMMAND = "gentle-bit:event";
/** The app hears of a change at most this often. */
export const BIT_PUBLISH_MS = 250;
export const BIT_THROTTLE_MS = 30_000;
export const BIT_IDLE_MS = 15 * 60_000;
export const BIT_CALL_TIMEOUT_MS = 20_000;
/** Leaves room for reasoning models to think before emitting the short JSON reply. */
export const BIT_MAX_TOKENS = 2048;
/** The tail of the last reply Bit reads. */
const BIT_REPLY_TEXT = 1500;
/** Bash commands remembered between a call's start and end, for the error line. */
const BIT_COMMANDS = 32;
const QUESTION_TOOLS = ["ask_user_choice", "ask_user_question"];
const TODO_TOOL_NAME = "todo";
const TODO_DETAILS_KEY = "gentleTodo";

type Json = Record<string, unknown>;

const object = (value: unknown): Json | undefined =>
	typeof value === "object" && value !== null && !Array.isArray(value) ? value as Json : undefined;
const record = (value: unknown): Json => object(value) ?? {};
const clip = (text: string, max: number) => (text.length > max ? `${text.slice(0, max - 1)}…` : text);

export interface BitTimers {
	set(fn: () => void, ms: number): unknown;
	clear(handle: unknown): void;
}

const realTimers: BitTimers = {
	set(fn, ms) {
		const handle = setTimeout(fn, ms);
		handle.unref?.();
		return handle;
	},
	clear(handle) { clearTimeout(handle as ReturnType<typeof setTimeout>); },
};

// ---- Shared with gentle-pi: its config home and its local day ----

/**
 * gentle-pi's config home (lib/agent-home.ts, resolveGentlePiConfigHome): a
 * bundled prefix's `config/gentle-ai` when this Pi runs from that prefix, then
 * GENTLE_PI_CONFIG_HOME, then the launcher's absolute GENTLE_SHELL_CONFIG_HOME,
 * then ~/.pi/gentle-ai. Empty values count as unset.
 */
export function gentlePiConfigHome(env: NodeJS.ProcessEnv = process.env, home: string = homedir(), script: string | undefined = process.argv[1]): string {
	const prefix = env.GENTLE_SHELL_PREFIX;
	if (prefix && isAbsolute(prefix) && script) {
		try {
			const inside = relative(realpathSync(join(prefix, "versions")), realpathSync(script));
			if (inside && !inside.startsWith("..") && !isAbsolute(inside)) return join(prefix, "config", "gentle-ai");
		} catch { /* not a bundled install */ }
	}
	if (env.GENTLE_PI_CONFIG_HOME) return env.GENTLE_PI_CONFIG_HOME;
	const marker = env.GENTLE_SHELL_CONFIG_HOME;
	if (marker && isAbsolute(marker)) return marker;
	return join(home, ".pi", "gentle-ai");
}

export function localDayKey(ms: number): string {
	const date = new Date(ms);
	return `${date.getFullYear()}-${String(date.getMonth() + 1).padStart(2, "0")}-${String(date.getDate()).padStart(2, "0")}`;
}

// ---- Todos (gentle-pi lib/shell-todo.ts) ----

export interface TodoTask {
	id: number;
	title: string;
	status: string;
	note?: string;
}

export interface TodoState {
	tasks: TodoTask[];
	nextId: number;
	updatedTurn: number | null;
}

/** Dropped tasks are neither done nor open. */
export function todoSummary(state: TodoState): { done: number; total: number; open: number } {
	const count = (status: string) => state.tasks.filter((task) => task.status === status).length;
	const done = count("done");
	return { done, total: state.tasks.length, open: state.tasks.length - done - count("dropped") };
}

/** The last todo snapshot on the branch (every todo result carries the full list). */
export function replayTodo(entries: readonly unknown[]): TodoState {
	let state: TodoState = { tasks: [], nextId: 1, updatedTurn: null };
	for (const entry of entries) {
		const message = record(record(entry).message);
		if (record(entry).type !== "message" || message.role !== "toolResult" || message.toolName !== TODO_TOOL_NAME || message.isError === true) continue;
		const ours = object(record(message.details)[TODO_DETAILS_KEY]) as TodoState | undefined;
		if (ours && Array.isArray(ours.tasks)) state = { tasks: ours.tasks, nextId: ours.nextId, updatedTurn: ours.updatedTurn ?? null };
	}
	return state;
}

// ---- Settings and usage (gentle-pi lib/bit-summary-store.ts) ----

export const BIT_SUMMARY_SCHEMA = "gentle-pi.bit-summary/v1";
export const BIT_SUMMARY_USAGE_SCHEMA = "gentle-pi.bit-summary-usage/v1";
export const BIT_REFRESH_MODES = ["todos", "todos_and_commands", "manual"] as const;
export type BitRefreshMode = (typeof BIT_REFRESH_MODES)[number];
export const BIT_REASONING_LEVELS = ["minimal", "low", "medium", "high"] as const;
export type BitReasoningLevel = (typeof BIT_REASONING_LEVELS)[number];
export const BIT_MAX_DAILY_CAP_USD = 100;
/** Calls averaged into a model's latency, and models remembered. */
export const BIT_LATENCY_SAMPLES = 5;
const BIT_LATENCY_MODELS = 50;
const SETTINGS_BYTES = 4096;
const USAGE_BYTES = 64 * 1024;

export interface BitSummarySettings {
	/** "auto" or a connected model as "provider/modelId". */
	model: string;
	dailyCapUsd: number;
	refresh: BitRefreshMode;
	reasoning?: BitReasoningLevel;
}
export const DEFAULT_BIT_SUMMARY_SETTINGS: BitSummarySettings = { model: "auto", dailyCapUsd: 2, refresh: "todos", reasoning: "minimal" };
export interface BitSummaryStoreOptions { configHome?: string }

export interface BitSummaryResolution {
	settings: BitSummarySettings;
	malformed: boolean;
	readError: boolean;
	file: string;
	source: "global_file" | "default";
}

/** The model id is everything after the first slash (OpenRouter ids have their own). */
const MODEL_REF = /^[^/\s\u0000-\u001f\u007f]+\/[^\s\u0000-\u001f\u007f]+$/;

export function isBitModelChoice(value: unknown): value is string {
	return value === "auto" || (typeof value === "string" && value.length <= 256 && MODEL_REF.test(value));
}

export function isBitDailyCap(value: unknown): value is number {
	return typeof value === "number" && Number.isFinite(value) && value > 0 && value <= BIT_MAX_DAILY_CAP_USD;
}

export function isBitSummarySettings(value: unknown): value is BitSummarySettings {
	const settings = object(value);
	if (!settings) return false;
	const keys = Object.keys(settings);
	const hasReasoning = Object.hasOwn(settings, "reasoning");
	if (keys.length !== (hasReasoning ? 4 : 3)) return false;
	return Object.hasOwn(settings, "model") && Object.hasOwn(settings, "dailyCapUsd") && Object.hasOwn(settings, "refresh")
		&& isBitModelChoice(settings.model) && isBitDailyCap(settings.dailyCapUsd)
		&& BIT_REFRESH_MODES.includes(settings.refresh as BitRefreshMode)
		&& (!hasReasoning || BIT_REASONING_LEVELS.includes(settings.reasoning as BitReasoningLevel));
}

const normalizeBitSummarySettings = (settings: BitSummarySettings): Required<BitSummarySettings> => ({
	model: settings.model,
	dailyCapUsd: settings.dailyCapUsd,
	refresh: settings.refresh,
	reasoning: settings.reasoning ?? "minimal",
});

const storeFile = (options: BitSummaryStoreOptions, name: string) => join(resolve(options.configHome ?? gentlePiConfigHome()), name);

/** The file's text, or `missing`; directories, FIFOs and oversized files are read errors. */
function readBounded(file: string, max: number): { text: string } | { missing: true } {
	let fd: number | undefined;
	try {
		fd = openSync(file, constants.O_RDONLY | (constants.O_NONBLOCK ?? 0));
		const stat = fstatSync(fd);
		if (!stat.isFile() || stat.size > max) throw new Error("Unsupported Bit store file");
		const buffer = Buffer.alloc(max + 1);
		const length = readSync(fd, buffer, 0, buffer.length, 0);
		if (length > max) throw new Error("Oversized Bit store file");
		return { text: buffer.toString("utf8", 0, length) };
	} catch (error) {
		if (typeof error === "object" && error !== null && "code" in error && error.code === "ENOENT") return { missing: true };
		throw error;
	} finally {
		if (fd !== undefined) closeSync(fd);
	}
}

function writeAtomic(file: string, body: unknown): void {
	const temporary = `${file}.${randomUUID()}.tmp`;
	mkdirSync(resolve(file, ".."), { recursive: true });
	try {
		writeFileSync(temporary, `${JSON.stringify(body)}\n`, { flag: "wx", mode: 0o600 });
		renameSync(temporary, file);
	} catch (error) {
		try { rmSync(temporary, { force: true }); } catch { /* keep the original error */ }
		throw error;
	}
}

export function resolveBitSummarySettings(options: BitSummaryStoreOptions = {}): BitSummaryResolution {
	const file = storeFile(options, "bit-summary.json");
	const fallback = { settings: { ...DEFAULT_BIT_SUMMARY_SETTINGS }, file };
	let read: ReturnType<typeof readBounded>;
	try { read = readBounded(file, SETTINGS_BYTES); } catch { return { ...fallback, malformed: false, readError: true, source: "global_file" }; }
	if ("missing" in read) return { ...fallback, malformed: false, readError: false, source: "default" };
	let settings: BitSummarySettings | undefined;
	try {
		const { schema, ...candidate } = object(JSON.parse(read.text)) ?? {};
		if (schema === BIT_SUMMARY_SCHEMA && isBitSummarySettings(candidate)) settings = normalizeBitSummarySettings(candidate);
	} catch { /* Invalid JSON is malformed, not a read failure. */ }
	return { ...fallback, settings: settings ?? fallback.settings, malformed: !settings, readError: false, source: "global_file" };
}

/** Validate both the new value and the existing store before atomic replacement. */
export function writeBitSummarySettings(settings: BitSummarySettings, options: BitSummaryStoreOptions = {}): string {
	if (!isBitSummarySettings(settings)) throw new TypeError("Invalid Bit settings");
	const current = resolveBitSummarySettings(options);
	if (current.malformed || current.readError) throw new Error("Refusing to overwrite unreadable or malformed Bit settings");
	const normalized = normalizeBitSummarySettings(settings);
	writeAtomic(current.file, { schema: BIT_SUMMARY_SCHEMA, model: normalized.model, dailyCapUsd: normalized.dailyCapUsd, refresh: normalized.refresh, reasoning: normalized.reasoning });
	return current.file;
}

export interface BitSummaryUsage {
	/** The local day `spentUsd` counts. */
	day: string;
	spentUsd: number;
	/** Average latency of the last calls, per "provider/modelId". */
	latency: Record<string, number>;
}

interface UsageFile { day: string; spentUsd: number; samples: Record<string, number[]> }

const sampleList = (value: unknown): number[] => (Array.isArray(value) ? value.filter((ms) => typeof ms === "number" && Number.isFinite(ms) && ms >= 0).slice(-BIT_LATENCY_SAMPLES) : []);

function readUsageFile(options: BitSummaryStoreOptions): UsageFile {
	const empty: UsageFile = { day: "", spentUsd: 0, samples: {} };
	try {
		const read = readBounded(storeFile(options, "bit-summary-usage.json"), USAGE_BYTES);
		if ("missing" in read) return empty;
		const data = object(JSON.parse(read.text));
		if (!data || data.schema !== BIT_SUMMARY_USAGE_SCHEMA) return empty;
		const samples: Record<string, number[]> = {};
		for (const [id, list] of Object.entries(object(data.samples) ?? {}).slice(0, BIT_LATENCY_MODELS)) {
			const kept = sampleList(list);
			if (kept.length > 0) samples[id] = kept;
		}
		const spent = typeof data.spentUsd === "number" && Number.isFinite(data.spentUsd) && data.spentUsd >= 0 ? data.spentUsd : 0;
		return { day: typeof data.day === "string" ? data.day : "", spentUsd: spent, samples };
	} catch { return empty; }
}

const average = (list: readonly number[]) => Math.round(list.reduce((sum, ms) => sum + ms, 0) / list.length);
const usd = (value: number) => Math.round(value * 1e9) / 1e9;

function usageView(file: UsageFile, today: string): BitSummaryUsage {
	const latency: Record<string, number> = {};
	for (const [id, list] of Object.entries(file.samples)) latency[id] = average(list);
	return { day: today, spentUsd: file.day === today ? usd(file.spentUsd) : 0, latency };
}

export function readBitSummaryUsage(now: number, options: BitSummaryStoreOptions = {}): BitSummaryUsage {
	return usageView(readUsageFile(options), localDayKey(now));
}

/**
 * Adds one call's cost and latency. Sessions share the file: two writes racing
 * may drop one call's cost (a slight undercount of the day's spend).
 */
export function recordBitSummaryUsage(sample: { modelId: string; costUsd: number; latencyMs: number }, now: number, options: BitSummaryStoreOptions = {}): BitSummaryUsage {
	const today = localDayKey(now);
	const file = readUsageFile(options);
	const cost = Number.isFinite(sample.costUsd) && sample.costUsd > 0 ? sample.costUsd : 0;
	const spentUsd = (file.day === today ? file.spentUsd : 0) + cost;
	const { [sample.modelId]: previous = [], ...others } = file.samples;
	const samples: Record<string, number[]> = { ...others, [sample.modelId]: sampleList([...previous, Math.max(0, Math.round(sample.latencyMs))]) };
	const ids = Object.keys(samples);
	for (const id of ids.slice(0, Math.max(0, ids.length - BIT_LATENCY_MODELS))) delete samples[id];
	const next: UsageFile = { day: today, spentUsd, samples };
	writeAtomic(storeFile(options, "bit-summary-usage.json"), { schema: BIT_SUMMARY_USAGE_SCHEMA, ...next });
	return usageView(next, today);
}

// ---- Behavior prompt (BBC Shell only) ----
// Its own file: Herdr's Bit reads bit-summary.json as exactly three keys, so
// a fourth would make it discard the person's settings.

export const BIT_PROMPT_SCHEMA = "gentle-pi.bit-summary-prompt/v1";
export const BIT_PROMPT_MAX_CHARS = 2000;
/** 2000 characters escaped as JSON (`\uXXXX` at worst) and the schema. */
const PROMPT_BYTES = 16 * 1024;
const PROMPT_FILE = "bit-summary-prompt.json";

/** Characters as people count them (code points), not UTF-16 units. */
const promptChars = (text: string) => [...text].length;

/** The custom behavior prompt, or null for Bit's own (missing, empty, oversized or unreadable file). */
export function readBitSummaryPrompt(options: BitSummaryStoreOptions = {}): string | null {
	try {
		const read = readBounded(storeFile(options, PROMPT_FILE), PROMPT_BYTES);
		if ("missing" in read) return null;
		const data = object(JSON.parse(read.text));
		if (data?.schema !== BIT_PROMPT_SCHEMA || typeof data.prompt !== "string") return null;
		const prompt = data.prompt.trim();
		return prompt && promptChars(prompt) <= BIT_PROMPT_MAX_CHARS ? prompt : null;
	} catch { return null; }
}

/** Stores `prompt` trimmed (empty removes the file: Bit's own again) and returns what is now in use. */
export function writeBitSummaryPrompt(prompt: string, options: BitSummaryStoreOptions = {}): string | null {
	if (typeof prompt !== "string") throw new TypeError("Invalid Bit prompt");
	const trimmed = prompt.trim();
	if (promptChars(trimmed) > BIT_PROMPT_MAX_CHARS) throw new RangeError(`The Bit prompt is longer than ${BIT_PROMPT_MAX_CHARS} characters`);
	const file = storeFile(options, PROMPT_FILE);
	if (!trimmed) {
		rmSync(file, { force: true });
		return null;
	}
	writeAtomic(file, { schema: BIT_PROMPT_SCHEMA, prompt: trimmed });
	return trimmed;
}

// ---- Providers, state, prompt (gentle-pi lib/bit-summary.ts) ----

export const BIT_STATES = ["green", "working", "waiting", "failed", "idle"] as const;
export type BitState = (typeof BIT_STATES)[number];

export interface BitSummaryText {
	progress: string;
	task: string;
	next: string;
}

export interface BitProvider {
	id: string;
	provider: string;
	providerName: string;
	model: string;
	name: string;
	/** USD per 1M tokens: input + output. */
	costPer1M: number;
	latencyMs: number | null;
	/** The current Auto pick. */
	auto: boolean;
}

/** The behavior prompt the settings panel edits. */
export interface BitBehavior {
	/** The custom prompt, or null when Bit uses its own. */
	prompt: string | null;
	defaultPrompt: string;
	maxLength: number;
}

/** What the app reads from `gentle-bit.state`: the Herdr snapshot's `bit` field, plus `behavior`. */
export interface DesktopFeedBit {
	state: BitState;
	summary: BitSummaryText | null;
	/** ms epoch of the summary. */
	updatedAt: number | null;
	model: { id: string; name: string } | null;
	latencyMs: number | null;
	/** USD of the last summary. */
	costUsd: number | null;
	error: string | null;
	capReached: boolean;
	spentTodayUsd: number;
	settings: BitSummarySettings;
	providers: BitProvider[];
	behavior: BitBehavior;
}

/** A connected model as pi's registry lists it (`ctx.modelRegistry.getAvailable()`). */
export interface BitModelInput {
	provider: string;
	id: string;
	name?: string;
	cost?: { input?: number; output?: number };
}

const price = (value: unknown) => (typeof value === "number" && Number.isFinite(value) && value > 0 ? value : 0);

/** Lowest price, then the lower measured latency (unknown after known), then registry order. */
function autoIndex(list: readonly BitProvider[]): number {
	let best = -1;
	list.forEach((entry, index) => {
		const pick = list[best];
		if (!pick || entry.costPer1M < pick.costPer1M) { best = index; return; }
		if (entry.costPer1M > pick.costPer1M || entry.latencyMs === null) return;
		if (pick.latencyMs === null || entry.latencyMs < pick.latencyMs) best = index;
	});
	return best;
}

export function bitProviders(models: readonly BitModelInput[], latencyOf: (id: string) => number | null, providerName?: (provider: string) => string | undefined): BitProvider[] {
	const list: BitProvider[] = [];
	for (const model of models) {
		if (typeof model?.provider !== "string" || typeof model.id !== "string" || !model.provider || !model.id) continue;
		const id = `${model.provider}/${model.id}`;
		let display: string | undefined;
		try { display = providerName?.(model.provider); } catch { display = undefined; }
		list.push({
			id,
			provider: model.provider,
			providerName: display || model.provider,
			model: model.id,
			name: typeof model.name === "string" && model.name ? model.name : model.id,
			// Rounded so float noise never breaks a price tie.
			costPer1M: Math.round((price(model.cost?.input) + price(model.cost?.output)) * 1e6) / 1e6,
			latencyMs: latencyOf(id),
			auto: false,
		});
	}
	const auto = autoIndex(list);
	if (auto >= 0) list[auto]!.auto = true;
	return list;
}

/** The configured model when it is connected, else the Auto pick. */
export function resolveBitModel(choice: string, providers: readonly BitProvider[]): BitProvider | undefined {
	return (choice !== "auto" ? providers.find((entry) => entry.id === choice) : undefined) ?? providers.find((entry) => entry.auto);
}

export function bitState(signals: { waiting: boolean; failed: boolean; working: boolean; idle: boolean }): BitState {
	if (signals.waiting) return "waiting";
	if (signals.failed) return "failed";
	if (signals.working) return "working";
	return signals.idle ? "idle" : "green";
}

/** The PR of the session's branch, as `bbc daily` reports it. */
export interface BitPrState {
	number: number;
	title: string;
	state: "green" | "pending" | "failing" | "conflicting";
	failedChecks: string[];
	reviewState: string | null;
}

export interface BitSummaryInput {
	todo: TodoState;
	lastReply: string | undefined;
	pr: BitPrState | null;
}

export const BIT_INPUT_LIMITS = { todos: 30, todoTitle: 120, reply: 1500, field: 160 } as const;

/** Who Bit is and how it talks: the part a person may replace. */
export const BIT_BEHAVIOR_PROMPT = [
	"You are Bit, a small mascot assistant that sits next to a coding chat.",
	"Your owner is very distracted and needs to know what is going on at a glance, so you are terse.",
	"Write in the language of the agent's last reply (the conversation's language); without a reply, in the language of the todos.",
].join("\n");

/** What Bit reads and the reply the bubble needs: always sent, after any behavior. */
export const BIT_FORMAT_CONTRACT = [
	"You receive JSON with the session's todo list and its progress, the agent's last reply, and the state of the pull request and its CI checks (null when there is none). That is all you know; never invent more.",
	"This reply format overrides any other reply format asked for above: put that content into these fields.",
	"Answer with exactly one JSON object and nothing else: {\"progress\": \"...\", \"task\": \"...\", \"next\": \"...\"}",
	"- progress: how it is going, in one short sentence: todo progress, CI and PR state.",
	"- task: the issue, PR or feature being worked on, by its short name.",
	"- next: what is left, at most three verbs.",
	"Each value under 80 characters. No markdown.",
].join("\n");

/** The behavior (a custom one, else Bit's) followed by the format contract. */
export function bitSystemPrompt(custom: string | null | undefined): string {
	return `${custom || BIT_BEHAVIOR_PROMPT}\n${BIT_FORMAT_CONTRACT}`;
}

export const BIT_SYSTEM_PROMPT = bitSystemPrompt(null);

/** The user message: only the todos, the last reply and the PR state, bounded. */
export function bitSummaryPrompt(input: BitSummaryInput): string {
	const tasks = input.todo.tasks ?? [];
	return JSON.stringify({
		todos: {
			items: tasks.slice(0, BIT_INPUT_LIMITS.todos).map((task) => ({ title: clip(String(task.title ?? ""), BIT_INPUT_LIMITS.todoTitle), state: task.status })),
			progress: todoSummary(input.todo),
		},
		lastReply: input.lastReply ? clip(input.lastReply, BIT_INPUT_LIMITS.reply) : null,
		pr: input.pr ? { number: input.pr.number, title: clip(input.pr.title, BIT_INPUT_LIMITS.todoTitle), state: input.pr.state, failedChecks: input.pr.failedChecks.slice(0, 5), reviewState: input.pr.reviewState } : null,
	});
}

/** Where the balanced `{...}` starting at `start` ends (strings respected); -1 when it never closes. */
function objectEnd(text: string, start: number): number {
	let depth = 0;
	let inString = false;
	for (let i = start; i < text.length; i++) {
		const char = text[i];
		if (inString) {
			if (char === "\\") i++;
			else if (char === "\"") inString = false;
		} else if (char === "\"") inString = true;
		else if (char === "{") depth++;
		else if (char === "}" && --depth === 0) return i;
	}
	return -1;
}

/** The three fields of the first JSON object in the reply that has them; undefined when none does. */
export function parseBitSummary(text: string): BitSummaryText | undefined {
	if (typeof text !== "string") return undefined;
	const field = (line: string) => clip(line.replace(/[\u0000-\u001f\u007f]+/g, " ").trim(), BIT_INPUT_LIMITS.field);
	for (let start = text.indexOf("{"); start >= 0; start = text.indexOf("{", start + 1)) {
		const end = objectEnd(text, start);
		if (end < 0) continue;
		let value: unknown;
		try { value = JSON.parse(text.slice(start, end + 1)); } catch { continue; }
		const fields = object(value);
		if (!fields) continue;
		const { progress, task, next } = fields;
		if (typeof progress === "string" && typeof task === "string" && typeof next === "string") {
			return { progress: field(progress), task: field(task), next: field(next) };
		}
	}
	return undefined;
}

// ---- PR and CI state (gentle-pi lib/bit-summary-pr.ts) ----

export type BitCommandRunner = (command: string, args: readonly string[], options: { cwd: string; timeoutMs: number }) => Promise<{ code: number | null; stdout: string }>;

/** How long a PR state is reused before it is read again. */
export const BIT_PR_TTL_MS = 60_000;
const GH_TIMEOUT_MS = 10_000;
const DAILY_TIMEOUT_MS = 30_000;
const MAX_BUFFER = 1024 * 1024;
const PR_STATES = new Set(["green", "pending", "failing", "conflicting"]);

export const bitCommandRunner: BitCommandRunner = (command, args, options) => new Promise((done) => {
	// npx is a .cmd shim on Windows; the arguments are fixed words and a number.
	const windows = process.platform === "win32";
	execFile(windows && command === "npx" ? "npx.cmd" : command, [...args], {
		cwd: options.cwd,
		encoding: "utf8",
		shell: windows,
		windowsHide: true,
		timeout: options.timeoutMs,
		maxBuffer: MAX_BUFFER,
		env: { ...process.env, GH_PROMPT_DISABLED: "1", NO_COLOR: "1" },
	}, (error, stdout) => {
		const code = error ? (typeof (error as { code?: unknown }).code === "number" ? (error as { code: number }).code : null) : 0;
		done({ code, stdout: typeof stdout === "string" ? stdout : "" });
	});
});

function json(text: string): unknown {
	try { return JSON.parse(text); } catch { return undefined; }
}

/** `bbc daily` lists open pulls without their head branch, so `gh pr view` names the branch's PR first. */
export async function readBitPrState(cwd: string, run: BitCommandRunner): Promise<BitPrState | null> {
	try {
		const view = await run("gh", ["pr", "view", "--json", "number,title"], { cwd, timeoutMs: GH_TIMEOUT_MS });
		const pr = view.code === 0 ? object(json(view.stdout)) : undefined;
		const number = pr?.number;
		if (typeof number !== "number" || !Number.isSafeInteger(number) || number <= 0) return null;
		// bbc daily exits non-zero when its audit fails; the report still answers.
		const daily = await run("npx", ["-y", "@bbcsoftwarefactory/cli", "daily", "--number", String(number), "--json", "--no-fetch"], { cwd, timeoutMs: DAILY_TIMEOUT_MS });
		const pulls = object(json(daily.stdout))?.pulls;
		const pull = Array.isArray(pulls) ? pulls.map(object).find((entry) => entry?.number === number) : undefined;
		if (!pull || typeof pull.state !== "string" || !PR_STATES.has(pull.state)) return null;
		const title = typeof pull.title === "string" ? pull.title : typeof pr?.title === "string" ? pr.title : "";
		const failedChecks = Array.isArray(pull.failedChecks) ? pull.failedChecks.filter((name): name is string => typeof name === "string").slice(0, 10) : [];
		return { number, title, state: pull.state as BitPrState["state"], failedChecks, reviewState: typeof pull.reviewState === "string" ? pull.reviewState : null };
	} catch {
		return null;
	}
}

export interface BitPrCache {
	/** The last state read (null before the first answer, or without a PR). */
	get(): BitPrState | null;
	/** Reads again when older than the TTL, or always with `force`; one read at a time. */
	refresh(force?: boolean): Promise<BitPrState | null>;
}

export function createBitPrCache(options: { cwd: string; run: BitCommandRunner; now: () => number; ttlMs?: number }): BitPrCache {
	const ttlMs = options.ttlMs ?? BIT_PR_TTL_MS;
	let state: BitPrState | null = null;
	let readAt = -Infinity;
	let inFlight: Promise<BitPrState | null> | undefined;
	return {
		get: () => state,
		refresh(force = false) {
			if (inFlight) return inFlight;
			if (!force && options.now() - readAt < ttlMs) return Promise.resolve(state);
			readAt = options.now();
			inFlight = readBitPrState(options.cwd, options.run).then((next) => {
				state = next;
				inFlight = undefined;
				return next;
			});
			return inFlight;
		},
	};
}

// ---- The engine (gentle-pi lib/bit-summary-engine.ts) ----
// A trigger runs one out-of-band call at most every 30 s (triggers inside the
// window coalesce into one call when it opens), never while the session has
// been idle for 15 min, and never once today's spend reached the daily cap.

export type BitTrigger = "todos" | "command" | "manual";
/** What a trigger did: `queued` runs when the throttle window (or the call in flight) ends. */
export type BitTriggerStatus = "started" | "queued" | "off" | "idle" | "cap" | "closed";
export type BitModelCall = (model: BitProvider, context: { systemPrompt: string; prompt: string; reasoning?: BitReasoningLevel }, signal: AbortSignal) => Promise<{ text: string; costUsd: number }>;

export interface BitEngineOptions {
	now: () => number;
	timers: BitTimers;
	/** Where the settings and usage files live; defaults to gentle-pi's config home. */
	configHome?: string;
	models: () => readonly BitModelInput[];
	providerName?: (provider: string) => string | undefined;
	call: BitModelCall;
	/** What the session shows now; the PR state is added here. */
	input: () => { todo: TodoState; lastReply: string | undefined };
	pr?: BitPrCache;
	/** True while the agent works: a busy session is never idle. */
	busy?: () => boolean;
	/** Bit changed: publish again. */
	onChange: () => void;
}

/** What the session knows: an open question or prompt, the last command's failure, live work. */
export interface BitViewSignals {
	waiting: boolean;
	failed: boolean;
	working: boolean;
	error: string | null;
}

export interface BitEngine {
	trigger(reason: BitTrigger): BitTriggerStatus;
	/** The session did something: Bit wakes and the idle clock restarts. */
	activity(): void;
	view(signals: BitViewSignals): DesktopFeedBit;
	/** Writes the settings store (throws when it cannot) and applies them. */
	saveSettings(settings: BitSummarySettings): void;
	/** Writes the behavior prompt (empty: Bit's own; throws when invalid) and applies it. */
	savePrompt(prompt: string): void;
	close(): void;
}

const ERROR_TEXT = 120;
const firstLine = (value: unknown) => String(value ?? "").split("\n", 1)[0]!.slice(0, ERROR_TEXT);

export function createBitSummaryEngine(options: BitEngineOptions): BitEngine {
	const store = { configHome: options.configHome };
	let settings = resolveBitSummarySettings(store).settings;
	let behavior = readBitSummaryPrompt(store);
	let usage: BitSummaryUsage = readBitSummaryUsage(options.now(), store);
	let lastActivity = options.now();
	let idleTimer: unknown;
	let throttle: unknown;
	let pending = false;
	let inFlight: AbortController | undefined;
	let lastCallAt = -Infinity;
	let summary: BitSummaryText | null = null;
	let updatedAt: number | null = null;
	let model: DesktopFeedBit["model"] = null;
	let latencyMs: number | null = null;
	let costUsd: number | null = null;
	let error: string | null = null;
	let closed = false;

	const changed = () => {
		if (closed) return;
		try { options.onChange(); } catch { /* the host decides when to publish */ }
	};
	const busy = () => { try { return options.busy?.() === true; } catch { return false; } };
	const idle = () => !busy() && options.now() - lastActivity >= BIT_IDLE_MS;
	const armIdle = () => {
		if (idleTimer !== undefined) options.timers.clear(idleTimer);
		idleTimer = options.timers.set(() => { idleTimer = undefined; changed(); }, BIT_IDLE_MS);
	};
	const spent = () => (usage.day === localDayKey(options.now()) ? usage.spentUsd : 0);
	const capReached = () => spent() >= settings.dailyCapUsd;
	// Other sessions share these files: read them again before deciding to call.
	const reload = () => {
		try { settings = resolveBitSummarySettings(store).settings; } catch { /* keep the last */ }
		try { usage = readBitSummaryUsage(options.now(), store); } catch { /* keep the last */ }
		behavior = readBitSummaryPrompt(store);
	};
	const providers = () => {
		let models: readonly BitModelInput[] = [];
		try { models = options.models() ?? []; } catch { models = []; }
		return bitProviders(models, (id) => usage.latency[id] ?? null, options.providerName);
	};
	const enabled = (reason: BitTrigger) => reason === "manual"
		|| (reason === "todos" ? settings.refresh !== "manual" : settings.refresh === "todos_and_commands");

	const run = async (choice: BitProvider) => {
		const controller = new AbortController();
		inFlight = controller;
		lastCallAt = options.now();
		let timeout: unknown;
		try {
			const pr = options.pr ? await options.pr.refresh(true) : null;
			if (closed) return;
			const prompt = bitSummaryPrompt({ ...options.input(), pr });
			behavior = readBitSummaryPrompt(store);
			timeout = options.timers.set(() => controller.abort(), BIT_CALL_TIMEOUT_MS);
			const started = options.now();
			const result = await options.call(choice, { systemPrompt: bitSystemPrompt(behavior), prompt, reasoning: settings.reasoning ?? "minimal" }, controller.signal);
			if (closed) return;
			const elapsed = Math.max(0, options.now() - started);
			const cost = typeof result?.costUsd === "number" && Number.isFinite(result.costUsd) && result.costUsd > 0 ? result.costUsd : 0;
			try { usage = recordBitSummaryUsage({ modelId: choice.id, costUsd: cost, latencyMs: elapsed }, options.now(), store); }
			catch { usage = { ...usage, spentUsd: spent() + cost, day: localDayKey(options.now()) }; }
			model = { id: choice.id, name: choice.name };
			latencyMs = elapsed;
			costUsd = cost;
			const parsed = parseBitSummary(result?.text ?? "");
			if (parsed) {
				summary = parsed;
				updatedAt = options.now();
				error = null;
			} else {
				const said = firstLine(String(result?.text ?? "").trim());
				error = `Bit could not read the summary: ${said || "the model sent no text"}`;
			}
		} catch (failure) {
			error = controller.signal.aborted ? "The summary call timed out" : `The summary call failed: ${firstLine(failure instanceof Error ? failure.message : failure)}`;
		} finally {
			if (timeout !== undefined) options.timers.clear(timeout);
			if (inFlight === controller) inFlight = undefined;
		}
		changed();
		pump();
	};

	/** Starts the pending call when the window is open; true when it started. */
	const pump = (): boolean => {
		if (!pending || inFlight || closed) return false;
		const wait = lastCallAt + BIT_THROTTLE_MS - options.now();
		if (wait > 0) {
			if (throttle === undefined) throttle = options.timers.set(() => { throttle = undefined; reload(); pump(); }, wait);
			return false;
		}
		pending = false;
		if (idle()) return false;
		if (capReached()) { changed(); return false; }
		const choice = resolveBitModel(settings.model, providers());
		if (!choice) {
			error = "No connected model for Bit";
			changed();
			return false;
		}
		void run(choice);
		return true;
	};

	armIdle();
	return {
		trigger(reason) {
			if (closed) return "closed";
			reload();
			if (!enabled(reason)) return "off";
			if (idle()) return "idle";
			if (capReached()) { changed(); return "cap"; }
			pending = true;
			return pump() ? "started" : "queued";
		},
		activity() {
			if (closed) return;
			const wasIdle = idle();
			lastActivity = options.now();
			armIdle();
			if (wasIdle) changed();
		},
		view(signals) {
			const pr = options.pr?.get() ?? null;
			// A stale PR state is read again in the background; its answer publishes again.
			if (options.pr && !closed && !idle()) void options.pr.refresh().then((next) => { if (next !== pr) changed(); }, () => undefined);
			const prFailing = pr?.state === "failing";
			const state = bitState({ waiting: signals.waiting || pr?.reviewState === "CHANGES_REQUESTED", failed: signals.failed || prFailing, working: signals.working, idle: idle() });
			const prError = prFailing ? `CI failing${pr!.failedChecks.length > 0 ? `: ${pr!.failedChecks.slice(0, 3).join(", ")}` : ""}` : null;
			const failure = signals.failed ? signals.error : prError;
			return {
				state,
				summary,
				updatedAt,
				model,
				latencyMs,
				costUsd,
				error: (state === "failed" && failure) || error,
				capReached: capReached(),
				spentTodayUsd: spent(),
				settings: { ...settings },
				providers: providers(),
				behavior: { prompt: behavior, defaultPrompt: BIT_BEHAVIOR_PROMPT, maxLength: BIT_PROMPT_MAX_CHARS },
			};
		},
		saveSettings(next) {
			writeBitSummarySettings(next, store);
			settings = normalizeBitSummarySettings(next);
			changed();
		},
		savePrompt(next) {
			behavior = writeBitSummaryPrompt(next, store);
			changed();
		},
		close() {
			if (closed) return;
			closed = true;
			pending = false;
			for (const handle of [idleTimer, throttle]) if (handle !== undefined) options.timers.clear(handle);
			idleTimer = undefined;
			throttle = undefined;
			inFlight?.abort();
		},
	};
}

/** The out-of-band call through pi's registry (its own auth), as the auto-permission classifier makes it. */
export function bitRegistryCall(registry: () => Pick<ModelRegistry, "getAvailable" | "streamSimple">, now: () => number = Date.now): BitModelCall {
	return async (choice, context, signal) => {
		const target = registry();
		const model = target.getAvailable().find((entry) => entry.provider === choice.provider && entry.id === choice.model);
		if (!model) throw new Error(`${choice.id} is no longer connected`);
		const request: Context = { systemPrompt: context.systemPrompt, messages: [{ role: "user", content: context.prompt, timestamp: now() }] };
		const message: AssistantMessage = await target.streamSimple(model, request, { maxTokens: BIT_MAX_TOKENS, reasoning: context.reasoning ?? "minimal", maxRetries: 0, signal }).result();
		if (message.stopReason === "error" || message.stopReason === "aborted") throw new Error(message.errorMessage || message.stopReason);
		const text = message.content.filter((part) => part.type === "text").map((part) => (part as { text: string }).text).join("");
		if (text.trim().length === 0 && message.stopReason === "length") {
			throw new Error("The model hit maxTokens before emitting text");
		}
		const cost = message.usage?.cost?.total;
		return { text, costUsd: typeof cost === "number" && Number.isFinite(cost) ? cost : 0 };
	};
}

// ---- The extension ----

export interface GentleBitOptions {
	env?: NodeJS.ProcessEnv;
	now?: () => number;
	timers?: BitTimers;
	configHome?: string;
	call?: BitModelCall;
	run?: BitCommandRunner;
}

interface Live {
	ctx: ExtensionContext;
	engine: BitEngine;
	todo: TodoState;
	lastReply: string | undefined;
	working: boolean;
	/** Open ask_user_* calls, by tool call id. */
	questions: Set<string>;
	uiPrompt: boolean;
	command: { failed: boolean; error: string | null };
	bashCommands: Map<string, string>;
	publishTimer: unknown;
	publishedAt: number;
	published: string | undefined;
	closed: boolean;
}

/** An assistant message's visible text (never its thinking). */
const replyText = (message: unknown): string => {
	const content = record(message).content;
	if (typeof content === "string") return content;
	return Array.isArray(content) ? content.map((part) => (record(part).type === "text" && typeof record(part).text === "string" ? record(part).text as string : "")).join("") : "";
};

/** `{"op":"settings",…}` as settings, or undefined when any field is invalid. */
function settingsFrom(event: Json): BitSummarySettings | undefined {
	const settings: Record<string, unknown> = { model: event.model, dailyCapUsd: event.dailyCapUsd, refresh: event.refresh };
	if (Object.hasOwn(event, "reasoning")) settings.reasoning = event.reasoning;
	return isBitSummarySettings(settings) ? normalizeBitSummarySettings(settings) : undefined;
}

export function createGentleBitExtension(options: GentleBitOptions = {}) {
	return (pi: ExtensionAPI): void => {
		const env = options.env ?? process.env;
		// Subagent children are not sessions the app shows.
		if (env.GENTLE_PI_AGENTS_CHILD === "1") return;
		const now = options.now ?? Date.now;
		const timers = options.timers ?? realTimers;
		let live: Live | undefined;

		const busy = (session: Live): boolean => {
			try { return session.working || session.ctx.isIdle?.() === false; } catch { return session.working; }
		};
		const flush = (session: Live) => {
			session.publishTimer = undefined;
			if (session.closed || live !== session) return;
			try {
				const view = session.engine.view({
					waiting: session.questions.size > 0 || session.uiPrompt,
					failed: session.command.failed,
					working: busy(session),
					error: session.command.error,
				});
				const line = JSON.stringify(view);
				if (line === session.published) return;
				session.publishedAt = now();
				session.ctx.ui.setWidget(BIT_STATE_WIDGET, [line]);
				session.published = line;
			} catch { /* never throw into the host */ }
		};
		const schedule = (session: Live | undefined = live) => {
			if (!session || session.closed || session.publishTimer !== undefined) return;
			const wait = Math.max(0, session.publishedAt + BIT_PUBLISH_MS - now());
			try { session.publishTimer = timers.set(() => flush(session), wait); } catch { /* no timers, no publish */ }
		};

		const close = () => {
			const session = live;
			live = undefined;
			if (!session) return;
			session.closed = true;
			if (session.publishTimer !== undefined) { try { timers.clear(session.publishTimer); } catch { /* gone */ } }
			try { session.engine.close(); } catch { /* never break shutdown */ }
		};

		const open = (ctx: ExtensionContext) => {
			let todo: TodoState;
			try { todo = replayTodo(ctx.sessionManager.getBranch()); } catch { todo = replayTodo([]); }
			const session = {
				ctx, todo, lastReply: undefined, working: ctx.isIdle?.() === false,
				questions: new Set<string>(), uiPrompt: false, command: { failed: false, error: null },
				bashCommands: new Map<string, string>(), publishTimer: undefined, publishedAt: -Infinity, published: undefined, closed: false,
			} as Omit<Live, "engine"> as Live;
			session.engine = createBitSummaryEngine({
				now,
				timers,
				configHome: options.configHome ?? gentlePiConfigHome(env),
				models: () => session.ctx.modelRegistry.getAvailable(),
				providerName: (provider) => session.ctx.modelRegistry.getProviderDisplayName?.(provider),
				call: options.call ?? bitRegistryCall(() => session.ctx.modelRegistry, now),
				input: () => ({ todo: session.todo, lastReply: session.lastReply }),
				pr: createBitPrCache({ cwd: ctx.cwd, run: options.run ?? bitCommandRunner, now }),
				busy: () => busy(session),
				onChange: () => schedule(session),
			});
			live = session;
			schedule(session);
		};

		/** The live session for this event, with its newest context. */
		const own = (ctx: ExtensionContext): Live | undefined => {
			if (!live || live.closed) return undefined;
			live.ctx = ctx;
			return live;
		};
		const commandEnded = (session: Live, failed: boolean, label: string | undefined) => {
			session.command = { failed, error: failed ? `Command failed${label ? `: ${clip(label.split("\n", 1)[0]!, 120)}` : ""}` : null };
			session.engine.activity();
			session.engine.trigger("command");
		};

		pi.on("session_start", (_event, ctx) => {
			close();
			if (!ctx.hasUI) return;
			try { open(ctx); } catch { close(); }
		});
		pi.on("session_shutdown", () => close());
		pi.on("session_tree", (_event, ctx) => {
			const session = own(ctx);
			if (!session) return;
			try { session.todo = replayTodo(ctx.sessionManager.getBranch()); } catch { /* keep */ }
			schedule(session);
		});
		pi.on("agent_start", (_event, ctx) => {
			const session = own(ctx);
			if (!session) return;
			session.working = true;
			session.engine.activity();
			schedule(session);
		});
		pi.on("agent_settled", (_event, ctx) => {
			const session = own(ctx);
			if (!session) return;
			if (ctx.isIdle?.() !== false) session.working = false;
			schedule(session);
		});
		pi.on("message_end", (event, ctx) => {
			const session = own(ctx);
			if (!session) return;
			const message = record(event).message;
			if (record(message).role === "assistant") {
				const text = replyText(message).trim();
				if (text) session.lastReply = text.slice(-BIT_REPLY_TEXT);
			}
			session.engine.activity();
			schedule(session);
		});
		pi.on("tool_execution_start", (event, ctx) => {
			const session = own(ctx);
			if (!session) return;
			session.engine.activity();
			const command = record(event.args).command;
			if (event.toolName === "bash" && typeof command === "string") {
				session.bashCommands.set(event.toolCallId, command);
				if (session.bashCommands.size > BIT_COMMANDS) session.bashCommands.delete(session.bashCommands.keys().next().value!);
			}
			if (!event.parentToolCallId && QUESTION_TOOLS.includes(event.toolName)) session.questions.add(event.toolCallId);
			schedule(session);
		});
		pi.on("tool_execution_end", (event, ctx) => {
			const session = own(ctx);
			if (!session) return;
			session.questions.delete(event.toolCallId);
			session.engine.activity();
			if (event.toolName === TODO_TOOL_NAME && !event.isError) {
				const details = record(record(event.result).details);
				const state = details[TODO_DETAILS_KEY] as TodoState | undefined;
				if (state && Array.isArray(state.tasks) && !details.error) {
					const before = JSON.stringify(session.todo.tasks);
					session.todo = { tasks: state.tasks, nextId: state.nextId, updatedTurn: state.updatedTurn ?? null };
					if (JSON.stringify(state.tasks) !== before) session.engine.trigger("todos");
				}
			}
			if (event.toolName === "bash") {
				const command = session.bashCommands.get(event.toolCallId);
				session.bashCommands.delete(event.toolCallId);
				commandEnded(session, event.isError === true, command);
			}
			schedule(session);
		});
		pi.on("ui_prompt_start", (_event, ctx) => {
			const session = own(ctx);
			if (!session) return;
			session.engine.activity();
			session.uiPrompt = true;
			schedule(session);
		});
		pi.on("ui_prompt_end", (_event, ctx) => {
			const session = own(ctx);
			if (!session) return;
			session.uiPrompt = false;
			schedule(session);
		});

		// `/gentle-bit:event {json}` from the app: Pi runs it as a command (never a
		// prompt) and reports it handled. A payload it cannot use is dropped quietly.
		pi.registerCommand(BIT_EVENT_COMMAND, {
			description: "BBC Shell app: Bit's refresh, settings and behavior prompt (sent by the app)",
			handler: async (args, ctx) => {
				const session = own(ctx);
				if (!session) return;
				let event: Json | undefined;
				try { event = object(JSON.parse(args.trim())); } catch { return; }
				if (!event) return;
				try {
					if (event.op === "refresh") session.engine.trigger("manual");
					else if (event.op === "settings") {
						const settings = settingsFrom(event);
						if (settings) session.engine.saveSettings(settings);
					} else if (event.op === "prompt" && typeof event.prompt === "string") session.engine.savePrompt(event.prompt);
				} catch { /* an unwritable store or an oversized prompt keeps the last */ }
				schedule(session);
			},
		});
	};
}

export default createGentleBitExtension();
