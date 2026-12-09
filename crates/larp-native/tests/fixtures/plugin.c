// plugin.dll: a DLL of a program's own, which everything.exe imports (so
// it is loaded before the program starts). It counts what its DllMain is
// told, and keeps a resource of its own. Built by build.sh.

typedef int BOOL;
typedef unsigned long DWORD;
typedef void *HANDLE;

static int attached, static_load, threads_in, threads_out;

BOOL __stdcall DllMain(HANDLE self, DWORD reason, void *reserved) {
    (void)self;
    switch (reason) {
    case 1: // DLL_PROCESS_ATTACH: reserved is non-null for a DLL the program imports
        attached++;
        static_load = reserved != 0;
        break;
    case 2: threads_in++; break;  // DLL_THREAD_ATTACH
    case 3: threads_out++; break; // DLL_THREAD_DETACH
    }
    return 1;
}

__declspec(dllexport) int plugin_version(void) { return 3; }

__declspec(dllexport) void plugin_stats(int out[4]) {
    out[0] = attached;
    out[1] = static_load;
    out[2] = threads_in;
    out[3] = threads_out;
}
