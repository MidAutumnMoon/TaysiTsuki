import type { ToolResultMessage } from "@earendil-works/pi-ai";
import type {
    ContextEditEntryDraft,
    ExtensionAPI,
    ProjectedSessionEntry,
} from "@earendil-works/pi-coding-agent";

const BASH_EDIT_REMINDER_THRESHOLD = 2;
export const EDIT_TOOL_REMINDER =
    "<tool-reminder>Switch back to edit and batch changes per file.</tool-reminder>";

const SHELL_FILE_EDIT_RE = new RegExp(
    [
        String.raw`\bsed\b[^\n;|&]*\s(?:-[Enruvz]*i(?:\.\S+|\b)|--in-place\b)`,
        String.raw`\b(?:perl|ruby)\b[^\n;|&]*\s-[pn]*i(?:\.\S+|\b)`,
        String.raw`\bcat\b[^\n;|&]*(?:<<[^\n;|&]*>|>>?[^\n;|&]*<<)`,
    ].join("|")
);
const SCRIPT_RUNTIME_RE = /\b(?:node|bun|deno|python3?|uv)\b/;
const SCRIPT_FILE_WRITE_RE =
    /\b(?:(?:write|append)File(?:Sync)?|write_(?:text|bytes))\s*\(|\bopen\([^)\n]+,\s*["'][wa][+"']*["']/;

interface ReminderTarget {
    entryId: string;
    content: ToolResultMessage["content"];
}

export function isBashFileEdit(command: string): boolean {
    return (
        SHELL_FILE_EDIT_RE.test(command) ||
        (SCRIPT_RUNTIME_RE.test(command) && SCRIPT_FILE_WRITE_RE.test(command))
    );
}

/** Return a context_edit draft on the latest bash-edit result when trailing edits hit the threshold. */
export function buildReminderContextEdit(
    entries: readonly ProjectedSessionEntry[]
): ContextEditEntryDraft | undefined {
    const latestResultsByCallId = new Map<string, ReminderTarget>();
    let reminderTarget: ReminderTarget | undefined;
    let bashEditCount = 0;

    for (let entryIndex = entries.length - 1; entryIndex >= 0; entryIndex -= 1) {
        const { sourceEntry, messages } = entries[entryIndex];
        for (let messageIndex = messages.length - 1; messageIndex >= 0; messageIndex -= 1) {
            const message = messages[messageIndex];

            if (message.role === "toolResult") {
                if (
                    message.content.some(
                        (block) => block.type === "text" && block.text.includes(EDIT_TOOL_REMINDER)
                    )
                ) {
                    return undefined;
                }
                if (!reminderTarget) {
                    latestResultsByCallId.set(message.toolCallId, {
                        entryId: sourceEntry.id,
                        content: message.content,
                    });
                }
                continue;
            }

            if (message.role !== "assistant") continue;
            if (message.stopReason !== "toolUse") {
                if (!reminderTarget) return undefined;
                continue;
            }

            const toolCalls = message.content.filter((block) => block.type === "toolCall");
            if (
                toolCalls.some((toolCall) => toolCall.name === "edit" || toolCall.name === "write")
            ) {
                return undefined;
            }

            const bashEditCalls = toolCalls.filter(
                (toolCall) =>
                    toolCall.name === "bash" &&
                    typeof toolCall.arguments.command === "string" &&
                    isBashFileEdit(toolCall.arguments.command)
            );
            if (!reminderTarget) {
                const lastBashEditCall = bashEditCalls.at(-1);
                reminderTarget = lastBashEditCall
                    ? latestResultsByCallId.get(lastBashEditCall.id)
                    : undefined;
                if (!reminderTarget) return undefined;
            }

            bashEditCount += bashEditCalls.length;
            if (bashEditCount >= BASH_EDIT_REMINDER_THRESHOLD) {
                return {
                    type: "context_edit",
                    targetId: reminderTarget.entryId,
                    replacement: {
                        content: [
                            ...reminderTarget.content,
                            { type: "text", text: EDIT_TOOL_REMINDER },
                        ],
                    },
                };
            }
        }
    }

    return undefined;
}

export default function editReminder(pi: ExtensionAPI): void {
    pi.on("turn_end", (event) => {
        if (event.outcome !== "completed") return;
        const reminderEdit = buildReminderContextEdit(event.context.contextEntries);
        return reminderEdit ? { entries: [...event.entries, reminderEdit] } : undefined;
    });
}
