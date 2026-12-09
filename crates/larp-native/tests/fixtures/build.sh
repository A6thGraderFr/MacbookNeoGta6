#!/bin/sh
# Rebuilds title.exe from title.c: clang, lld-link and llvm-dlltool (LLVM 18
# or later), no Windows SDK. Run from this directory.
set -eu
cd "$(dirname "$0")"
work=$(mktemp -d)
trap 'rm -rf "$work"' EXIT
llvm-dlltool -m i386:x86-64 -d host.def -l "$work/host.lib"
# The C runtime's DLLs, each with the functions title.c imports from it.
crt_lib() {
    name=$1
    shift
    { echo "LIBRARY $name.dll"; echo EXPORTS; printf '    %s\n' "$@"; } > "$work/$name.def"
    llvm-dlltool -m i386:x86-64 -d "$work/$name.def" -l "$work/$name.lib"
    crt_libs="${crt_libs:-} $work/$name.lib"
}
crt_lib vcruntime140 __C_specific_handler _setjmp longjmp memcpy
crt_lib api-ms-win-crt-heap-l1-1-0 malloc free
crt_lib api-ms-win-crt-string-l1-1-0 strlen strcmp strcpy_s
crt_lib api-ms-win-crt-stdio-l1-1-0 __stdio_common_vsprintf
crt_lib api-ms-win-crt-utility-l1-1-0 qsort
clang --target=x86_64-pc-windows-msvc -O1 -fno-stack-protector -fms-extensions \
    -ffreestanding -fno-builtin -fasync-exceptions -c title.c -o "$work/title.obj"
lld-link /nologo /out:title.exe /entry:entry /subsystem:console /nodefaultlib \
    /dynamicbase /highentropyva /base:0x140000000 /timestamp:0 /noimplib \
    "$work/title.obj" $crt_libs "$work/host.lib"
