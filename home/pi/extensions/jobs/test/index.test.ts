import { describe, it, after } from "node:test";
import assert from "node:assert/strict";
import { execSync } from "node:child_process";
import { existsSync } from "node:fs";
import { visibleWidth } from "@earendil-works/pi-tui";
import extension from "../index.ts";

const sleep = (durationMs: number) => new Promise((resolve) => setTimeout(resolve, durationMs));
const extractJobId = (text: string) => /\b(j\d+)\b/.exec(text)?.[1];
const extractLogPath = (text: string) => /(\/tmp\/\S+?\.log)/.exec(text)?.[1];

const MARKER = `pi-jobs-shutdown-test-${process.pid}`;
const WATCH_COMMAND = `while true; do sleep 1; done # ${MARKER}`;
const NOTIFICATION_TYPE = "job-notification";

function liveMarkedProcesses(): number {
    try {
        const output = execSync(`pgrep -f "[w]hile true; do sleep 1; done # ${MARKER}" | wc -l`, {
            encoding: "utf-8",
        });
        return Number.parseInt(output.trim(), 10);
    } catch {
        return 0;
    }
}

interface CapturedTool {
    name: string;
    execute: (
        toolCallId: string,
        params: unknown,
        signal: AbortSignal | undefined,
        onUpdate: unknown,
        context: unknown
    ) => Promise<{
        content: { type: "text"; text: string }[];
        details?: { fullOutputPath?: string; truncation?: { truncated: boolean } };
        isError?: boolean;
    }>;
}

type SessionHandler = (
    event: { reason?: string; streamingBehavior?: string },
    context: unknown
) => Promise<void> | void;

type Renderer = (
    message: { content: string; details?: unknown },
    options: unknown,
    theme: { fg(color: string, text: string): string }
) => { render(width: number): string[] };

function makePi() {
    const tools = new Map<string, CapturedTool>();
    const handlers = new Map<string, SessionHandler>();
    const shortcuts = new Map<string, unknown>();
    const commands = new Map<string, unknown>();
    const renderers = new Map<string, Renderer>();
    const messages: { customType: string; content: string; details?: unknown }[] = [];
    const pi = {
        registerTool(definition: CapturedTool) {
            tools.set(definition.name, definition);
        },
        registerShortcut(key: string, options: unknown) {
            shortcuts.set(key, options);
        },
        registerCommand(name: string, options: unknown) {
            commands.set(name, options);
        },
        registerMessageRenderer(customType: string, renderer: Renderer) {
            renderers.set(customType, renderer);
        },
        on(event: string, handler: SessionHandler) {
            handlers.set(event, handler);
        },
        sendMessage(message: { customType: string; content: string; details?: unknown }) {
            messages.push(message);
        },
    };
    return { pi, tools, handlers, shortcuts, commands, renderers, messages };
}

function makeUiContext() {
    const statuses: (string | undefined)[] = [];
    return {
        statuses,
        context: {
            cwd: process.cwd(),
            ui: {
                notify() {},
                setWidget() {},
                setStatus(_key: string, content: string | undefined) {
                    statuses.push(content);
                },
                theme: { fg: (_color: string, text: string) => text },
            },
        },
    };
}

function startExtension() {
    const harness = makePi();
    extension(harness.pi as never);
    return harness;
}

void describe("jobs extension", () => {
    void it("runs background lifecycle end-to-end (surface, pill, list, notification, renderer)", async () => {
        const harness = startExtension();
        assert.deepEqual([...harness.tools.keys()].sort(), ["bash", "jobs"]);
        assert.deepEqual([...harness.commands.keys()], ["jobs"]);
        assert.equal(harness.shortcuts.size, 0);

        const { context, statuses } = makeUiContext();
        await harness.handlers.get("session_start")!({}, context);

        const started = await harness.tools
            .get("bash")!
            .execute(
                "tc-1",
                { command: 'echo "hello-jobs <raw>"', run_in_background: true },
                undefined,
                undefined,
                context
            );
        const id = extractJobId(started.content[0].text);
        const logPath = extractLogPath(started.content[0].text);
        assert.ok(id && logPath, started.content[0].text);
        assert.equal(statuses[0], "▶ 1");

        await sleep(450);

        const notifications = harness.messages.filter(
            (message) => message.customType === NOTIFICATION_TYPE
        );
        assert.equal(notifications.length, 1);
        assert.ok(
            notifications[0].content.includes(
                `<job-notification id="${id}" status="completed" exit="0" log="${logPath}">`
            )
        );
        assert.ok(notifications[0].content.includes("hello-jobs <raw>"));
        assert.equal(statuses.at(-1), "✓ 1");

        const listed = await harness.tools
            .get("jobs")!
            .execute("tc-2", { action: "list" }, undefined, undefined, context);
        assert.ok(listed.content[0].text.includes(id));
        assert.ok(listed.content[0].text.includes(logPath));

        const renderer = harness.renderers.get(NOTIFICATION_TYPE)!;
        const component = renderer(notifications[0], {}, { fg: (_color, text) => text });
        for (const width of [1, 40]) {
            const lines = component.render(width);
            assert.equal(lines.length, 1);
            assert.ok(visibleWidth(lines[0]) <= width, `width ${width}: ${lines[0]}`);
        }
    });

    void it("uses adaptive notification output budgets (2 KiB success vs 6 KiB failure)", async () => {
        const harness = startExtension();
        const { context } = makeUiContext();
        await harness.handlers.get("session_start")!({}, context);

        // ~3 KiB output: truncated on exit 0, inlined completely on exit 1.
        const emitThreeKilobytes = `awk 'BEGIN{for(i=0;i<30;i++) printf "row-%02d-%095d\\n", i, 0}'`;
        const successStart = await harness.tools
            .get("bash")!
            .execute(
                "tc-ok",
                { command: emitThreeKilobytes, run_in_background: true },
                undefined,
                undefined,
                context
            );
        const failureStart = await harness.tools
            .get("bash")!
            .execute(
                "tc-fail",
                { command: `${emitThreeKilobytes}; exit 1`, run_in_background: true },
                undefined,
                undefined,
                context
            );
        const successJobId = extractJobId(successStart.content[0].text);
        const failureJobId = extractJobId(failureStart.content[0].text);
        assert.ok(successJobId && failureJobId);

        await sleep(500);

        const blocks = harness.messages
            .filter((message) => message.customType === NOTIFICATION_TYPE)
            .flatMap((message) => message.content.split("</job-notification>"))
            .filter((block) => block.includes("<job-notification "));
        const successBlock = blocks.find((block) => block.includes(`id="${successJobId}"`));
        const failureBlock = blocks.find((block) => block.includes(`id="${failureJobId}"`));
        assert.ok(successBlock && failureBlock);
        assert.match(successBlock, /tail_of="/);
        assert.ok(!failureBlock.includes("tail_of="));
    });

    void it("handles foreground inline, abort, and failing truncated (> 50 KiB) logs", async () => {
        const harness = startExtension();
        const { context } = makeUiContext();
        await harness.handlers.get("session_start")!({}, context);

        const quickResult = await harness.tools
            .get("bash")!
            .execute("tc-10", { command: "echo quick-out" }, undefined, undefined, context);
        assert.equal(quickResult.content[0].text.trim(), "quick-out");
        assert.equal(quickResult.details, undefined);
        assert.equal(quickResult.isError, undefined);

        const abortController = new AbortController();
        const pendingAbort = harness.tools
            .get("bash")!
            .execute(
                "tc-11",
                { command: `sleep 30 # ${MARKER}-abort` },
                abortController.signal,
                undefined,
                context
            );
        await sleep(150);
        abortController.abort();
        const abortedResult = await pendingAbort;
        assert.equal(abortedResult.isError, true);
        assert.ok(abortedResult.content[0].text.includes("Command aborted"));

        const truncatedResult = await harness.tools
            .get("bash")!
            .execute(
                "tc-12",
                { command: "yes '0123456789abcdef' | head -n 4000; echo boom >&2; exit 2" },
                undefined,
                undefined,
                context
            );
        assert.equal(truncatedResult.isError, true);
        assert.ok(truncatedResult.content[0].text.includes("boom"));
        assert.ok(truncatedResult.content[0].text.includes("Command exited with code 2"));
        assert.ok(truncatedResult.details?.fullOutputPath);
        assert.equal(truncatedResult.details?.truncation?.truncated, true);
        assert.ok(existsSync(truncatedResult.details!.fullOutputPath!));
        assert.ok(
            truncatedResult.content[0].text.includes(
                `Full output: ${truncatedResult.details!.fullOutputPath}`
            )
        );
    });

    void it("immediately backgrounds foreground command on steer, and jobs stop kills silently", async () => {
        const harness = startExtension();
        const { context } = makeUiContext();
        await harness.handlers.get("session_start")!({}, context);

        const startedAtMs = Date.now();
        const pending = harness.tools
            .get("bash")!
            .execute(
                "tc-30",
                { command: `sleep 30 # ${MARKER}-steer` },
                undefined,
                undefined,
                context
            );
        await sleep(200);
        await harness.handlers.get("input")!({ streamingBehavior: "steer" }, context);
        const result = await pending;
        const elapsedMs = Date.now() - startedAtMs;

        assert.ok(elapsedMs < 1_500, `steer backgrounded promptly (${elapsedMs}ms)`);

        const id = extractJobId(result.content[0].text);
        assert.ok(id);
        const stopped = await harness.tools
            .get("jobs")!
            .execute("tc-31", { action: "stop", id }, undefined, undefined, context);
        assert.ok(stopped.content[0].text.includes(id));
        assert.equal(harness.messages.length, 0);
    });

    void it("does NOT background foreground command on followUp", async () => {
        const harness = startExtension();
        const { context } = makeUiContext();
        await harness.handlers.get("session_start")!({}, context);

        const pending = harness.tools
            .get("bash")!
            .execute(
                "tc-32",
                { command: "sleep 0.5; echo followup-done" },
                undefined,
                undefined,
                context
            );
        await sleep(150);
        await harness.handlers.get("input")!({ streamingBehavior: "followUp" }, context);
        const result = await pending;
        assert.ok(result.content[0].text.includes("followup-done"));
    });

    void it("session_shutdown kills running jobs silently leaving no orphans", async () => {
        const harness = startExtension();
        const { context } = makeUiContext();
        await harness.handlers.get("session_start")!({}, context);

        await harness.tools
            .get("bash")!
            .execute(
                "tc-40",
                { command: WATCH_COMMAND, run_in_background: true },
                undefined,
                undefined,
                context
            );
        assert.ok(liveMarkedProcesses() > 0);

        await harness.handlers.get("session_shutdown")!({ reason: "reload" }, context);
        await sleep(200);

        assert.equal(liveMarkedProcesses(), 0);
        assert.equal(harness.messages.length, 0);
    });
});

after(() => {
    try {
        execSync(`pkill -f "${MARKER}" || true`);
    } catch {
        /* already gone */
    }
});
