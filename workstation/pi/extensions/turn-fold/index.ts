import {
    AssistantMessageComponent,
    type ExtensionAPI,
    type ExtensionContext,
    type SessionEntry,
    type SessionMessageEntry,
    type Theme,
    ToolExecutionComponent,
} from "@earendil-works/pi-coding-agent";
import {
    MouseRegion,
    Spacer,
    type Component,
    type TUI,
    type TuiMouseEvent,
    truncateToWidth,
} from "@earendil-works/pi-tui";

const TUI_WIDGET_KEY = "turn-fold:tui";
const HEADER_ROW_Y = 1; // row 0 is the leading blank line in ["", headerLine]
const HEADER_LINE_COUNT = 2;
const DEFAULT_OUTPUT_PAD = 1;
const HOOK_SLOT_KEY = Symbol.for("tsuki.turn-fold.v1");

const MS_PER_SECOND = 1000;
const SECONDS_PER_MINUTE = 60;
const SECONDS_PER_HOUR = 60 * SECONDS_PER_MINUTE;

interface FoldedTurn {
    key: string;
    durationMs: number;
    toolCount: number;
}

interface AssistantFold {
    turn: FoldedTurn;
    header: boolean;
    body: "hide" | "strip-thinking";
}

interface TurnFoldPlan {
    turnKeyByToolCallId: Map<string, string>;
    foldByAssistantMessage: Map<object, AssistantFold>;
}

type MouseResult = ReturnType<AssistantMessageComponent["handleMouse"]>;

interface HookHandlers {
    renderTool(
        component: ToolExecutionComponent,
        width: number,
        originalRender: ToolExecutionComponent["render"]
    ): readonly string[];
    renderAssistant(
        component: AssistantMessageComponent,
        width: number,
        originalRender: AssistantMessageComponent["render"]
    ): readonly string[];
    handleMouse(
        component: AssistantMessageComponent,
        event: TuiMouseEvent,
        originalHandleMouse: AssistantMessageComponent["handleMouse"]
    ): MouseResult;
}

interface AssistantInternals {
    isStreaming?: boolean;
    outputPad?: number;
    lastMessage?: object;
    contentContainer?: { children?: Component[] };
}

function parseIsoTimestampMs(value: string): number {
    const parsed = Date.parse(value);
    return Number.isFinite(parsed) && parsed > 0 ? parsed : 0;
}

function timestampMsOf(entry: SessionMessageEntry): number {
    const { message } = entry;
    return "timestamp" in message && typeof message.timestamp === "number" && message.timestamp > 0
        ? message.timestamp
        : parseIsoTimestampMs(entry.timestamp);
}

/**
 * Compute fold decisions for settled turns in a session branch.
 * Only turns ending in a clean `stop` text reply with all tool calls returned
 * and at least one tool call or non-empty thinking block are folded.
 */
export function buildTurnFoldPlan(
    entries: readonly SessionEntry[],
    excludeTrailingTurn = false
): TurnFoldPlan {
    const settledEntries = excludeTrailingTurn
        ? entries.slice(
              0,
              Math.max(
                  0,
                  entries.findLastIndex(
                      (entry) => entry.type === "message" && entry.message.role === "user"
                  )
              )
          )
        : entries;

    const completedToolCallIds = new Set<string>();
    for (const entry of settledEntries) {
        if (entry.type === "message" && entry.message.role === "toolResult") {
            completedToolCallIds.add(entry.message.toolCallId);
        }
    }

    const turnKeyByToolCallId = new Map<string, string>();
    const foldByAssistantMessage = new Map<object, AssistantFold>();

    let turnStartMs = 0;
    let toolUseEntries: SessionMessageEntry[] = [];
    let toolCallIds: string[] = [];
    let hasThinking = false;
    let hasInvalidStep = false;

    const reset = (nextStartMs = 0): void => {
        turnStartMs = nextStartMs;
        toolUseEntries = [];
        toolCallIds = [];
        hasThinking = false;
        hasInvalidStep = false;
    };

    for (const entry of settledEntries) {
        if (entry.type !== "message") continue;
        const { message } = entry;

        if (message.role === "user") {
            reset(timestampMsOf(entry));
            continue;
        }
        if (message.role !== "assistant") continue;

        const toolCalls = message.content.filter((block) => block.type === "toolCall");
        const messageHasThinking = message.content.some(
            (block) => block.type === "thinking" && block.thinking.trim().length > 0
        );
        const messageHasText = message.content.some(
            (block) => block.type === "text" && block.text.trim().length > 0
        );

        if (message.stopReason === "toolUse" && toolCalls.length > 0) {
            for (const call of toolCalls) {
                if (!completedToolCallIds.has(call.id)) hasInvalidStep = true;
                toolCallIds.push(call.id);
            }
            if (turnStartMs === 0) turnStartMs = timestampMsOf(entry);
            hasThinking ||= messageHasThinking;
            toolUseEntries.push(entry);
            continue;
        }

        if (message.stopReason === "stop" && toolCalls.length === 0 && messageHasText) {
            if (!hasInvalidStep && (toolCallIds.length > 0 || hasThinking || messageHasThinking)) {
                const firstEntry = toolUseEntries[0] ?? entry;
                const startMs = turnStartMs > 0 ? turnStartMs : timestampMsOf(firstEntry);
                const endMs = parseIsoTimestampMs(entry.timestamp) || timestampMsOf(entry);
                const turn: FoldedTurn = {
                    key: firstEntry.id || toolCallIds[0] || entry.id,
                    durationMs: Math.max(0, endMs - startMs),
                    toolCount: toolCallIds.length,
                };
                if (toolUseEntries.length > 0) {
                    toolUseEntries.forEach((toolUseEntry, index) =>
                        foldByAssistantMessage.set(toolUseEntry.message, {
                            turn,
                            header: index === 0,
                            body: "hide",
                        })
                    );
                    for (const toolCallId of toolCallIds) {
                        turnKeyByToolCallId.set(toolCallId, turn.key);
                    }
                    if (messageHasThinking) {
                        foldByAssistantMessage.set(message, {
                            turn,
                            header: false,
                            body: "strip-thinking",
                        });
                    }
                } else {
                    foldByAssistantMessage.set(message, {
                        turn,
                        header: true,
                        body: "strip-thinking",
                    });
                }
            }
            reset();
            continue;
        }

        hasInvalidStep = true;
    }

    return { turnKeyByToolCallId, foldByAssistantMessage };
}

function formatDuration(durationMs: number): string {
    if (durationMs < MS_PER_SECOND) return "<1s";
    const totalSeconds = Math.round(durationMs / MS_PER_SECOND);
    if (totalSeconds < SECONDS_PER_MINUTE) return `${totalSeconds}s`;
    const formatTwoDigits = (value: number) => String(value).padStart(2, "0");
    if (totalSeconds < SECONDS_PER_HOUR) {
        const minutes = Math.floor(totalSeconds / SECONDS_PER_MINUTE);
        const seconds = totalSeconds % SECONDS_PER_MINUTE;
        return `${minutes}m ${formatTwoDigits(seconds)}s`;
    }
    const hours = Math.floor(totalSeconds / SECONDS_PER_HOUR);
    const minutes = Math.floor((totalSeconds % SECONDS_PER_HOUR) / SECONDS_PER_MINUTE);
    return `${hours}h ${formatTwoDigits(minutes)}m`;
}

function formatFoldLine(
    theme: Pick<Theme, "fg" | "italic">,
    turn: FoldedTurn,
    expanded: boolean,
    width: number,
    outputPad = DEFAULT_OUTPUT_PAD
): string {
    const label = `Worked for ${formatDuration(turn.durationMs)}`;
    const toolCountSuffix =
        turn.toolCount > 0
            ? ` · ${turn.toolCount === 1 ? "1 tool" : `${turn.toolCount} tools`}`
            : "";
    const line =
        " ".repeat(Math.max(0, outputPad)) +
        theme.fg("dim", expanded ? "▾" : "▸") +
        " " +
        theme.italic(theme.fg("muted", label)) +
        (toolCountSuffix ? theme.fg("dim", toolCountSuffix) : "");
    return truncateToWidth(line, Math.max(1, width), "…");
}

function renderWithoutThinking(
    component: AssistantMessageComponent,
    internals: AssistantInternals,
    width: number,
    originalRender: AssistantMessageComponent["render"]
): readonly string[] {
    const container = internals.contentContainer;
    const originalChildren = container?.children;
    if (!container || !originalChildren?.some((child) => child instanceof MouseRegion)) {
        return originalRender.call(component, width);
    }

    const visibleChildren: Component[] = [];
    for (const child of originalChildren) {
        if (child instanceof MouseRegion) continue;
        if (child instanceof Spacer && visibleChildren.at(-1) instanceof Spacer) continue;
        visibleChildren.push(child);
    }
    while (visibleChildren.at(-1) instanceof Spacer) visibleChildren.pop();
    if (visibleChildren.length === 0) return [];

    container.children = visibleChildren;
    try {
        return originalRender.call(component, width);
    } finally {
        container.children = originalChildren;
    }
}

// Pi component prototypes outlive /reload; install once and dispatch through globalThis[HOOK_SLOT_KEY].
function ensureHooks(): { active?: HookHandlers } {
    const store = globalThis as typeof globalThis & { [HOOK_SLOT_KEY]?: { active?: HookHandlers } };
    if (store[HOOK_SLOT_KEY]) return store[HOOK_SLOT_KEY];

    const slot: { active?: HookHandlers } = {};
    store[HOOK_SLOT_KEY] = slot;

    const toolPrototype = ToolExecutionComponent.prototype;
    const originalToolRender = toolPrototype.render;
    toolPrototype.render = function (this: ToolExecutionComponent, width: number) {
        return slot.active
            ? slot.active.renderTool(this, width, originalToolRender)
            : originalToolRender.call(this, width);
    };

    const assistantPrototype = AssistantMessageComponent.prototype;
    const originalAssistantRender = assistantPrototype.render;
    assistantPrototype.render = function (this: AssistantMessageComponent, width: number) {
        return slot.active
            ? slot.active.renderAssistant(this, width, originalAssistantRender)
            : originalAssistantRender.call(this, width);
    };

    const originalAssistantHandleMouse = assistantPrototype.handleMouse;
    assistantPrototype.handleMouse = function (
        this: AssistantMessageComponent,
        event: TuiMouseEvent
    ) {
        return slot.active
            ? slot.active.handleMouse(this, event, originalAssistantHandleMouse)
            : originalAssistantHandleMouse.call(this, event);
    };

    return slot;
}

export default function turnFold(pi: ExtensionAPI): void {
    let slot: { active?: HookHandlers } | undefined;
    let sessionManager: ExtensionContext["sessionManager"] | undefined;
    let ui: ExtensionContext["ui"] | undefined;
    let tui: TUI | undefined;
    let globalFolded = true;
    let isAgentRunning = false;
    const expandedTurns = new Set<string>();

    let plan: TurnFoldPlan | undefined;
    let planLeafId: string | null | undefined;
    let planExcludedTrailingTurn = false;

    const getPlan = (): TurnFoldPlan | undefined => {
        if (!sessionManager) return undefined;
        const leafId = sessionManager.getLeafId();
        if (!plan || planLeafId !== leafId || planExcludedTrailingTurn !== isAgentRunning) {
            plan = buildTurnFoldPlan(sessionManager.buildContextEntries(), isAgentRunning);
            planLeafId = leafId;
            planExcludedTrailingTurn = isAgentRunning;
        }
        return plan;
    };

    const activeFold = (
        component: AssistantMessageComponent
    ): { internals: AssistantInternals; fold: AssistantFold; expanded: boolean } | undefined => {
        const internals = component as unknown as AssistantInternals;
        if (!globalFolded || internals.isStreaming || !internals.lastMessage) return undefined;
        const fold = getPlan()?.foldByAssistantMessage.get(internals.lastMessage);
        if (!fold) return undefined;
        return { internals, fold, expanded: expandedTurns.has(fold.turn.key) };
    };

    const handlers: HookHandlers = {
        renderTool(component, width, originalRender) {
            if (!globalFolded) return originalRender.call(component, width);
            const { toolCallId } = component as unknown as { toolCallId?: string };
            const turnKey =
                typeof toolCallId === "string"
                    ? getPlan()?.turnKeyByToolCallId.get(toolCallId)
                    : undefined;
            if (turnKey && !expandedTurns.has(turnKey)) return [];
            return originalRender.call(component, width);
        },

        renderAssistant(component, width, originalRender) {
            const foldedAssistant = activeFold(component);
            if (!foldedAssistant) return originalRender.call(component, width);
            const { internals, fold, expanded } = foldedAssistant;
            const body = expanded
                ? originalRender.call(component, width)
                : fold.body === "hide"
                  ? []
                  : renderWithoutThinking(component, internals, width, originalRender);
            if (!fold.header) return body;
            const theme = ui?.theme;
            if (!theme) return originalRender.call(component, width);
            return [
                "",
                formatFoldLine(
                    theme,
                    fold.turn,
                    expanded,
                    width,
                    internals.outputPad ?? DEFAULT_OUTPUT_PAD
                ),
                ...body,
            ];
        },

        handleMouse(component, event, originalHandleMouse) {
            const foldedAssistant = activeFold(component);
            if (!foldedAssistant) return originalHandleMouse.call(component, event);
            const { fold, expanded } = foldedAssistant;
            if (!fold.header) {
                return !expanded && fold.body === "hide"
                    ? undefined
                    : originalHandleMouse.call(component, event);
            }
            if (event.y < HEADER_LINE_COUNT) {
                if (event.type !== "click" || event.button !== "left" || event.y !== HEADER_ROW_Y) {
                    return undefined;
                }
                const { key } = fold.turn;
                if (expandedTurns.has(key)) expandedTurns.delete(key);
                else expandedTurns.add(key);
                return {
                    handled: true,
                    render: true,
                    target: {
                        component,
                        originX: event.screenX - event.x,
                        originY: event.screenY - event.y,
                        width: event.width,
                        height: event.height,
                    },
                };
            }
            if (!expanded && fold.body === "hide") return undefined;
            return originalHandleMouse.call(component, {
                ...event,
                y: event.y - HEADER_LINE_COUNT,
                height: Math.max(0, event.height - HEADER_LINE_COUNT),
            });
        },
    };

    const setGlobalFolded = (folded: boolean, ctx: ExtensionContext): void => {
        globalFolded = folded;
        expandedTurns.clear();
        plan = undefined;
        tui?.requestRender(true);
        ctx.ui.notify(folded ? "Turns: folded" : "Turns: unfolded", "info");
    };

    pi.on("session_start", (event, ctx) => {
        sessionManager = ctx.sessionManager;
        ui = ctx.ui;
        isAgentRunning = typeof ctx.isIdle === "function" ? !ctx.isIdle() : false;
        if (event.reason !== "reload") expandedTurns.clear();
        plan = undefined;
        if (ctx.mode !== "tui") return;
        slot = ensureHooks();
        slot.active = handlers;
        ctx.ui.setWidget(
            TUI_WIDGET_KEY,
            (nextTui) => {
                tui = nextTui;
                return { render: () => [], invalidate() {} };
            },
            { placement: "belowEditor" }
        );
    });

    pi.on("agent_start", () => {
        isAgentRunning = true;
        plan = undefined;
    });

    pi.on("agent_settled", () => {
        isAgentRunning = false;
        plan = undefined;
        tui?.requestRender();
    });

    pi.on("session_compact", () => {
        plan = undefined;
    });
    pi.on("session_tree", () => {
        plan = undefined;
    });

    pi.on("session_shutdown", (_event, ctx) => {
        if (ctx.mode === "tui") ctx.ui.setWidget(TUI_WIDGET_KEY, undefined);
        tui = undefined;
        sessionManager = undefined;
        ui = undefined;
        if (slot?.active === handlers) slot.active = undefined;
    });

    pi.registerShortcut("alt+o", {
        description: "Fold or unfold settled turns",
        handler: (ctx) => setGlobalFolded(!globalFolded, ctx),
    });

    pi.registerCommand("fold", {
        description: "Fold settled turns into a one-line summary (on | off)",
        handler: async (args, ctx) => {
            const subcommand = args.trim().toLowerCase();
            if (subcommand === "") setGlobalFolded(!globalFolded, ctx);
            else if (subcommand === "on") setGlobalFolded(true, ctx);
            else if (subcommand === "off") setGlobalFolded(false, ctx);
            else ctx.ui.notify("Usage: /fold [on|off]", "warning");
        },
    });
}
