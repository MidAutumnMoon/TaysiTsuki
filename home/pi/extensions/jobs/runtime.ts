/**
 * Node-only process & job runtime for pi's `jobs` extension.
 *
 * Owns fd-direct spawning, detached process-group termination, bounded
 * UTF-8/line-aligned log tailing, foreground/background execution, output-cap
 * watching, recent-terminal ring, and coalesced exit batches. Zero Pi imports.
 */

import { spawn, type ChildProcess } from "node:child_process";
import { randomBytes } from "node:crypto";
import {
    appendFileSync,
    closeSync,
    fstatSync,
    mkdirSync,
    openSync,
    readdirSync,
    readSync,
    renameSync,
    statSync,
    unlinkSync,
} from "node:fs";
import { dirname } from "node:path";
import { stripVTControlCharacters } from "node:util";

const BYTES_PER_KIB = 1024;
const BYTES_PER_MIB = 1024 * 1024;
const DEFAULT_LOG_DIRECTORY = "/tmp/pi-jobs";
const MAX_CONCURRENT_JOBS = 16;
export const MAX_RECENT_JOBS = 20;
const MAX_LOG_MIB = 64;
const MAX_LOG_BYTES = MAX_LOG_MIB * BYTES_PER_MIB;
const OUTPUT_WATCH_INTERVAL_MS = 2_000;
const STALE_LOG_MAX_AGE_MS = 24 * 60 * 60 * 1_000;
const NOTIFICATION_COALESCE_MS = 150;
const SIGTERM_GRACE_MS = 5_000;
const STREAM_POLL_INTERVAL_MS = 1_000;
const STREAM_TAIL_BYTES = 4 * BYTES_PER_KIB;
const AUTO_BACKGROUND_PREVIEW_BYTES = BYTES_PER_KIB;
const LAST_LINE_SCAN_BYTES = 2 * BYTES_PER_KIB;
const RUN_TAG_BYTE_LENGTH = 2;
const UTF8_CONTINUATION_MASK = 0xc0;
const UTF8_CONTINUATION_PREFIX = 0x80;
const CONTROL_CHAR_PATTERN = /[\u0000-\u0008\u000b\u000c\u000e-\u001f\u007f]/g;

export interface SpawnExit {
    code: number | null;
    signal: NodeJS.Signals | null;
}

export type JobStatus = "running" | "completed" | "failed" | "killed";
export type TerminalStatus = Exclude<JobStatus, "running">;
export type PauseReason = "timeout" | "steer";

export interface Job {
    id: string;
    command: string;
    pid: number;
    startedAtMs: number;
    status: JobStatus;
    exitCode?: number;
    logPath: string;
    stopReason?: "output_limit";
}

export type TerminalJob = Job & { status: TerminalStatus };

export interface TailRead {
    text: string;
    truncated: boolean;
    totalBytes: number;
    outputLines: number;
    /** Present only when offset === 0 so tail reads stay O(maxBytes). */
    totalLines?: number;
    truncatedBy: "bytes" | "lines" | null;
}

export type ForegroundOutcome =
    | { kind: "completed"; exit: SpawnExit; aborted: boolean; tail: TailRead; logPath: string }
    | { kind: "backgrounded"; reason: PauseReason; job: Job; preview: string };

export interface JobRuntimeOptions {
    logDir?: string;
    coalesceMs?: number;
    graceMs?: number;
    maxConcurrent?: number;
    onExitBatch: (jobs: readonly TerminalJob[]) => void;
    onStateChange?: () => void;
}

interface ActiveJob {
    job: Job;
    exit: Promise<SpawnExit>;
    stopWatcher: () => void;
}

function signalTree(pid: number, signal: NodeJS.Signals): boolean {
    if (pid <= 0) return false;
    try {
        process.kill(-pid, signal);
        return true;
    } catch {
        try {
            process.kill(pid, signal);
            return true;
        } catch {
            return false;
        }
    }
}

async function killWithGrace(
    pid: number,
    exit: Promise<SpawnExit>,
    graceMs: number
): Promise<void> {
    if (!signalTree(pid, "SIGTERM")) return;
    const expired = new Promise<false>((resolve) => {
        const timer = setTimeout(() => resolve(false), graceMs);
        timer.unref();
    });
    const exited = await Promise.race([exit.then(() => true), expired]);
    if (!exited) signalTree(pid, "SIGKILL");
}

function spawnToLog(
    command: string,
    cwd: string,
    logPath: string
): { pid: number; exit: Promise<SpawnExit>; childProcess: ChildProcess } {
    if (command.trim().length === 0) throw new Error("Command is empty.");
    try {
        statSync(cwd);
    } catch {
        throw new Error(`Working directory does not exist: ${cwd}`);
    }

    mkdirSync(dirname(logPath), { recursive: true });
    const logDescriptor = openSync(logPath, "w");
    let childProcess: ChildProcess;
    try {
        childProcess = spawn("bash", ["-c", command], {
            stdio: ["ignore", logDescriptor, logDescriptor],
            cwd,
            detached: true,
            env: { ...process.env },
        });
    } finally {
        closeSync(logDescriptor);
    }

    // Attach listeners before throwing so async spawn errors cannot crash pi.
    const exit = new Promise<SpawnExit>((resolve) => {
        // Use 'exit' (not 'close') so daemonized grandchildren holding logPath cannot hang it.
        childProcess.on("exit", (code, signal) => resolve({ code, signal }));
        childProcess.on("error", () => resolve({ code: 1, signal: null }));
    });
    if (!childProcess.pid) {
        try {
            unlinkSync(logPath);
        } catch {
            /* best-effort */
        }
        throw new Error("Failed to spawn process");
    }
    return { pid: childProcess.pid, exit, childProcess };
}

const EMPTY_TAIL: TailRead = {
    text: "",
    truncated: false,
    totalBytes: 0,
    outputLines: 0,
    totalLines: 0,
    truncatedBy: null,
};

/** O(maxBytes) tail read aligned on UTF-8 and newline boundaries. */
export function readLogTail(
    logPath: string,
    options: { maxBytes: number; maxLines?: number }
): TailRead {
    let fileDescriptor: number;
    try {
        fileDescriptor = openSync(logPath, "r");
    } catch {
        return EMPTY_TAIL;
    }
    try {
        const { size } = fstatSync(fileDescriptor);
        if (size === 0) return EMPTY_TAIL;

        const offset = Math.max(0, size - options.maxBytes);
        const buffer = Buffer.alloc(size - offset);
        readSync(fileDescriptor, buffer, 0, buffer.length, offset);

        let start = 0;
        if (offset > 0) {
            while (
                start < buffer.length &&
                (buffer[start] & UTF8_CONTINUATION_MASK) === UTF8_CONTINUATION_PREFIX
            ) {
                start++;
            }
        }

        let text = buffer.subarray(start).toString("utf-8");
        let truncatedBy: "bytes" | "lines" | null = offset > 0 ? "bytes" : null;
        if (offset > 0) {
            const newlineIndex = text.indexOf("\n");
            if (newlineIndex !== -1 && newlineIndex + 1 < text.length) {
                text = text.slice(newlineIndex + 1);
            }
        }

        text = stripVTControlCharacters(text).replace(CONTROL_CHAR_PATTERN, "");

        const hasTrailingNewline = text.endsWith("\n");
        const body = hasTrailingNewline ? text.slice(0, -1) : text;
        const lines = body.length === 0 ? [] : body.split("\n");
        const totalLines = offset === 0 ? lines.length : undefined;
        let outputLines = lines.length;

        if (
            options.maxLines !== undefined &&
            options.maxLines > 0 &&
            lines.length > options.maxLines
        ) {
            text = lines.slice(-options.maxLines).join("\n") + (hasTrailingNewline ? "\n" : "");
            outputLines = options.maxLines;
            truncatedBy ??= "lines";
        }

        return {
            text,
            truncated: truncatedBy !== null,
            totalBytes: size,
            outputLines,
            totalLines,
            truncatedBy,
        };
    } catch {
        return EMPTY_TAIL;
    } finally {
        closeSync(fileDescriptor);
    }
}

/** Last non-empty ANSI-stripped line with `\r` progress redraws collapsed. */
export function readLastLine(logPath: string, scanBytes = LAST_LINE_SCAN_BYTES): string {
    const lines = readLogTail(logPath, { maxBytes: scanBytes }).text.split(/[\r\n]+/);
    for (let index = lines.length - 1; index >= 0; index--) {
        const line = lines[index].replace(/\t/g, " ").trim();
        if (line.length > 0) return line;
    }
    return "";
}

function streamLog(logPath: string, onOutput: ((text: string) => void) | undefined): () => void {
    if (!onOutput) return () => {};
    let lastSize = 0;
    let lastContent = "";
    const timer = setInterval(() => {
        try {
            const { size } = statSync(logPath);
            if (size === lastSize) return;
            lastSize = size;
            const { text } = readLogTail(logPath, { maxBytes: STREAM_TAIL_BYTES });
            if (text && text !== lastContent) {
                lastContent = text;
                onOutput(text);
            }
        } catch {
            /* log not created yet — retry next tick */
        }
    }, STREAM_POLL_INTERVAL_MS);
    timer.unref();
    return () => clearInterval(timer);
}

export class JobRuntime {
    readonly runTag = randomBytes(RUN_TAG_BYTE_LENGTH).toString("hex");
    readonly recent: TerminalJob[] = [];
    readonly counts: Record<TerminalStatus, number> = { completed: 0, failed: 0, killed: 0 };

    private readonly options: {
        logDir: string;
        coalesceMs: number;
        graceMs: number;
        maxConcurrent: number;
        onExitBatch: (jobs: readonly TerminalJob[]) => void;
        onStateChange?: () => void;
    };
    private active = new Map<string, ActiveJob>();
    private foreground = new Map<string, (reason: PauseReason) => void>();
    private pendingNotify: TerminalJob[] = [];
    private coalesceTimer: NodeJS.Timeout | undefined;
    private nextJobNumber = 1;
    private nextForegroundNumber = 1;

    constructor(options: JobRuntimeOptions) {
        this.options = {
            logDir: options.logDir ?? DEFAULT_LOG_DIRECTORY,
            coalesceMs: options.coalesceMs ?? NOTIFICATION_COALESCE_MS,
            graceMs: options.graceMs ?? SIGTERM_GRACE_MS,
            maxConcurrent: options.maxConcurrent ?? MAX_CONCURRENT_JOBS,
            onExitBatch: options.onExitBatch,
            onStateChange: options.onStateChange,
        };
    }

    get running(): Job[] {
        return Array.from(this.active.values(), (entry) => entry.job);
    }

    private allocateJobSlot(): { id: string; logPath: string } {
        const id = `j${this.nextJobNumber++}`;
        return { id, logPath: `${this.options.logDir}/${this.runTag}-${id}.log` };
    }

    startBackground(args: { command: string; cwd: string }): Job {
        if (this.active.size >= this.options.maxConcurrent) {
            throw new Error(
                `Max concurrent background jobs (${this.options.maxConcurrent}) reached. ` +
                    `Stop or wait for existing jobs before starting new ones.`
            );
        }
        const { id, logPath } = this.allocateJobSlot();
        const spawned = spawnToLog(args.command, args.cwd, logPath);
        spawned.childProcess.unref();
        return this.track(id, args.command, spawned.pid, logPath, spawned.exit);
    }

    async runForeground(args: {
        toolCallId: string;
        command: string;
        cwd: string;
        timeoutMs: number;
        nonInteractive: boolean;
        maxBytes: number;
        maxLines: number;
        signal?: AbortSignal;
        onOutput?: (text: string) => void;
    }): Promise<ForegroundOutcome> {
        if (args.signal?.aborted) {
            return {
                kind: "completed",
                exit: { code: null, signal: null },
                aborted: true,
                tail: EMPTY_TAIL,
                logPath: "",
            };
        }
        const foregroundLogPath = `${this.options.logDir}/${this.runTag}-fg${this.nextForegroundNumber++}.log`;
        const spawned = spawnToLog(args.command, args.cwd, foregroundLogPath);

        let isPaused = false;
        let isAborted = false;
        let keepLog = false;
        let resolvePause!: (reason: PauseReason) => void;
        const pausePromise = new Promise<PauseReason>((resolve) => {
            resolvePause = resolve;
        });
        const requestPause = (reason: PauseReason) => {
            if (isPaused) return;
            isPaused = true;
            resolvePause(reason);
        };

        // Kill only on a genuine cancel (abort without pause requested, e.g. Esc).
        const onAbort = () => {
            if (!isPaused) {
                isAborted = true;
                signalTree(spawned.pid, "SIGTERM");
            }
        };
        args.signal?.addEventListener("abort", onAbort, { once: true });

        this.foreground.set(args.toolCallId, requestPause);
        const timeoutTimer = setTimeout(() => {
            if (!args.nonInteractive && this.foreground.has(args.toolCallId)) {
                requestPause("timeout");
            }
        }, args.timeoutMs);
        timeoutTimer.unref();
        const stopStream = streamLog(foregroundLogPath, args.onOutput);

        try {
            const race = await Promise.race<
                | { kind: "completed"; exit: SpawnExit }
                | { kind: "backgrounded"; reason: PauseReason }
            >([
                spawned.exit.then((exit) => ({ kind: "completed" as const, exit })),
                pausePromise.then((reason) => ({ kind: "backgrounded" as const, reason })),
            ]);

            if (race.kind === "backgrounded") {
                keepLog = true;
                this.foreground.delete(args.toolCallId);
                spawned.childProcess.unref();
                const { id, logPath: backgroundLogPath } = this.allocateJobSlot();
                let logPath = foregroundLogPath;
                try {
                    renameSync(foregroundLogPath, backgroundLogPath);
                    logPath = backgroundLogPath;
                } catch {
                    /* keep foregroundLogPath if rename fails */
                }
                const job = this.track(id, args.command, spawned.pid, logPath, spawned.exit);
                const preview = readLogTail(logPath, {
                    maxBytes: AUTO_BACKGROUND_PREVIEW_BYTES,
                }).text.trim();
                return { kind: "backgrounded", reason: race.reason, job, preview };
            }

            const tail = readLogTail(foregroundLogPath, {
                maxBytes: args.maxBytes,
                maxLines: args.maxLines,
            });
            keepLog = tail.truncated;
            return {
                kind: "completed",
                exit: race.exit,
                aborted: isAborted,
                tail,
                logPath: foregroundLogPath,
            };
        } finally {
            stopStream();
            clearTimeout(timeoutTimer);
            args.signal?.removeEventListener("abort", onAbort);
            this.foreground.delete(args.toolCallId);
            if (!keepLog) {
                try {
                    unlinkSync(foregroundLogPath);
                } catch {
                    /* best-effort */
                }
            }
        }
    }

    backgroundForeground(): void {
        if (this.foreground.size === 0) return;
        for (const pause of this.foreground.values()) pause("steer");
        this.foreground.clear();
    }

    async stop(id: string): Promise<{ job: Job; alreadyTerminal: boolean }> {
        const entry = this.active.get(id);
        if (!entry) {
            const recentJob = this.recent.find((job) => job.id === id);
            if (!recentJob) {
                throw new Error(`Unknown job: ${id}`);
            }
            return { job: recentJob, alreadyTerminal: true };
        }
        const kill = this.killSilently(entry);
        this.options.onStateChange?.();
        await kill;
        return { job: entry.job, alreadyTerminal: false };
    }

    async shutdown(): Promise<void> {
        if (this.coalesceTimer) {
            clearTimeout(this.coalesceTimer);
            this.coalesceTimer = undefined;
        }
        this.pendingNotify = [];
        const kills = Array.from(this.active.values(), (entry) => this.killSilently(entry));
        this.options.onStateChange?.();
        await Promise.all(kills);
    }

    sweepStaleLogs(nowMs = Date.now()): number {
        let removed = 0;
        let names: string[];
        try {
            names = readdirSync(this.options.logDir);
        } catch {
            return 0;
        }
        for (const name of names) {
            if (!name.endsWith(".log")) continue;
            const path = `${this.options.logDir}/${name}`;
            try {
                if (nowMs - statSync(path).mtimeMs > STALE_LOG_MAX_AGE_MS) {
                    unlinkSync(path);
                    removed++;
                }
            } catch {
                /* raced with another process — skip */
            }
        }
        return removed;
    }

    private track(
        id: string,
        command: string,
        pid: number,
        logPath: string,
        exit: Promise<SpawnExit>
    ): Job {
        const job: Job = {
            id,
            command,
            pid,
            startedAtMs: Date.now(),
            status: "running",
            logPath,
        };
        const timer = setInterval(() => {
            let size: number;
            try {
                size = statSync(logPath).size;
            } catch {
                return;
            }
            if (size <= MAX_LOG_BYTES) return;
            clearInterval(timer);
            try {
                appendFileSync(
                    logPath,
                    `\n[jobs] output exceeded the ${MAX_LOG_MIB} MiB limit — job killed\n`
                );
            } catch {
                /* best-effort — kill still happens */
            }
            job.stopReason = "output_limit";
            // Leave job in `active` so handleExit archives it and notifies.
            void killWithGrace(pid, exit, this.options.graceMs);
        }, OUTPUT_WATCH_INTERVAL_MS);
        timer.unref();

        this.active.set(id, { job, exit, stopWatcher: () => clearInterval(timer) });
        void exit.then((exitResult) => this.handleExit(job, exitResult));
        this.options.onStateChange?.();
        return job;
    }

    private killSilently(entry: ActiveJob): Promise<void> {
        // Archive BEFORE killing so handleExit skips notification.
        this.archive(entry.job, "killed");
        return killWithGrace(entry.job.pid, entry.exit, this.options.graceMs);
    }

    private archive(job: Job, status: TerminalStatus, exitCode?: number): TerminalJob {
        this.active.get(job.id)?.stopWatcher();
        this.active.delete(job.id);
        job.status = status;
        job.exitCode = exitCode;
        const archived = job as TerminalJob;
        this.counts[status]++;
        this.recent.push(archived);
        if (this.recent.length > MAX_RECENT_JOBS) this.recent.shift();
        return archived;
    }

    private handleExit(job: Job, exitResult: SpawnExit): void {
        // Already archived by stop() or shutdown() — suppress notification.
        if (!this.active.has(job.id)) return;
        const status: TerminalStatus = exitResult.signal
            ? "killed"
            : exitResult.code === 0
              ? "completed"
              : "failed";
        const archived = this.archive(job, status, exitResult.code ?? undefined);
        this.pendingNotify.push(archived);
        this.options.onStateChange?.();

        if (this.options.coalesceMs <= 0) {
            this.flushNotifications();
        } else if (!this.coalesceTimer) {
            this.coalesceTimer = setTimeout(
                () => this.flushNotifications(),
                this.options.coalesceMs
            );
            this.coalesceTimer.unref();
        }
    }

    private flushNotifications(): void {
        if (this.coalesceTimer) {
            clearTimeout(this.coalesceTimer);
            this.coalesceTimer = undefined;
        }
        if (this.pendingNotify.length === 0) return;
        const batch = this.pendingNotify;
        this.pendingNotify = [];
        try {
            this.options.onExitBatch(batch);
        } catch (error) {
            console.error("[jobs] notification failed:", error);
        }
    }
}
