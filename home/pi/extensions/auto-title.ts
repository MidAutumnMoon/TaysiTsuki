import type { ExtensionAPI } from "@earendil-works/pi-coding-agent";

const TITLE_MODEL = { provider: "magpie", id: "glm-5.3-flash" } as const;

const SYSTEM_PROMPT =
    "Summarize the user's request into a concise 3-6 word session title. Return only the title, with no quotes or trailing punctuation.";

function cleanTitle(raw: string): string {
    return raw
        .replace(/^["'`]+|["'`]+$/g, "")
        .replace(/[.!?]+$/g, "")
        .replace(/\s+/g, " ")
        .trim()
        .slice(0, 80);
}

export default function (pi: ExtensionAPI) {
    let pending = false;

    pi.on("session_start", () => {
        pending = false;
    });

    pi.on("before_agent_start", (event, ctx) => {
        if (event.messageType !== "user" || pending || pi.getSessionName()) {
            return;
        }
        const prompt = event.prompt.trim();
        if (!prompt) {
            return;
        }
        const model =
            ctx.modelRegistry.find(TITLE_MODEL.provider, TITLE_MODEL.id) ??
            ctx.model;
        if (!model || !ctx.modelRegistry.hasConfiguredAuth(model)) {
            return;
        }

        const sessionId = ctx.sessionManager.getSessionId();
        pending = true;

        void (async () => {
            try {
                const res = await ctx.modelRegistry.complete(
                    model,
                    {
                        systemPrompt: SYSTEM_PROMPT,
                        messages: [
                            {
                                role: "user",
                                content: prompt.slice(0, 1000),
                                timestamp: Date.now(),
                            },
                        ],
                    },
                    { maxTokens: 64 },
                );
                if (
                    res.stopReason !== "stop" ||
                    pi.getSessionName() ||
                    ctx.sessionManager.getSessionId() !== sessionId
                ) {
                    return;
                }
                const text = res.content
                    .filter((part) => part.type === "text")
                    .map((part) => part.text)
                    .join(" ");
                const title = cleanTitle(text);
                if (title) {
                    pi.setSessionName(title);
                }
            } catch {
                // Title generation is best-effort; ignore failures.
            } finally {
                pending = false;
            }
        })();
    });
}
