import { unlink } from "node:fs/promises";
import { basename } from "node:path";
import type { ExtensionAPI } from "@earendil-works/pi-coding-agent";

export default function (pi: ExtensionAPI) {
    pi.registerCommand("delete", {
        description: "Delete the current session file and start a new session",
        handler: async (_args, ctx) => {
            const sessionFile = ctx.sessionManager.getSessionFile();
            const label =
                pi.getSessionName() ??
                (sessionFile ? basename(sessionFile) : "current session");

            if (!ctx.hasUI) {
                ctx.ui.notify(
                    "Refusing to delete session without confirmation UI",
                    "warning",
                );
                return;
            }
            const ok = await ctx.ui.confirm(
                "Delete session?",
                sessionFile
                    ? `Permanently delete "${label}" and start a new session?`
                    : `No file on disk yet for "${label}". Start a new session?`,
            );
            if (!ok) return;

            await ctx.newSession({
                withSession: async (nextCtx) => {
                    if (!sessionFile) return;
                    try {
                        await unlink(sessionFile);
                        nextCtx.ui.notify(`Deleted ${label}`, "info");
                    } catch (err) {
                        if ((err as NodeJS.ErrnoException).code !== "ENOENT") {
                            nextCtx.ui.notify(
                                `Failed to delete session: ${err}`,
                                "error",
                            );
                        }
                    }
                },
            });
        },
    });
}
