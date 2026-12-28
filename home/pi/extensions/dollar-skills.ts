import type {
    ExtensionAPI,
    SlashCommandInfo,
} from "@earendil-works/pi-coding-agent";
import { fuzzyFilter } from "@earendil-works/pi-tui";

const SKILL_PREFIX = "skill:";
const DOLLAR_QUERY_RE = /(?<![\w\\$])\$([a-z0-9-]*)$/;
const TERMINATED_DOLLAR_RE = /(?<![\w\\$])\$[a-z0-9-]*[ \t]$/;
const SKILL_TOKEN_RE = /(?<![\w\\$])\$([a-z0-9-]+)(?![\w-])/g;
const SCOPE_TAG: Record<string, string> = { user: "u", project: "p" };

function skillDescription(cmd: SlashCommandInfo): string | undefined {
    if (!cmd.sourceInfo || cmd.sourceInfo.source === "builtin") {
        return cmd.description;
    }
    const tag = SCOPE_TAG[cmd.sourceInfo.scope] ?? "t";
    return cmd.description ? `[${tag}] ${cmd.description}` : `[${tag}]`;
}

export default function (pi: ExtensionAPI) {
    const skillCommands = () =>
        pi
            .getCommands()
            .filter(
                (c) => c.source === "skill" && c.name.startsWith(SKILL_PREFIX),
            );

    pi.on("session_start", (_event, ctx) => {
        if (ctx.mode !== "tui") return;
        ctx.ui.addAutocompleteProvider((current) => ({
            triggerCharacters: ["$"],

            async getSuggestions(lines, cursorLine, cursorCol, options) {
                const before = (lines[cursorLine] ?? "").slice(0, cursorCol);
                const match = before.match(DOLLAR_QUERY_RE);
                if (!match) {
                    if (!options.force && TERMINATED_DOLLAR_RE.test(before)) {
                        return null;
                    }
                    return current.getSuggestions(
                        lines,
                        cursorLine,
                        cursorCol,
                        options,
                    );
                }

                const query = match[1] ?? "";
                const skills = skillCommands();
                const matched = query
                    ? fuzzyFilter(skills, query, (c) =>
                          c.name.slice(SKILL_PREFIX.length),
                      )
                    : skills;
                if (matched.length === 0) return null;

                return {
                    prefix: `$${query}`,
                    items: matched.map((c) => {
                        const label = `$${c.name.slice(SKILL_PREFIX.length)}`;
                        const description = skillDescription(c);
                        return {
                            value: label,
                            label,
                            ...(description && { description }),
                        };
                    }),
                };
            },

            applyCompletion(lines, cursorLine, cursorCol, item, prefix) {
                if (!prefix.startsWith("$")) {
                    return current.applyCompletion(
                        lines,
                        cursorLine,
                        cursorCol,
                        item,
                        prefix,
                    );
                }

                const line = lines[cursorLine] ?? "";
                const before = line.slice(0, cursorCol - prefix.length);
                const after = line.slice(cursorCol);
                const insertion = /^\s/.test(after)
                    ? item.value
                    : `${item.value} `;
                const nextLines = [...lines];
                nextLines[cursorLine] = `${before}${insertion}${after}`;
                return {
                    lines: nextLines,
                    cursorLine,
                    cursorCol: before.length + insertion.length,
                };
            },

            shouldTriggerFileCompletion(lines, cursorLine, cursorCol) {
                const before = (lines[cursorLine] ?? "").slice(0, cursorCol);
                if (DOLLAR_QUERY_RE.test(before)) return true;
                return (
                    current.shouldTriggerFileCompletion?.(
                        lines,
                        cursorLine,
                        cursorCol,
                    ) ?? true
                );
            },
        }));
    });

    pi.on("input", (event) => {
        if (
            event.source === "extension" ||
            event.text.trimStart().startsWith("/")
        ) {
            return { action: "continue" };
        }

        const tokens = [...event.text.matchAll(SKILL_TOKEN_RE)];
        if (tokens.length === 0) return { action: "continue" };

        const skillNames = new Set(
            skillCommands().map((c) => c.name.slice(SKILL_PREFIX.length)),
        );
        for (const [, name] of tokens) {
            if (!name || !skillNames.has(name)) continue;
            const text =
                event.text.trim() === `$${name}`
                    ? `/skill:${name}`
                    : `/skill:${name} ${event.text}`;
            return { action: "transform", text };
        }

        return { action: "continue" };
    });
}
