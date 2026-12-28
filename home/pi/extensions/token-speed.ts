import type { ExtensionAPI } from "@earendil-works/pi-coding-agent";

const STATUS_KEY = "tps";
const UPDATE_INTERVAL_MS = 200;
const CHARS_PER_TOKEN = 4;
const MIN_ELAPSED_MS = 50;

const DELTA_EVENTS = new Set([
    "text_delta",
    "thinking_delta",
    "toolcall_delta",
]);

function formatTps(tokens: number, elapsedMs: number, estimated: boolean): string {
    const tps = tokens / (elapsedMs / 1000);
    return `${estimated ? "~" : ""}${tps.toFixed(1)} tok/s`;
}

export default function (pi: ExtensionAPI) {
    let firstDeltaAt = 0;
    let chars = 0;
    let lastUpdateAt = 0;

    const reset = () => {
        firstDeltaAt = 0;
        chars = 0;
        lastUpdateAt = 0;
    };

    pi.on("session_start", (_event, ctx) => {
        reset();
        ctx.ui.setStatus(STATUS_KEY, undefined);
    });

    pi.on("message_start", (event) => {
        if (event.message.role === "assistant") reset();
    });

    pi.on("message_update", (event, ctx) => {
        const ev = event.assistantMessageEvent;
        if (!DELTA_EVENTS.has(ev.type) || !("delta" in ev)) return;

        const now = Date.now();
        if (firstDeltaAt === 0) firstDeltaAt = now;
        chars += ev.delta.length;

        const elapsedMs = now - firstDeltaAt;
        if (elapsedMs < MIN_ELAPSED_MS || now - lastUpdateAt < UPDATE_INTERVAL_MS) {
            return;
        }
        const reported = ev.partial?.usage?.output ?? 0;
        const tokens = reported > 0 ? reported : chars / CHARS_PER_TOKEN;
        if (tokens <= 0) return;

        lastUpdateAt = now;
        ctx.ui.setStatus(STATUS_KEY, formatTps(tokens, elapsedMs, reported <= 0));
    });

    pi.on("message_end", (event, ctx) => {
        if (event.message.role !== "assistant") return;
        const start = firstDeltaAt;
        const totalChars = chars;
        reset();

        if (start === 0) return;
        const elapsedMs = Date.now() - start;
        if (elapsedMs < MIN_ELAPSED_MS) return;

        const reported = event.message.usage?.output ?? 0;
        const tokens = reported > 0 ? reported : Math.round(totalChars / CHARS_PER_TOKEN);
        if (tokens <= 0) return;

        ctx.ui.setStatus(STATUS_KEY, formatTps(tokens, elapsedMs, reported <= 0));
    });

    pi.on("session_shutdown", (_event, ctx) => {
        reset();
        ctx.ui.setStatus(STATUS_KEY, undefined);
    });
}
