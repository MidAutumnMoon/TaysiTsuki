import type { ExtensionAPI, ProviderModelConfig } from "@earendil-works/pi-coding-agent";
import { getBuiltinModel } from "@earendil-works/pi-ai/providers/all";

type ChatModelConfig = Extract<ProviderModelConfig, { type?: "chat" }>;

const fromCatalog = (
    {
        provider: _provider,
        baseUrl: _baseUrl,
        headers: _headers,
        api,
        compat,
        ...catalogModel
    }: ReturnType<typeof getBuiltinModel>,
    overrides?: Partial<ChatModelConfig>
): ChatModelConfig => ({
    ...catalogModel,
    // Some upstreams behind magpie reject mixing strict built-in tools with non-strict extension/MCP tools.
    ...(api === "openai-completions" && compat
        ? { compat: { ...compat, supportsStrictMode: false } }
        : {}),
    ...overrides,
});

export default function (pi: ExtensionAPI) {
    pi.registerProvider("magpie", {
        baseUrl: "https://gate.418.im/v1",
        // the gateway is local-only. good enough security. not worth the trouble
        // to encrypt the key
        apiKey: "sk-magpie-key-5f122728d37aa67ccb9740c4068490bc654547e1912c8f55",
        api: "openai-completions",
        models: [
            fromCatalog(getBuiltinModel("deepseek", "deepseek-flash"), {
                id: "group/deepseek-v4.1-flash",
            }),
            fromCatalog(getBuiltinModel("zai", "glm-5.3")),
            fromCatalog(getBuiltinModel("zai", "glm-5.3-flash")),
        ],
    });
}
