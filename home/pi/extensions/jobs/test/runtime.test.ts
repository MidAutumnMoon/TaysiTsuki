import { describe, it } from "node:test";
import assert from "node:assert/strict";
import { existsSync, mkdtempSync, rmSync, utimesSync, writeFileSync } from "node:fs";
import { tmpdir } from "node:os";
import { join } from "node:path";
import { JobRuntime, MAX_RECENT_JOBS, readLogTail, type Job } from "../runtime.ts";

const MS_PER_SECOND = 1_000;
const TWO_DAYS_MS = 48 * 60 * 60 * MS_PER_SECOND;

const sleep = (durationMs: number) => new Promise((resolve) => setTimeout(resolve, durationMs));

function isAlive(pid: number): boolean {
    try {
        process.kill(pid, 0);
        return true;
    } catch (error) {
        return (error as NodeJS.ErrnoException).code === "EPERM";
    }
}

function withTempDir(callback: (directory: string) => void | Promise<void>): Promise<void> {
    const directory = mkdtempSync(join(tmpdir(), "jobs-runtime-test-"));
    return Promise.resolve()
        .then(() => callback(directory))
        .finally(() => rmSync(directory, { recursive: true, force: true }));
}

function makeRuntime(
    directory: string,
    options?: { coalesceMs?: number; graceMs?: number; maxConcurrent?: number }
) {
    const batches: (readonly Job[])[] = [];
    const runtime = new JobRuntime({
        logDir: directory,
        coalesceMs: options?.coalesceMs ?? 150,
        graceMs: options?.graceMs,
        maxConcurrent: options?.maxConcurrent,
        onExitBatch: (jobs) => batches.push(jobs.map((job) => ({ ...job }))),
    });
    return { runtime, batches };
}

void describe("readLogTail", () => {
    void it("aligns byte-truncated UTF-8 logs on code point and newline boundaries, and enforces maxLines", async () => {
        await withTempDir((directory) => {
            const utf8Log = join(directory, "utf8.log");
            writeFileSync(
                utf8Log,
                [
                    "line-0 你好世界 🚀🚀🚀",
                    "line-1 こんにちは 🌟",
                    "line-2 last-clean-line",
                    "",
                ].join("\n")
            );
            const tailBytes =
                Buffer.byteLength("こんにちは 🌟\nline-2 last-clean-line\n", "utf-8") - 1;
            const byteResult = readLogTail(utf8Log, { maxBytes: tailBytes });
            assert.equal(byteResult.truncated, true);
            assert.equal(byteResult.truncatedBy, "bytes");
            assert.equal(byteResult.totalLines, undefined);
            assert.ok(!byteResult.text.includes("\uFFFD"));
            assert.equal(byteResult.text, "line-2 last-clean-line\n");

            const linesLog = join(directory, "lines.log");
            writeFileSync(linesLog, "l1\nl2\nl3\nl4\nl5\n");
            const lineResult = readLogTail(linesLog, { maxBytes: 1024, maxLines: 2 });
            assert.equal(lineResult.truncated, true);
            assert.equal(lineResult.truncatedBy, "lines");
            assert.equal(lineResult.totalLines, 5);
            assert.equal(lineResult.outputLines, 2);
            assert.equal(lineResult.text, "l4\nl5\n");
        });
    });
});

void describe("JobRuntime", () => {
    void it("sweepStaleLogs deletes only .log files older than 24h", async () => {
        await withTempDir((directory) => {
            const { runtime } = makeRuntime(directory);
            const nowMs = Date.now();
            const oldLog = join(directory, "old.log");
            const freshLog = join(directory, "fresh.log");
            const other = join(directory, "keep.txt");
            writeFileSync(oldLog, "old");
            writeFileSync(freshLog, "fresh");
            writeFileSync(other, "other");

            const twoDaysAgoSeconds = (nowMs - TWO_DAYS_MS) / MS_PER_SECOND;
            utimesSync(oldLog, twoDaysAgoSeconds, twoDaysAgoSeconds);
            utimesSync(other, twoDaysAgoSeconds, twoDaysAgoSeconds);

            assert.equal(runtime.sweepStaleLogs(nowMs), 1);
            assert.equal(existsSync(oldLog), false);
            assert.equal(existsSync(freshLog), true);
            assert.equal(existsSync(other), true);
        });
    });

    void it("does not advance jN job IDs for foreground commands", async () => {
        await withTempDir(async (directory) => {
            const { runtime } = makeRuntime(directory, { coalesceMs: 0 });
            for (let index = 0; index < 3; index++) {
                const outcome = await runtime.runForeground({
                    toolCallId: `fg-${index}`,
                    command: `echo fg-${index}`,
                    cwd: directory,
                    timeoutMs: 5_000,
                    nonInteractive: false,
                    maxBytes: 1024,
                    maxLines: 50,
                });
                assert.equal(outcome.kind, "completed");
            }

            const job = runtime.startBackground({ command: "echo bg-1", cwd: directory });
            assert.equal(job.id, "j1");
            assert.equal(job.logPath, `${directory}/${runtime.runTag}-j1.log`);
            await sleep(200);
        });
    });

    void it("coalesces simultaneous exits into one batch", async () => {
        await withTempDir(async (directory) => {
            const { runtime, batches } = makeRuntime(directory, { coalesceMs: 150 });
            const firstJob = runtime.startBackground({ command: "echo one", cwd: directory });
            const secondJob = runtime.startBackground({
                command: "echo two; exit 2",
                cwd: directory,
            });

            await sleep(400);

            assert.equal(batches.length, 1);
            assert.equal(batches[0].length, 2);
            assert.deepEqual(
                batches[0].map((job) => job.id).sort(),
                [firstJob.id, secondJob.id].sort()
            );
            assert.equal(runtime.running.length, 0);
            assert.equal(runtime.counts.completed, 1);
            assert.equal(runtime.counts.failed, 1);
        });
    });

    void it("stop() archives silently and escalates trapped SIGTERM to SIGKILL", async () => {
        await withTempDir(async (directory) => {
            const { runtime, batches } = makeRuntime(directory, { coalesceMs: 0, graceMs: 300 });
            const job = runtime.startBackground({
                command: "trap '' TERM; while true; do sleep 0.2; done",
                cwd: directory,
            });
            assert.ok(isAlive(job.pid));
            await sleep(200);

            const startedAtMs = Date.now();
            const stopResult = await runtime.stop(job.id);
            const elapsedMs = Date.now() - startedAtMs;

            assert.ok(elapsedMs >= 250, `waited grace window (${elapsedMs}ms)`);
            assert.equal(stopResult.alreadyTerminal, false);
            assert.equal(stopResult.job.status, "killed");
            assert.equal(runtime.running.length, 0);
            assert.equal(runtime.counts.killed, 1);

            await sleep(150);
            assert.equal(batches.length, 0);
            assert.ok(!isAlive(job.pid));

            const repeatedStop = await runtime.stop(job.id);
            assert.equal(repeatedStop.alreadyTerminal, true);
        });
    });

    void it("enforces concurrency cap and bounds recent ring to MAX_RECENT_JOBS", async () => {
        await withTempDir(async (directory) => {
            const { runtime } = makeRuntime(directory, { maxConcurrent: 2, coalesceMs: 0 });
            runtime.startBackground({ command: "sleep 30", cwd: directory });
            runtime.startBackground({ command: "sleep 30", cwd: directory });
            assert.throws(
                () => runtime.startBackground({ command: "echo overflow", cwd: directory }),
                /Max concurrent/
            );
            await runtime.shutdown();

            const { runtime: ringRuntime } = makeRuntime(directory, {
                maxConcurrent: MAX_RECENT_JOBS + 10,
                coalesceMs: 0,
            });
            for (let index = 0; index < MAX_RECENT_JOBS + 5; index++) {
                ringRuntime.startBackground({ command: "true", cwd: directory });
            }
            await sleep(400);
            assert.equal(ringRuntime.recent.length, MAX_RECENT_JOBS);
            assert.equal(ringRuntime.counts.completed, MAX_RECENT_JOBS + 5);
            assert.equal(
                ringRuntime.recent.some((job) => job.id === "j1"),
                false
            );
            assert.equal(
                ringRuntime.recent.some((job) => job.id === `j${MAX_RECENT_JOBS + 5}`),
                true
            );
        });
    });

    void it("shutdown() cancels pending coalesce timer and kills running jobs silently", async () => {
        await withTempDir(async (directory) => {
            const { runtime, batches } = makeRuntime(directory, { coalesceMs: 500 });
            const done = runtime.startBackground({ command: "echo finished", cwd: directory });
            const live = runtime.startBackground({
                command: "while true; do sleep 0.2; done",
                cwd: directory,
            });

            await sleep(150);
            assert.equal(batches.length, 0);
            assert.ok(isAlive(live.pid));

            await runtime.shutdown();
            await sleep(600);

            assert.equal(batches.length, 0);
            assert.equal(runtime.running.length, 0);
            assert.ok(!isAlive(live.pid));
            assert.equal(runtime.recent.find((job) => job.id === done.id)?.status, "completed");
            assert.equal(runtime.recent.find((job) => job.id === live.id)?.status, "killed");
        });
    });
});
