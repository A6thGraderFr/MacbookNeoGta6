#!/bin/sh
# Rebuilds title.exe, hello.exe, winapi.exe and everything.exe (with
# plugin.dll, extra.dll and refuse.dll) from their C sources: clang,
# lld-link, llvm-dlltool and llvm-rc (LLVM 18 or later), no Windows SDK.
set -eu
cd "$(dirname "$0")"
work=$(mktemp -d)
trap 'rm -rf "$work"' EXIT
llvm-dlltool -m i386:x86-64 -d host.def -l "$work/host.lib"
# The C runtime's DLLs, each with the functions the programs import from it.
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
    __p___argv exit _crt_atexit _beginthreadex _beginthread _endthreadex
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

# winapi.exe: a console program that uses the Windows API (kernel32).
{
    echo "LIBRARY kernel32.dll"
    echo EXPORTS
    grep -o '^K [^(]*' winapi.c | sed 's/.*[ *]\([A-Za-z0-9_]*\)$/    \1/'
} > "$work/kernel32.def"
llvm-dlltool -m i386:x86-64 -d "$work/kernel32.def" -l "$work/kernel32.lib"
clang --target=x86_64-pc-windows-msvc -O1 -fno-stack-protector -fms-extensions \
    -ffreestanding -fno-builtin -fasync-exceptions -c winapi.c -o "$work/winapi.obj"
lld-link /nologo /out:winapi.exe /entry:entry /subsystem:console /nodefaultlib \
    /dynamicbase /highentropyva /base:0x140000000 /timestamp:0 /noimplib \
    "$work/winapi.obj" $crt_libs "$work/kernel32.lib"

# The DLLs: plugin.dll, which everything.exe imports, and extra.dll (and
# refuse.dll, the same source with a DllMain that says no), which it loads.
kernel32_lib() {
    { echo "LIBRARY kernel32.dll"; echo EXPORTS; printf '    %s\n' "$@"; } > "$work/k32-$1.def"
    llvm-dlltool -m i386:x86-64 -d "$work/k32-$1.def" -l "$work/k32-$1.lib"
}
cc() {
    clang --target=x86_64-pc-windows-msvc -O1 -fno-stack-protector -fms-extensions \
        -ffreestanding -fno-builtin "$@"
}
dll() {
    out=$1
    shift
    lld-link /nologo /dll /out:"$out" /entry:DllMain /nodefaultlib /dynamicbase /highentropyva \
        /base:0x180000000 /timestamp:0 /noimplib "$@"
}
{ echo "LIBRARY plugin.dll"; echo EXPORTS; echo "    plugin_version"; echo "    plugin_stats"; } > "$work/plugin.def"
llvm-dlltool -m i386:x86-64 -d "$work/plugin.def" -l "$work/plugin.lib"
kernel32_lib extra DisableThreadLibraryCalls
llvm-rc /nologo /fo "$work/plugin.res" plugin.rc
cc -c plugin.c -o "$work/plugin.obj"
dll plugin.dll "$work/plugin.obj" "$work/plugin.res"
cc -c extra.c -o "$work/extra.obj"
dll extra.dll "$work/extra.obj" "$work/plugin.lib" "$work/k32-extra.lib"
cc -DREFUSE -c extra.c -o "$work/refuse.obj"
dll refuse.dll "$work/refuse.obj" "$work/plugin.lib" "$work/k32-extra.lib"

# everything.exe: the rest of the Windows API, its own DLLs and resources.
{
    echo "LIBRARY kernel32.dll"
    echo EXPORTS
    grep -o '^K [^(]*' everything.c | sed 's/.*[ *]\([A-Za-z0-9_]*\)$/    \1/'
} > "$work/k32-everything.def"
llvm-dlltool -m i386:x86-64 -d "$work/k32-everything.def" -l "$work/k32-everything.lib"
llvm-rc /nologo /fo "$work/everything.res" everything.rc
cc -fasync-exceptions -c everything.c -o "$work/everything.obj"
lld-link /nologo /out:everything.exe /entry:entry /subsystem:console /nodefaultlib \
    /dynamicbase /highentropyva /base:0x140000000 /timestamp:0 /noimplib \
    "$work/everything.obj" "$work/everything.res" $crt_libs "$work/plugin.lib" "$work/k32-everything.lib"
