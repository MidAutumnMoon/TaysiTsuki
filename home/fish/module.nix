{ pkgs, ... }:

{

    packages = [ pkgs.fish ];

    xdg.config."fish/functions".live = ./functions;
    xdg.config."fish/conf.d".live = ./conf.d;

}
