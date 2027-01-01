import type { ExtensionAPI, ProviderConfig } from "@earendil-works/pi-coding-agent";
import { getBuiltinModel } from "@earendil-works/pi-ai/providers/all";

type ChatModelConfig = Extract<NonNullable<ProviderConfig["models"]>[number], { type?: "chat" }>;

const fromCatalog = (
    id: string,
    {
        provider: _provider,
        baseUrl: _baseUrl,
        headers: _headers,
        api,
        compat,
        ...catalogModel
    }: ReturnType<typeof getBuiltinModel>,
    overrides: Partial<ChatModelConfig> = {}
): ChatModelConfig => ({
    ...catalogModel,
    type: "chat",
    id,
    api: "openai-completions",
    ...(api === "openai-completions" && compat ? { compat } : {}),
    ...overrides,
});

export default function (pi: ExtensionAPI) {
    pi.registerProvider("magpie", {
        baseUrl: "https://gate.418.im/v1",
        // The gateway has local-only access.
        apiKey: "sk-magpie-key-5f122728d37aa67ccb9740c4068490bc654547e1912c8f55",
        api: "openai-completions",
        models: [
            fromCatalog(
                "group/deepseek-v4.1-flash",
                getBuiltinModel("deepseek", "deepseek-flash"),
                {
                    name: "DeepSeek V4.1 Flash",
                    input: ["text", "image"],
                    contextWindow: 1_000_000,
                    cost: {
                        input: 0.3,
                        output: 1.2,
                        cacheRead: 0.006,
                        cacheWrite: 0.3,
                    },
                }
            ),
            fromCatalog("glm-5.3", getBuiltinModel("zai", "glm-5.3"), {
                contextWindow: 1_000_000,
            }),
            fromCatalog("glm-5.3-flash", getBuiltinModel("zai", "glm-5.3-flash")),
        ],
    });
}
