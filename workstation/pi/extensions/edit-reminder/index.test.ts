import assert from "node:assert/strict";
import { describe, it } from "node:test";
import type { JsonObject } from "@earendil-works/pi-ai";
import type { ProjectedSessionEntry } from "@earendil-works/pi-coding-agent";
import { buildReminderContextEdit, EDIT_TOOL_REMINDER, isBashFileEdit } from "./index.ts";

interface ToolCallSpec {
    name: string;
    arguments: JsonObject;
}

function createTurnEntries(
    turnLabel: string,
    toolCalls: ToolCallSpec[],
    options: {
        stopReason?: "toolUse" | "stop" | "aborted" | "error" | "length";
        resultText?: string;
    } = {}
): ProjectedSessionEntry[] {
    const stopReason = options.stopReason ?? "toolUse";
    const resultText = options.resultText ?? "ok";
    const assistantEntry = {
        sourceEntry: { id: `${turnLabel}-assistant` },
        messages: [
            {
                role: "assistant",
                stopReason,
                content: toolCalls.map((toolCall, index) => ({
                    type: "toolCall" as const,
                    id: `${turnLabel}-call-${index}`,
                    name: toolCall.name,
                    arguments: toolCall.arguments,
                })),
            },
        ],
    } as unknown as ProjectedSessionEntry;

    const toolEntries = toolCalls.map(
        (toolCall, index) =>
            ({
                sourceEntry: { id: `${turnLabel}-result-${index}` },
                messages: [
                    {
                        role: "toolResult",
                        toolCallId: `${turnLabel}-call-${index}`,
                        toolName: toolCall.name,
                        content: [{ type: "text", text: resultText }],
                        isError: false,
                    },
                ],
            }) as unknown as ProjectedSessionEntry
    );

    return [assistantEntry, ...toolEntries];
}

describe("isBashFileEdit", () => {
    it("matches inline file edits and ignores non-edit commands", () => {
        const cases: Array<[string, boolean]> = [
            [
                "node - <<'EOF'\nconst fs = require('fs');\nfs.writeFileSync('scripts/theme.js', text);\nEOF",
                true,
            ],
            ["sed -i 's/a/b/' file.ts", true],
            ["sed -Ei 's/a/b/' file.ts", true],
            ["sed --in-place 's/a/b/' file.ts", true],
            ["perl -pi -e 's/a/b/' file.ts", true],
            ["python3 -c \"Path('a').write_text('x')\"", true],
            ["uv run python -c \"open('a.py', 'w').write('x')\"", true],
            ["cat <<'EOF' > src/a.ts\nexport const x = 1;\nEOF", true],
            ["sed -n '1,20p' file.ts | rg -i key", false],
            ["perl -Ilib script.pl", false],
            ['node -e "console.log(1)"', false],
            ['rg "writeFileSync(" extensions/', false],
            ["cargo test > /tmp/test.log 2>&1", false],
        ];

        for (const [command, expected] of cases) {
            assert.equal(isBashFileEdit(command), expected, command);
        }
    });
});

describe("buildReminderContextEdit", () => {
    const bashEditCall: ToolCallSpec = {
        name: "bash",
        arguments: { command: "sed -i 's/a/b/' file.ts" },
    };
    const readOnlyBashCall: ToolCallSpec = {
        name: "bash",
        arguments: { command: "rg -n foo src/" },
    };

    it("targets the latest bash-edit result across read-only and parallel turns", () => {
        const crossTurn = buildReminderContextEdit([
            ...createTurnEntries("first-edit", [bashEditCall]),
            ...createTurnEntries("search", [readOnlyBashCall]),
            ...createTurnEntries("second-edit", [bashEditCall]),
        ]);
        assert.deepEqual(crossTurn, {
            type: "context_edit",
            targetId: "second-edit-result-0",
            replacement: {
                content: [
                    { type: "text", text: "ok" },
                    { type: "text", text: EDIT_TOOL_REMINDER },
                ],
            },
        });

        const parallel = buildReminderContextEdit(
            createTurnEntries("parallel", [bashEditCall, readOnlyBashCall, bashEditCall])
        );
        assert.equal(parallel?.targetId, "parallel-result-2");
    });

    it("skips below threshold, trailing non-edit turns, reminders, file tools, and non-toolUse stops", () => {
        assert.equal(
            buildReminderContextEdit(createTurnEntries("single", [bashEditCall])),
            undefined
        );
        assert.equal(
            buildReminderContextEdit([
                ...createTurnEntries("first-edit", [bashEditCall]),
                ...createTurnEntries("second-edit", [bashEditCall]),
                ...createTurnEntries("trailing-search", [readOnlyBashCall]),
            ]),
            undefined
        );
        assert.equal(
            buildReminderContextEdit([
                ...createTurnEntries("reminded", [bashEditCall], {
                    resultText: `ok\n${EDIT_TOOL_REMINDER}`,
                }),
                ...createTurnEntries("next-edit", [bashEditCall]),
            ]),
            undefined
        );
        for (const fileTool of ["edit", "write"] as const) {
            assert.equal(
                buildReminderContextEdit([
                    ...createTurnEntries("before-file-tool", [bashEditCall]),
                    ...createTurnEntries("file-tool", [{ name: fileTool, arguments: {} }]),
                    ...createTurnEntries("after-file-tool", [bashEditCall]),
                ]),
                undefined
            );
            assert.equal(
                buildReminderContextEdit([
                    ...createTurnEntries("prior-edit", [bashEditCall]),
                    ...createTurnEntries("mixed-turn", [
                        bashEditCall,
                        { name: fileTool, arguments: {} },
                    ]),
                ]),
                undefined
            );
        }
        for (const stopReason of ["stop", "aborted", "error", "length"] as const) {
            assert.equal(
                buildReminderContextEdit([
                    ...createTurnEntries("prior-edit", [bashEditCall]),
                    ...createTurnEntries("incomplete-turn", [bashEditCall], { stopReason }),
                ]),
                undefined
            );
        }
    });
});
