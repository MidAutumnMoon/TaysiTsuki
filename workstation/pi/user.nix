{ pkgs, flakes, ... }:

let
    piHome = ".pi/agent";
    extHome = "${piHome}/extensions";
    piExamples = "${flakes.pi}/packages/coding-agent/examples/extensions";
    example = name: {
        src = pkgs.copyPathToStore "${piExamples}/${name}";
    };
in
{

    home = {
        "${piHome}/settings.json".live = ./settings.json;
        "${piHome}/keybindings.json".live = ./keybindings.json;
        "${piHome}/mcp.json".live = ./mcp.json;

        "${extHome}/magpie.ts".live = ./extensions/magpie.ts;
        "${extHome}/auto-title.ts".live = ./extensions/auto-title.ts;
        "${extHome}/turn-fold".live = ./extensions/turn-fold;
        "${extHome}/edit-reminder".live = ./extensions/edit-reminder;
        "${extHome}/context7.ts".live = ./extensions/context7.ts;
        "${extHome}/delete-session.ts".live = ./extensions/delete-session.ts;
        "${extHome}/token-speed.ts".live = ./extensions/token-speed.ts;
        "${extHome}/dollar-skills.ts".live = ./extensions/dollar-skills.ts;

        "${extHome}/todo.ts" = example "todo.ts";
        "${extHome}/handoff.ts" = example "handoff.ts";
        "${extHome}/questionnaire.ts" = example "questionnaire.ts";
        "${extHome}/notify.ts" = example "notify.ts";

        "${extHome}/pi-powerline-footer".src = pkgs.tsuki.pi-powerline-footer;
        "${extHome}/jobs".live = ./extensions/jobs;
        "${extHome}/pi-subagents-lite".src = pkgs.tsuki.pi-subagents-lite;
    };

}
