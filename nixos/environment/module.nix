{ lib, pkgs, ... }:

{
    environment.defaultPackages = lib.mkDefault [];

    environment.systemPackages = with pkgs; [
        fd
        ripgrep
        file
        htop
        rsync
        strace
        lsof
    ];

    environment.pathsToLink = [
        "/share/mpv"
    ];

    environment.sessionVariables = {
        GLIBC_TUNABLES = "glibc.malloc.hugetlb=1:glibc.elf.thp=1";
        MALLOC_CONF = "thp:always,metadata_thp:always";
        MIMALLOC_ALLOW_THP = "2";
    };
}
