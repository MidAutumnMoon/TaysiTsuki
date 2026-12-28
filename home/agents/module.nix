{ pkgs, ... }:

{

    home.".agents".live = ./.;
    home.".zcode/AGENTS.md".live = ./AGENTS.md;
    home.".omp/agent/RULES.md".live = ./AGENTS.md;
    home.".pi/agent/APPEND_SYSTEM.md".live = ./AGENTS.md;
    home.".gemini/AGENTS.md".live = ./AGENTS.md;

    packages = with pkgs; [
        tsuki.playwright-cli
    ];

}
