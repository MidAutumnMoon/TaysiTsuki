{ pkgs, flakes, ... }:

let
    piExamples = "${flakes.pi}/packages/coding-agent/examples/extensions";
in
{

    home = {
        ".pi/agent/settings.json".live = ./settings.json;
        ".pi/agent/keybindings.json".live = ./keybindings.json;
        ".pi/agent/mcp.json".live = ./mcp.json;

        ".pi/agent/extensions/magpie.ts".live = ./extensions/magpie.ts;
        ".pi/agent/extensions/auto-title.ts".live = ./extensions/auto-title.ts;
        ".pi/agent/extensions/thinking-preview.ts".live =
            ./extensions/thinking-preview.ts;
        ".pi/agent/extensions/todo.ts".src =
            pkgs.copyPathToStore "${piExamples}/todo.ts";
        ".pi/agent/extensions/handoff.ts".src =
            pkgs.copyPathToStore "${piExamples}/handoff.ts";
        ".pi/agent/extensions/questionnaire.ts".src =
            pkgs.copyPathToStore "${piExamples}/questionnaire.ts";
        ".pi/agent/extensions/notify.ts".src =
            pkgs.copyPathToStore "${piExamples}/notify.ts";
        ".pi/agent/extensions/pi-powerline-footer".src =
            pkgs.tsuki.pi-powerline-footer;
        ".pi/agent/extensions/pi-bg-tasks".src =
            "${pkgs.tsuki.pi-bg-tasks}/extensions/bg-tasks";
        ".pi/agent/extensions/pi-subagents-lite".src =
            pkgs.tsuki.pi-subagents-lite;
    };

}
