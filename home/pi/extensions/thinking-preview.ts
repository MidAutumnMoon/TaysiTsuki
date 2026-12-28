import type { ExtensionAPI, Theme } from "@earendil-works/pi-coding-agent";
import {
    type Component,
    type TUI,
    truncateToWidth,
    wrapTextWithAnsi,
} from "@earendil-works/pi-tui";

const WIDGET_KEY = "thinking-preview";
const PREVIEW_LINES = 3;
const TAIL_CHAR_LIMIT = 4000;
const TICK_MS = 1000;
const COLLAPSED_LABEL = "Thought · click or ctrl+t to expand";

export interface ThinkingPreviewState {
    text: string;
    startedAt: number;
    version: number;
}

function tailWrappedLines(text: string, width: number, count: number): string[] {
    let slice = text.replace(/\r/g, "");
    if (slice.length > TAIL_CHAR_LIMIT) {
        const tail = slice.slice(-TAIL_CHAR_LIMIT);
        const firstNewline = tail.indexOf("\n");
        slice = firstNewline >= 0 ? tail.slice(firstNewline + 1) : tail;
    }

    const lines: string[] = [];
    for (const rawLine of slice.split("\n")) {
        const trimmed = rawLine.trimEnd();
        if (!trimmed.trim()) continue;
        lines.push(...wrapTextWithAnsi(trimmed, width));
    }
    return lines.slice(-count);
}

export function createThinkingPreviewComponent(
    state: ThinkingPreviewState,
    theme: Pick<Theme, "fg" | "italic">,
    now: () => number = Date.now,
): Component {
    let cachedVersion = -1;
    let cachedWidth = -1;
    let cachedLines: string[] | undefined;

    return {
        render(width: number): string[] {
            if (
                cachedLines &&
                cachedVersion === state.version &&
                cachedWidth === width
            ) {
                return cachedLines;
            }
            const elapsedSec = Math.max(
                0,
                Math.floor((now() - state.startedAt) / 1000),
            );
            const contentWidth = Math.max(1, width - 2);
            const preview = tailWrappedLines(
                state.text,
                contentWidth,
                PREVIEW_LINES,
            );
            const prefix = theme.fg("dim", "│ ");
            const header = truncateToWidth(
                theme.fg("thinkingText", `Thinking… ${elapsedSec}s`),
                width,
            );
            cachedLines = [
                header,
                ...preview.map((line) =>
                    truncateToWidth(
                        prefix + theme.italic(theme.fg("dim", line)),
                        width,
                    ),
                ),
            ];
            cachedVersion = state.version;
            cachedWidth = width;
            return cachedLines;
        },
        invalidate(): void {
            cachedVersion = -1;
            cachedWidth = -1;
            cachedLines = undefined;
        },
    };
}

export default function (pi: ExtensionAPI) {
    let active = false;
    let tuiRef: TUI | undefined;
    let timer: ReturnType<typeof setInterval> | undefined;
    const state: ThinkingPreviewState = { text: "", startedAt: 0, version: 0 };

    const stop = (
        ctx?: { mode: string; ui: { setWidget: (k: string, c: undefined) => void } },
    ) => {
        if (timer) {
            clearInterval(timer);
            timer = undefined;
        }
        active = false;
        tuiRef = undefined;
        state.text = "";
        state.version++;
        if (ctx?.mode === "tui") {
            ctx.ui.setWidget(WIDGET_KEY, undefined);
        }
    };

    const bump = () => {
        state.version++;
        tuiRef?.requestRender();
    };

    const start = (ctx: Parameters<Parameters<ExtensionAPI["on"]>[1]>[1]) => {
        if (ctx.mode !== "tui") return;
        state.text = "";
        state.startedAt = Date.now();
        state.version++;
        if (active) return;

        active = true;
        ctx.ui.setWidget(
            WIDGET_KEY,
            (tui, theme) => {
                tuiRef = tui;
                const component = createThinkingPreviewComponent(state, theme);
                return {
                    render: (width) => component.render(width),
                    invalidate: () => component.invalidate(),
                    dispose: () => {
                        if (timer) {
                            clearInterval(timer);
                            timer = undefined;
                        }
                        tuiRef = undefined;
                    },
                };
            },
            { placement: "aboveEditor" },
        );
        timer = setInterval(bump, TICK_MS);
    };

    pi.on("session_start", (_event, ctx) => {
        if (ctx.mode === "tui") {
            ctx.ui.setHiddenThinkingLabel(COLLAPSED_LABEL);
        }
    });

    pi.on("message_update", (event, ctx) => {
        if (ctx.mode !== "tui") return;
        const ev = event.assistantMessageEvent;
        if (ev.type === "thinking_start") {
            start(ctx);
        } else if (ev.type === "thinking_delta") {
            if (!active) start(ctx);
            state.text += ev.delta;
            bump();
        } else if (ev.type === "thinking_end") {
            stop(ctx);
        }
    });

    pi.on("message_end", (_event, ctx) => stop(ctx));
    pi.on("agent_settled", (_event, ctx) => stop(ctx));

    pi.on("session_shutdown", (_event, ctx) => {
        stop(ctx);
        if (ctx.mode === "tui") {
            ctx.ui.setHiddenThinkingLabel();
        }
    });
}
