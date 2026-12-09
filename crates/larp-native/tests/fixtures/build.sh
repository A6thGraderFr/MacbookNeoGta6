#!/bin/sh
# Rebuilds title.exe from title.c and hello.exe from hello.c: clang, lld-link
# and llvm-dlltool (LLVM 18 or later), no Windows SDK. Run from this directory.
set -eu
cd "$(dirname "$0")"
work=$(mktemp -d)
trap 'rm -rf "$work"' EXIT
llvm-dlltool -m i386:x86-64 -d host.def -l "$work/host.lib"
# The C runtime's DLLs, each with the functions title.c and hello.c import
# from it.
crt_lib() {
    name=$1
    shift
    { echo "LIBRARY $name.dll"; echo EXPORTS; printf '    %s\n' "$@"; } > "$work/$name.def"
    llvm-dlltool -m i386:x86-64 -d "$work/$name.def" -l "$work/$name.lib"
    crt_libs="${crt_libs:-} $work/$name.lib"
}
crt_lib vcruntime140 __C_specific_handler _setjmp longjmp memcpy
crt_lib api-ms-win-crt-heap-l1-1-0 malloc free
crt_lib api-ms-win-crt-string-l1-1-0 strlen strcmp strcpy_s strcat_s
crt_lib api-ms-win-crt-stdio-l1-1-0 __stdio_common_vsprintf __stdio_common_vfprintf __acrt_iob_func
crt_lib api-ms-win-crt-utility-l1-1-0 qsort srand rand
crt_lib api-ms-win-crt-runtime-l1-1-0 _configure_narrow_argv _initialize_narrow_environment __p___argc \
    __p___argv exit _crt_atexit
crt_lib api-ms-win-crt-math-l1-1-0 sqrt
crt_lib api-ms-win-crt-time-l1-1-0 _time64 _gmtime64_s strftime
crt_lib api-ms-win-crt-environment-l1-1-0 getenv
clang --target=x86_64-pc-windows-msvc -O1 -fno-stack-protector -fms-extensions \
    -ffreestanding -fno-builtin -fasync-exceptions -c title.c -o "$work/title.obj"
lld-link /nologo /out:title.exe /entry:entry /subsystem:console /nodefaultlib \
    /dynamicbase /highentropyva /base:0x140000000 /timestamp:0 /noimplib \
    "$work/title.obj" $crt_libs "$work/host.lib"

# hello.exe: a console program that imports only the C runtime.
clang --target=x86_64-pc-windows-msvc -O1 -fno-stack-protector -fms-extensions \
    -ffreestanding -fno-builtin -fasync-exceptions -c hello.c -o "$work/hello.obj"
lld-link /nologo /out:hello.exe /entry:entry /subsystem:console /nodefaultlib \
    /dynamicbase /highentropyva /base:0x140000000 /timestamp:0 /noimplib \
    "$work/hello.obj" $crt_libs
