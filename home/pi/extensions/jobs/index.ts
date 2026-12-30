/**
 * jobs — background bash execution adapter for pi.
 *
 * Registers `bash` (override) and `jobs`, `/jobs`, the status pill, the
 * `job-notification` renderer, steer auto-backgrounding, and session hooks.
 */

import { StringEnum } from "@earendil-works/pi-ai";
import type {
    BashToolDetails,
    ExtensionAPI,
    ExtensionContext,
} from "@earendil-works/pi-coding-agent";
import {
    createBashToolDefinition,
    DEFAULT_MAX_BYTES,
    DEFAULT_MAX_LINES,
    formatSize,
} from "@earendil-works/pi-coding-agent";
import { truncateToWidth } from "@earendil-works/pi-tui";
import { Type, type Static } from "typebox";
import {
    JobRuntime,
    readLastLine,
    readLogTail,
    type ForegroundOutcome,
    type TerminalJob,
    type TerminalStatus,
} from "./runtime.ts";

const MS_PER_SECOND = 1_000;
const SECONDS_PER_MINUTE = 60;
const BYTES_PER_KIB = 1024;
const DEFAULT_TIMEOUT_SECONDS = 120;
const SUCCESS_NOTIFICATION_MAX_BYTES = 2 * BYTES_PER_KIB;
const FAILURE_NOTIFICATION_MAX_BYTES = 6 * BYTES_PER_KIB;
const SUCCESS_NOTIFICATION_MAX_LINES = 40;
const FAILURE_NOTIFICATION_MAX_LINES = 120;
const MAX_SUMMARY_COMMAND_CHARS = 80;
const MAX_LISTED_RECENT_JOBS = 10;
const MAX_LIST_COMMAND_CHARS = 60;
const MAX_LIST_PROGRESS_CHARS = 60;
const STATUS_KEY = "jobs";
const NOTIFICATION_TYPE = "job-notification";
const DELIVER_STEER = { deliverAs: "steer", triggerTurn: true } as const;
const WAIT_REMINDER = "Notified on exit; end turn to wait.";

const bashParametersSchema = Type.Object({
    command: Type.String(),
    timeout: Type.Optional(
        Type.Number({
            description: `Seconds before auto-backgrounding (default: ${DEFAULT_TIMEOUT_SECONDS})`,
        })
    ),
    run_in_background: Type.Optional(Type.Boolean()),
});

const jobsParametersSchema = Type.Object({
    action: StringEnum(["list", "stop"] as const),
    id: Type.Optional(Type.String({ description: "Required for stop" })),
});

// --- Formatters ---

const textResult = <T = undefined>(text: string, details: T) => ({
    content: [{ type: "text" as const, text }],
    details,
});

const joinLines = (...lines: (string | false | undefined)[]) =>
    lines.filter((line): line is string => typeof line === "string").join("\n");

const oneLine = (text: string) => text.replace(/\s+/g, " ").trim();

const truncateText = (text: string, maxChars: number) =>
    text.length > maxChars ? `${text.slice(0, maxChars)}…` : text;

function formatDuration(durationMs: number): string {
    const totalSeconds = Math.max(0, Math.floor(durationMs / MS_PER_SECOND));
    const minutes = Math.floor(totalSeconds / SECONDS_PER_MINUTE);
    return minutes > 0 ? `${minutes}m${totalSeconds % SECONDS_PER_MINUTE}s` : `${totalSeconds}s`;
}

function formatNotification(job: TerminalJob): string {
    const succeeded = job.status === "completed";
    const tail = readLogTail(job.logPath, {
        maxBytes: succeeded ? SUCCESS_NOTIFICATION_MAX_BYTES : FAILURE_NOTIFICATION_MAX_BYTES,
        maxLines: succeeded ? SUCCESS_NOTIFICATION_MAX_LINES : FAILURE_NOTIFICATION_MAX_LINES,
    });
    const attributes = [
        `id="${job.id}"`,
        `status="${job.status}"`,
        job.exitCode !== undefined && `exit="${job.exitCode}"`,
        job.stopReason && `reason="${job.stopReason}"`,
        `log="${job.logPath}"`,
        tail.truncated && `tail_of="${formatSize(tail.totalBytes)}"`,
    ]
        .filter(Boolean)
        .join(" ");
    const output = tail.text.trim();
    return joinLines(
        `<job-notification ${attributes}>`,
        `$ ${oneLine(job.command)}`,
        output ? `\n${output}` : undefined,
        "</job-notification>"
    );
}

function formatNotificationSummary(job: TerminalJob): string {
    const command = truncateText(oneLine(job.command), MAX_SUMMARY_COMMAND_CHARS);
    const prefix = `${job.id} (${command})`;
    if (job.stopReason === "output_limit") return `${prefix} stopped: output limit exceeded`;
    if (job.status === "killed") return `${prefix} stopped`;
    if (job.status === "failed") return `${prefix} failed (exit ${job.exitCode ?? "unknown"})`;
    const exitSuffix = job.exitCode !== undefined ? ` (exit ${job.exitCode})` : "";
    return `${prefix} completed${exitSuffix}`;
}

function formatJobList(runtime: JobRuntime): string {
    const running = runtime.running;
    const recent = runtime.recent.slice(-MAX_LISTED_RECENT_JOBS).reverse();
    if (running.length === 0 && recent.length === 0) return "No background jobs.";

    const nowMs = Date.now();
    const runningEntries = running.map((job) => {
        const lastLine = readLastLine(job.logPath);
        const progress = lastLine ? ` | ${truncateText(lastLine, MAX_LIST_PROGRESS_CHARS)}` : "";
        const command = truncateText(oneLine(job.command), MAX_LIST_COMMAND_CHARS);
        return `  ${job.id} running (${formatDuration(nowMs - job.startedAtMs)}) $ ${command}${progress}\n    log: ${job.logPath}`;
    });
    const recentEntries = recent.map((job) => {
        const exitSuffix = job.exitCode !== undefined ? ` (exit ${job.exitCode})` : "";
        const command = truncateText(oneLine(job.command), MAX_LIST_COMMAND_CHARS);
        return `  ${job.id} ${job.status}${exitSuffix} $ ${command}\n    log: ${job.logPath}`;
    });

    return joinLines(
        runningEntries.length > 0
            ? `Running (${runningEntries.length}):\n${runningEntries.join("\n")}`
            : undefined,
        recentEntries.length > 0 ? `Recent:\n${recentEntries.join("\n")}` : undefined
    );
}

function formatForegroundResult(outcome: Extract<ForegroundOutcome, { kind: "completed" }>) {
    const { tail, exit, aborted, logPath } = outcome;
    let text = tail.text;
    let details: BashToolDetails | undefined;

    if (tail.truncated) {
        const footer = `[Showing last ${tail.outputLines} lines (${formatSize(tail.totalBytes)} total). Full output: ${logPath}]`;
        text = `${text ? `${text.trimEnd()}\n\n` : ""}${footer}`;
        details = {
            fullOutputPath: logPath,
            truncation: {
                content: tail.text,
                truncated: true,
                truncatedBy: tail.truncatedBy,
                totalLines: tail.totalLines ?? tail.outputLines,
                totalBytes: tail.totalBytes,
                outputLines: tail.outputLines,
                outputBytes: Buffer.byteLength(tail.text, "utf-8"),
                lastLinePartial: false,
                firstLineExceedsLimit: false,
                maxLines: DEFAULT_MAX_LINES,
                maxBytes: DEFAULT_MAX_BYTES,
            },
        };
    }

    const errorStatus = aborted
        ? "Command aborted"
        : exit.signal
          ? `Command killed by ${exit.signal}`
          : exit.code !== 0
            ? `Command exited with code ${exit.code ?? 1}`
            : undefined;
    if (errorStatus) {
        const output = text.trimEnd();
        const body = output ? `${output}\n\n${errorStatus}` : errorStatus;
        return { ...textResult(body, details), isError: true };
    }
    return textResult(text || "(no output)", details);
}

// --- Extension ---

export default function (pi: ExtensionAPI): void {
    let nonInteractive = false;
    let lastContext: ExtensionContext | undefined;

    const renderStatusPill = (): void => {
        const ui = lastContext?.ui;
        if (!ui?.setStatus || !ui?.theme?.fg) return;
        const running = runtime.running.length;
        const done = runtime.counts.completed;
        const failed = runtime.counts.failed + runtime.counts.killed;
        const parts: string[] = [];
        if (running > 0) parts.push(ui.theme.fg("accent", `▶ ${running}`));
        if (done > 0) parts.push(ui.theme.fg("success", `✓ ${done}`));
        if (failed > 0) parts.push(ui.theme.fg("error", `✗ ${failed}`));
        ui.setStatus(
            STATUS_KEY,
            parts.length > 0 ? parts.join(ui.theme.fg("muted", " · ")) : undefined
        );
    };

    const runtime = new JobRuntime({
        onExitBatch(jobs) {
            pi.sendMessage(
                {
                    customType: NOTIFICATION_TYPE,
                    content: jobs.map(formatNotification).join("\n\n"),
                    display: true,
                    details: {
                        entries: jobs.map((job) => ({
                            status: job.status,
                            summary: formatNotificationSummary(job),
                        })),
                    },
                },
                DELIVER_STEER
            );
        },
        onStateChange: renderStatusPill,
    });

    // Drop outputSchema so the extended bash return shape typechecks cleanly
    // while inheriting pi's native bash renderCall/renderResult.
    const { outputSchema: _omittedOutputSchema, ...baseBash } = createBashToolDefinition(
        process.cwd()
    );

    pi.registerTool({
        ...baseBash,
        name: "bash",
        description: "Run a bash command. Foreground commands exceeding timeout auto-background.",
        promptSnippet: "Run bash commands",
        promptGuidelines: [
            "Background bash jobs notify on exit; continue other work or end your turn with no tool calls to wait instead of sleeping or polling.",
        ],
        parameters: bashParametersSchema,

        async execute(toolCallId, params, signal, onUpdate, context) {
            const input = params as Static<typeof bashParametersSchema>;
            if (context) lastContext = context;

            if (input.run_in_background) {
                const job = runtime.startBackground({ command: input.command, cwd: context.cwd });
                return textResult(
                    `${job.id} running in background (log: ${job.logPath}). ${WAIT_REMINDER}`,
                    undefined
                );
            }

            const timeoutSeconds = input.timeout || DEFAULT_TIMEOUT_SECONDS;
            const outcome = await runtime.runForeground({
                toolCallId,
                command: input.command,
                cwd: context.cwd,
                timeoutMs: timeoutSeconds * MS_PER_SECOND,
                nonInteractive,
                maxBytes: DEFAULT_MAX_BYTES,
                maxLines: DEFAULT_MAX_LINES,
                signal,
                onOutput: onUpdate
                    ? (text) => onUpdate({ content: [{ type: "text", text }], details: undefined })
                    : undefined,
            });

            if (outcome.kind === "backgrounded") {
                const reason =
                    outcome.reason === "steer"
                        ? "moved to background on user steer"
                        : `auto-backgrounded after ${timeoutSeconds}s`;
                return textResult(
                    joinLines(
                        `${outcome.job.id} ${reason} (log: ${outcome.job.logPath}). ${WAIT_REMINDER}`,
                        outcome.preview ? `\nRecent output:\n${outcome.preview}` : undefined
                    ),
                    undefined
                );
            }
            return formatForegroundResult(outcome);
        },
    });

    pi.registerTool({
        name: "jobs",
        label: "Jobs",
        description: "List running/recent background jobs or stop one by id.",
        promptSnippet: "List or stop background jobs",
        parameters: jobsParametersSchema,

        async execute(_toolCallId, params, _signal, _onUpdate, context) {
            if (context) lastContext = context;
            const input = params as Static<typeof jobsParametersSchema>;
            if (input.action === "list") return textResult(formatJobList(runtime), undefined);

            const id = input.id?.trim();
            if (!id) throw new Error('Parameter "id" is required when action is "stop".');
            const { job, alreadyTerminal } = await runtime.stop(id);
            const exitPrefix = job.exitCode !== undefined ? `exit ${job.exitCode}, ` : "";
            return textResult(
                alreadyTerminal
                    ? `${job.id} already ${job.status} (${exitPrefix}log: ${job.logPath})`
                    : `Stopped ${job.id} (log: ${job.logPath})`,
                undefined
            );
        },
    });

    pi.registerCommand("jobs", {
        description: "List background jobs",
        handler: async (_args, context) => {
            lastContext = context;
            context.ui.notify(formatJobList(runtime), "info");
        },
    });

    pi.registerMessageRenderer(NOTIFICATION_TYPE, (message, _options, theme) => {
        const entries = (
            message.details as
                | { entries?: { status: TerminalStatus; summary: string }[] }
                | undefined
        )?.entries;
        return {
            render(width: number): string[] {
                if (entries && entries.length > 0) {
                    return entries.map((entry) => {
                        const color =
                            entry.status === "completed"
                                ? "success"
                                : entry.status === "failed"
                                  ? "error"
                                  : "warning";
                        return theme.fg(color, truncateToWidth(`● ${entry.summary}`, width));
                    });
                }
                const fallback = `● ${String(message.content).split("\n")[0] ?? ""}`;
                return [theme.fg("warning", truncateToWidth(fallback, width))];
            },
            invalidate: () => {},
        };
    });

    pi.on("input", (event) => {
        if (event.streamingBehavior === "steer") runtime.backgroundForeground();
    });

    pi.on("session_start", async (_event, context) => {
        if (context) lastContext = context;
        nonInteractive =
            !process.stdin.isTTY || process.argv.includes("-p") || process.argv.includes("--print");
        runtime.sweepStaleLogs();
    });

    pi.on("session_shutdown", async () => {
        await runtime.shutdown();
    });
}
