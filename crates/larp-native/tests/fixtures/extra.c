// extra.dll: a DLL everything.exe loads itself (LoadLibrary) and frees.
// It imports plugin.dll, so loading it shares that DLL, and asks not to
// hear of threads. Built with -DREFUSE it is refuse.dll, whose DllMain
// says no. Built by build.sh.

typedef int BOOL;
typedef unsigned long DWORD;
typedef void *HANDLE;

__declspec(dllimport) int plugin_version(void);
__declspec(dllimport) BOOL DisableThreadLibraryCalls(HANDLE module);

static volatile long *watch;

BOOL __stdcall DllMain(HANDLE self, DWORD reason, void *reserved) {
    (void)reserved;
    if (reason == 1) { // DLL_PROCESS_ATTACH
#ifdef REFUSE
        return 0;
#endif
        DisableThreadLibraryCalls(self);
    }
    if (reason == 0 && watch) *watch = 1; // DLL_PROCESS_DETACH
    return 1;
}

__declspec(dllexport) int extra_twice(int x) { return 2 * x + (plugin_version() - 3); }

__declspec(dllexport) void extra_watch(volatile long *flag) { watch = flag; }
