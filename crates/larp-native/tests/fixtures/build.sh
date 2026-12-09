#!/bin/sh
# Rebuilds title.exe from title.c: clang, lld-link and llvm-dlltool (LLVM 18
# or later), no Windows SDK. Run from this directory.
set -eu
cd "$(dirname "$0")"
work=$(mktemp -d)
trap 'rm -rf "$work"' EXIT
llvm-dlltool -m i386:x86-64 -d host.def -l "$work/host.lib"
clang --target=x86_64-pc-windows-msvc -O1 -fno-stack-protector -fms-extensions \
    -ffreestanding -fno-builtin -fasync-exceptions -c title.c -o "$work/title.obj"
lld-link /nologo /out:title.exe /entry:entry /subsystem:console /nodefaultlib \
    /dynamicbase /highentropyva /base:0x140000000 /timestamp:0 /noimplib \
    "$work/title.obj" "$work/host.lib"
