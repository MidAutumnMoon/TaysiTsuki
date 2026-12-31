import assert from "node:assert/strict";
import { describe, it } from "node:test";
import {
    AssistantMessageComponent,
    ToolExecutionComponent,
    type ExtensionAPI,
    type ExtensionContext,
    type SessionEntry,
    type SessionMessageEntry,
} from "@earendil-works/pi-coding-agent";
import {
    Container,
    MouseRegion,
    Spacer,
    Text,
    stripTerminalSequences,
    type Component,
    type TuiMouseEvent,
} from "@earendil-works/pi-tui";
import turnFold, { buildTurnFoldPlan } from "./index.ts";

const BASE_TIMESTAMP_MS = 1_700_000_000_000;
const TEST_WIDTH = 80;
const HEADER_ROW_Y = 1;
const ANSWER_ROW_Y = 3;

const stubTheme = {
    fg: (_color: string, text: string) => text,
    italic: (text: string) => `_${text}_`,
};

const createUserEntry = (id: string, text: string, timestampMs: number): SessionEntry =>
    ({
        type: "message",
        id,
        parentId: null,
        timestamp: new Date(timestampMs).toISOString(),
        message: { role: "user", content: [{ type: "text", text }], timestamp: timestampMs },
    }) as unknown as SessionEntry;

const createAssistantEntry = (
    id: string,
    content: Array<Record<string, unknown>>,
    stopReason: string,
    messageTimestampMs: number,
    entryTimestampMs = messageTimestampMs + 1000
): SessionMessageEntry =>
    ({
        type: "message",
        id,
        parentId: null,
        timestamp: new Date(entryTimestampMs).toISOString(),
        message: { role: "assistant", content, stopReason, timestamp: messageTimestampMs },
    }) as unknown as SessionMessageEntry;

const createToolResultEntry = (
    id: string,
    toolCallId: string,
    toolName: string,
    timestampMs: number
): SessionEntry =>
    ({
        type: "message",
        id,
        parentId: null,
        timestamp: new Date(timestampMs).toISOString(),
        message: {
            role: "toolResult",
            toolCallId,
            toolName,
            content: [{ type: "text", text: "ok" }],
            isError: false,
            timestamp: timestampMs,
        },
    }) as unknown as SessionEntry;

const createLeftClickEvent = (rowY: number): TuiMouseEvent =>
    ({
        type: "click",
        button: "left",
        x: 2,
        y: rowY,
        screenX: 2,
        screenY: rowY,
        width: TEST_WIDTH,
        height: 10,
    }) as TuiMouseEvent;

const stripRenderedLines = (lines: readonly string[]): string[] =>
    lines.map((line) => stripTerminalSequences(line).trimEnd());

function createAssistantComponent(
    entry: SessionMessageEntry,
    children: Component[],
    hasToolCalls = false
): AssistantMessageComponent {
    const contentContainer = new Container();
    contentContainer.children = children;
    const component = Object.create(
        AssistantMessageComponent.prototype
    ) as AssistantMessageComponent;
    Object.assign(component, {
        children: [contentContainer],
        contentContainer,
        lastMessage: entry.message,
        hasToolCalls,
        isStreaming: false,
        outputPad: 1,
    });
    return component;
}

function createToolComponent(toolCallId: string, label: string): ToolExecutionComponent {
    const component = Object.create(ToolExecutionComponent.prototype) as ToolExecutionComponent;
    Object.assign(component, {
        children: [new Text(label, 0, 0)],
        toolCallId,
        hideComponent: false,
    });
    return component;
}

function mountTurnFold(entries: SessionEntry[]) {
    const handlers = new Map<string, Array<(...args: unknown[]) => unknown>>();
    const commands = new Map<
        string,
        { handler: (args: string, ctx: ExtensionContext) => Promise<void> }
    >();
    const shortcuts = new Map<string, { handler: (ctx: ExtensionContext) => void }>();

    const ctx = {
        mode: "tui",
        isIdle: () => true,
        sessionManager: {
            getLeafId: () => entries.at(-1)?.id ?? null,
            buildContextEntries: () => entries,
        },
        ui: {
            theme: stubTheme,
            notify() {},
            setWidget(_key: string, value: unknown) {
                if (typeof value === "function") value({ requestRender() {} });
            },
        },
    } as unknown as ExtensionContext;

    const pi = {
        on: (eventName: string, listener: (...args: unknown[]) => unknown) =>
            handlers.set(eventName, [...(handlers.get(eventName) ?? []), listener]),
        registerCommand: (
            commandName: string,
            commandOptions: { handler: (args: string, ctx: ExtensionContext) => Promise<void> }
        ) => commands.set(commandName, commandOptions),
        registerShortcut: (
            shortcutKey: string,
            shortcutOptions: { handler: (ctx: ExtensionContext) => void }
        ) => shortcuts.set(shortcutKey, shortcutOptions),
    } as unknown as ExtensionAPI;

    turnFold(pi);
    const emit = (eventName: string, payload: unknown = {}) => {
        for (const listener of handlers.get(eventName) ?? []) listener(payload, ctx);
    };
    emit("session_start", { reason: "startup" });
    return { ctx, emit, commands, shortcuts };
}

describe("turn-fold", () => {
    it("computes settled turn boundaries and rejects non-normal or incomplete turns", () => {
        const readStep = createAssistantEntry(
            "read-step",
            [{ type: "toolCall", id: "read-call", name: "read", arguments: {} }],
            "toolUse",
            BASE_TIMESTAMP_MS + 1_000
        );
        const editStep = createAssistantEntry(
            "edit-step",
            [{ type: "toolCall", id: "edit-call", name: "edit", arguments: {} }],
            "toolUse",
            BASE_TIMESTAMP_MS + 3_000
        );
        const finalReply = createAssistantEntry(
            "final-reply",
            [
                { type: "thinking", thinking: "done" },
                { type: "text", text: "Fixed." },
            ],
            "stop",
            BASE_TIMESTAMP_MS + 5_000,
            BASE_TIMESTAMP_MS + (2 * 60 + 36) * 1000
        );
        const plainReply = createAssistantEntry(
            "plain-reply",
            [{ type: "text", text: "Hello!" }],
            "stop",
            BASE_TIMESTAMP_MS + 201_000
        );

        const plan = buildTurnFoldPlan([
            createUserEntry("fix-prompt", "fix", BASE_TIMESTAMP_MS),
            readStep,
            createToolResultEntry("read-result", "read-call", "read", BASE_TIMESTAMP_MS + 2_000),
            editStep,
            createToolResultEntry("edit-result", "edit-call", "edit", BASE_TIMESTAMP_MS + 4_000),
            finalReply,
            createUserEntry("greeting-prompt", "hi", BASE_TIMESTAMP_MS + 200_000),
            plainReply,
        ]);
        const expectedTurn = { key: "read-step", durationMs: (2 * 60 + 36) * 1000, toolCount: 2 };
        assert.deepEqual(plan.foldByAssistantMessage.get(readStep.message), {
            turn: expectedTurn,
            header: true,
            body: "hide",
        });
        assert.deepEqual(plan.foldByAssistantMessage.get(editStep.message), {
            turn: expectedTurn,
            header: false,
            body: "hide",
        });
        assert.deepEqual(plan.foldByAssistantMessage.get(finalReply.message), {
            turn: expectedTurn,
            header: false,
            body: "strip-thinking",
        });
        assert.equal(plan.foldByAssistantMessage.get(plainReply.message), undefined);
        assert.equal(plan.turnKeyByToolCallId.get("read-call"), "read-step");
        assert.equal(plan.turnKeyByToolCallId.get("edit-call"), "read-step");

        const firstThinkingReply = createAssistantEntry(
            "first-reply",
            [
                { type: "thinking", thinking: "first thought" },
                { type: "text", text: "first answer" },
            ],
            "stop",
            BASE_TIMESTAMP_MS + 100,
            BASE_TIMESTAMP_MS + 3_000
        );
        const secondThinkingReply = createAssistantEntry(
            "second-reply",
            [
                { type: "thinking", thinking: "second thought" },
                { type: "text", text: "second answer" },
            ],
            "stop",
            BASE_TIMESTAMP_MS + 5_100,
            BASE_TIMESTAMP_MS + 8_000
        );
        const settledHistory = [
            createUserEntry("first-prompt", "first question", BASE_TIMESTAMP_MS),
            firstThinkingReply,
            createUserEntry("second-prompt", "second question", BASE_TIMESTAMP_MS + 5_000),
            secondThinkingReply,
        ];
        assert.equal(
            buildTurnFoldPlan(settledHistory, true).foldByAssistantMessage.get(
                secondThinkingReply.message
            ),
            undefined
        );
        assert.equal(
            buildTurnFoldPlan(
                [
                    ...settledHistory,
                    createUserEntry("third-prompt", "third question", BASE_TIMESTAMP_MS + 9_000),
                ],
                true
            ).foldByAssistantMessage.get(secondThinkingReply.message)?.header,
            true
        );

        for (const nonNormalStopReason of ["aborted", "error", "length"]) {
            const abortedOrFailedReply = createAssistantEntry(
                "failed-reply",
                [
                    { type: "thinking", thinking: "thought" },
                    { type: "text", text: "partial" },
                ],
                nonNormalStopReason,
                BASE_TIMESTAMP_MS + 100
            );
            assert.equal(
                buildTurnFoldPlan([
                    createUserEntry("failed-prompt", "question", BASE_TIMESTAMP_MS),
                    abortedOrFailedReply,
                ]).foldByAssistantMessage.size,
                0
            );
        }
        assert.equal(
            buildTurnFoldPlan([
                createUserEntry("incomplete-prompt", "question", BASE_TIMESTAMP_MS),
                createAssistantEntry(
                    "incomplete-step",
                    [{ type: "toolCall", id: "pending-call", name: "bash", arguments: {} }],
                    "toolUse",
                    BASE_TIMESTAMP_MS + 100
                ),
                createAssistantEntry(
                    "incomplete-reply",
                    [{ type: "text", text: "oops" }],
                    "stop",
                    BASE_TIMESTAMP_MS + 200
                ),
            ]).foldByAssistantMessage.size,
            0
        );
    });

    it("folds on settle, toggles per turn, shifts clicks below header, and restores on /fold off, alt+o, and shutdown", async () => {
        const readStep = createAssistantEntry(
            "read-step",
            [{ type: "toolCall", id: "read-call", name: "read", arguments: {} }],
            "toolUse",
            BASE_TIMESTAMP_MS + 100
        );
        const finalReply = createAssistantEntry(
            "final-reply",
            [
                { type: "thinking", thinking: "thought" },
                { type: "text", text: "Done." },
            ],
            "stop",
            BASE_TIMESTAMP_MS + 600,
            BASE_TIMESTAMP_MS + 2_000
        );
        const extension = mountTurnFold([
            createUserEntry("work-prompt", "work", BASE_TIMESTAMP_MS),
            readStep,
            createToolResultEntry("read-result", "read-call", "read", BASE_TIMESTAMP_MS + 500),
            finalReply,
        ]);

        const readStepComponent = createAssistantComponent(
            readStep,
            [new Spacer(1), new Text("Calling read", 1, 0)],
            true
        );
        const readToolComponent = createToolComponent("read-call", "read output");
        const originalChildren = [
            new Spacer(1),
            new MouseRegion(new Text("thought", 1, 0), () => undefined),
            new Spacer(1),
            new Text("Done.", 1, 0),
        ];
        const finalReplyComponent = createAssistantComponent(finalReply, originalChildren);

        extension.emit("agent_start");
        assert.deepEqual(stripRenderedLines(readStepComponent.render(TEST_WIDTH)), [
            "",
            " Calling read",
        ]);
        assert.deepEqual(stripRenderedLines(readToolComponent.render(TEST_WIDTH)), ["read output"]);

        extension.emit("agent_settled", { aborted: false });
        assert.deepEqual(stripRenderedLines(readStepComponent.render(TEST_WIDTH)), [
            "",
            " ▸ _Worked for 2s_ · 1 tool",
        ]);
        assert.deepEqual(readToolComponent.render(TEST_WIDTH), []);
        assert.deepEqual(stripRenderedLines(finalReplyComponent.render(TEST_WIDTH)), [
            "",
            " Done.",
        ]);
        assert.equal(
            (finalReplyComponent as unknown as { contentContainer: Container }).contentContainer
                .children,
            originalChildren
        );

        readStepComponent.handleMouse(createLeftClickEvent(HEADER_ROW_Y));
        assert.deepEqual(stripRenderedLines(readStepComponent.render(TEST_WIDTH)), [
            "",
            " ▾ _Worked for 2s_ · 1 tool",
            "",
            " Calling read",
        ]);
        assert.deepEqual(stripRenderedLines(readToolComponent.render(TEST_WIDTH)), ["read output"]);
        assert.deepEqual(stripRenderedLines(finalReplyComponent.render(TEST_WIDTH)), [
            "",
            " thought",
            "",
            " Done.",
        ]);
        readStepComponent.handleMouse(createLeftClickEvent(HEADER_ROW_Y));
        assert.deepEqual(stripRenderedLines(readStepComponent.render(TEST_WIDTH)), [
            "",
            " ▸ _Worked for 2s_ · 1 tool",
        ]);

        const thinkingOnlyReply = createAssistantEntry(
            "thinking-only-reply",
            [
                { type: "thinking", thinking: "secret" },
                { type: "text", text: "Answer." },
            ],
            "stop",
            BASE_TIMESTAMP_MS + 10_100,
            BASE_TIMESTAMP_MS + 15_000
        );
        const thinkingOnlyExtension = mountTurnFold([
            createUserEntry("explain-prompt", "explain", BASE_TIMESTAMP_MS + 10_000),
            thinkingOnlyReply,
        ]);
        let answerClickedY: number | undefined;
        const answerComponent: Component = {
            render: (renderWidth) => new Text("Answer.", 1, 0).render(renderWidth),
            invalidate() {},
            handleMouse: (event) => {
                answerClickedY = event.y;
                return { handled: true };
            },
        };
        const thinkingOnlyComponent = createAssistantComponent(thinkingOnlyReply, [
            new Spacer(1),
            new MouseRegion(new Text("secret", 1, 0), () => undefined),
            new Spacer(1),
            answerComponent,
        ]);
        assert.deepEqual(stripRenderedLines(thinkingOnlyComponent.render(TEST_WIDTH)), [
            "",
            " ▸ _Worked for 5s_",
            "",
            " Answer.",
        ]);
        thinkingOnlyComponent.handleMouse(createLeftClickEvent(ANSWER_ROW_Y));
        assert.equal(answerClickedY, 0);

        await thinkingOnlyExtension.commands.get("fold")!.handler("off", thinkingOnlyExtension.ctx);
        assert.deepEqual(stripRenderedLines(thinkingOnlyComponent.render(TEST_WIDTH)), [
            "",
            " secret",
            "",
            " Answer.",
        ]);
        thinkingOnlyExtension.shortcuts.get("alt+o")!.handler(thinkingOnlyExtension.ctx);
        assert.deepEqual(stripRenderedLines(thinkingOnlyComponent.render(TEST_WIDTH)), [
            "",
            " ▸ _Worked for 5s_",
            "",
            " Answer.",
        ]);
        thinkingOnlyExtension.emit("session_shutdown");
        assert.deepEqual(stripRenderedLines(thinkingOnlyComponent.render(TEST_WIDTH)), [
            "",
            " secret",
            "",
            " Answer.",
        ]);
    });
});
