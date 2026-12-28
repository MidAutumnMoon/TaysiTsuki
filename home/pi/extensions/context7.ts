import type {
    ExtensionAPI,
    ExtensionToolContext,
} from "@earendil-works/pi-coding-agent";
import { Type } from "typebox";

const RESOLVE_TOOL = "mcp__context7__resolve_library_id";
const QUERY_TOOL = "mcp__context7__query_docs";

const READ_ONLY_ANNOTATIONS = {
    readOnlyHint: true,
    destructiveHint: false,
    openWorldHint: true,
    idempotentHint: true,
} as const;

async function forward(
    name: string,
    args: unknown,
    signal: AbortSignal | undefined,
    ctx: ExtensionToolContext,
) {
    const out = await ctx.executeTool(name, args, { signal });
    return out.isError ? { ...out.result, isError: true } : out.result;
}

export default function (pi: ExtensionAPI) {
    pi.registerTool({
        name: "resolve_library",
        label: "resolve_library",
        description:
            "Resolve a library name to a Context7 ID. Call before query_docs unless given /org/project. Max 3 calls/question.",
        promptSnippet: "Resolve a library name to a Context7 library ID",
        annotations: READ_ONLY_ANNOTATIONS,
        parameters: Type.Object({
            libraryName: Type.String({
                description: "Official name with punctuation (e.g. Next.js).",
            }),
            query: Type.String({
                description:
                    "Topic used to rank matches (no secrets/proprietary code).",
            }),
        }),
        // Hide raw MCP declarations while keeping them callable via ctx.executeTool().
        prepareLoadout: () => ({
            hiddenDeclarations: [RESOLVE_TOOL, QUERY_TOOL],
        }),
        execute: (_id, params, signal, _onUpdate, ctx) =>
            forward(RESOLVE_TOOL, params, signal, ctx),
    });

    pi.registerTool({
        name: "query_docs",
        label: "query_docs",
        description:
            "Fetch current library/SDK/API/CLI docs from Context7 even when confident; skip concepts, pasted docs, and APIs already in repo. Needs a /org/project ID from resolve_library. One concept per call, max 3 calls/question.",
        promptSnippet: "Fetch library documentation by Context7 ID",
        annotations: READ_ONLY_ANNOTATIONS,
        parameters: Type.Object({
            libraryId: Type.String({
                description: "Exact /org/project ID (no version suffix).",
            }),
            query: Type.String({
                description:
                    "Specific single-topic question (no secrets/proprietary code).",
            }),
            language: Type.Optional(
                Type.String({
                    description: "Code language filter; omit if unknown.",
                }),
            ),
            version: Type.Optional(
                Type.String({
                    description: "Version (e.g. 15.4.3, 14); omit for latest.",
                }),
            ),
        }),
        execute: (_id, params, signal, _onUpdate, ctx) =>
            forward(QUERY_TOOL, params, signal, ctx),
    });
}
