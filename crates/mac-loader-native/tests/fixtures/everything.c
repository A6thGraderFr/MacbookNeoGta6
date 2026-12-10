// everything.exe: a Windows x64 console program that uses the rest of the
// Windows API games lean on: DLLs of its own (imported, loaded, freed),
// resources, waitable timers and APCs, completion ports and overlapped
// files, the thread pool, file mappings, _beginthreadex and thread
// priorities. mac-loader-native's `run` example runs it natively:
//
//     cargo run -p mac-loader-native --example run -- crates/mac-loader-native/tests/fixtures/everything.exe
//
// It imports plugin.dll (beside it) and loads extra.dll and refuse.dll
// itself. Built freestanding by build.sh (clang, lld-link, llvm-rc; no
// Windows SDK). Every line it prints is the same on every run, so the
// tests compare them. It ends through ExitProcess.

typedef unsigned long long size_t;
typedef unsigned long long ULONG_PTR;
typedef __builtin_va_list va_list;
typedef void *HANDLE;
typedef void *HMODULE;
typedef unsigned long DWORD;
typedef int BOOL;
typedef unsigned short WCHAR;
typedef long long LONGLONG;

// --- the C runtime ---
__declspec(dllimport) int __stdio_common_vsprintf(unsigned long long options, char *buffer, size_t size,
                                                  const char *format, void *locale, va_list args);
__declspec(dllimport) int _configure_narrow_argv(int mode);
__declspec(dllimport) ULONG_PTR _beginthreadex(void *security, unsigned stack, unsigned(__stdcall *start)(void *),
                                               void *parameter, unsigned flags, unsigned *id);
__declspec(dllimport) ULONG_PTR _beginthread(void(__cdecl *start)(void *), unsigned stack, void *parameter);
__declspec(dllimport) __declspec(noreturn) void _endthreadex(unsigned code);

// --- plugin.dll, imported ---
__declspec(dllimport) int plugin_version(void);
__declspec(dllimport) void plugin_stats(int out[4]);

// --- kernel32 ---
typedef struct {
    ULONG_PTR internal, internal_high;
    DWORD offset, offset_high;
    HANDLE event;
} OVERLAPPED;
typedef DWORD(__stdcall *THREAD_START)(void *);
typedef void(__stdcall *APC_FN)(ULONG_PTR);
typedef void(__stdcall *TIMER_APC)(void *, DWORD, DWORD);
typedef void(__stdcall *IO_ROUTINE)(DWORD, DWORD, OVERLAPPED *);
typedef void(__stdcall *WAIT_OR_TIMER)(void *, unsigned char);
typedef void(__stdcall *WORK_CB)(void *, void *, void *);
typedef void(__stdcall *WAIT_CB)(void *, void *, void *, DWORD);

#define K __declspec(dllimport)
#define NORETURN __declspec(noreturn)
K HANDLE GetStdHandle(DWORD n);
K BOOL WriteFile(HANDLE h, const void *buf, DWORD n, DWORD *written, OVERLAPPED *overlapped);
K BOOL ReadFile(HANDLE h, void *buf, DWORD n, DWORD *read, OVERLAPPED *overlapped);
K BOOL ReadFileEx(HANDLE h, void *buf, DWORD n, OVERLAPPED *overlapped, IO_ROUTINE routine);
K HANDLE CreateFileA(const char *name, DWORD access, DWORD share, void *sa, DWORD disposition, DWORD flags,
                     HANDLE template_file);
K DWORD GetLastError(void);
K DWORD GetCurrentThreadId(void);
K HANDLE GetCurrentThread(void);
K HANDLE CreateThread(void *attributes, size_t stack, THREAD_START start, void *parameter, DWORD flags, DWORD *id);
K DWORD ResumeThread(HANDLE thread);
K BOOL GetExitCodeThread(HANDLE thread, DWORD *code);
K BOOL SetThreadPriority(HANDLE thread, int priority);
K int GetThreadPriority(HANDLE thread);
K DWORD WaitForSingleObject(HANDLE h, DWORD ms);
K DWORD WaitForSingleObjectEx(HANDLE h, DWORD ms, BOOL alertable);
K DWORD SleepEx(DWORD ms, BOOL alertable);
K void Sleep(DWORD ms);
K BOOL CloseHandle(HANDLE h);
K HANDLE CreateEventA(void *attributes, BOOL manual, BOOL initial, const char *name);
K BOOL SetEvent(HANDLE event);
K DWORD QueueUserAPC(APC_FN function, HANDLE thread, ULONG_PTR data);
K HANDLE CreateWaitableTimerW(void *attributes, BOOL manual, const WCHAR *name);
K BOOL SetWaitableTimer(HANDLE timer, const LONGLONG *due, int period, TIMER_APC routine, void *arg, BOOL resume);
K BOOL CancelWaitableTimer(HANDLE timer);
K HANDLE CreateIoCompletionPort(HANDLE file, HANDLE port, ULONG_PTR key, DWORD threads);
K BOOL GetQueuedCompletionStatus(HANDLE port, DWORD *bytes, ULONG_PTR *key, OVERLAPPED **overlapped, DWORD ms);
K BOOL PostQueuedCompletionStatus(HANDLE port, DWORD bytes, ULONG_PTR key, OVERLAPPED *overlapped);
K void *CreateThreadpoolWork(WORK_CB callback, void *context, void *environment);
K void SubmitThreadpoolWork(void *work);
K void WaitForThreadpoolWorkCallbacks(void *work, BOOL cancel);
K void CloseThreadpoolWork(void *work);
K void *CreateThreadpoolWait(WAIT_CB callback, void *context, void *environment);
K void SetThreadpoolWait(void *wait, HANDLE h, const LONGLONG *timeout);
K void WaitForThreadpoolWaitCallbacks(void *wait, BOOL cancel);
K void CloseThreadpoolWait(void *wait);
K BOOL RegisterWaitForSingleObject(HANDLE *out, HANDLE h, WAIT_OR_TIMER callback, void *context, DWORD ms,
                                   DWORD flags);
K BOOL UnregisterWaitEx(HANDLE wait, HANDLE completion);
K HANDLE CreateFileMappingA(HANDLE file, void *sa, DWORD protect, DWORD size_high, DWORD size_low, const char *name);
K HANDLE OpenFileMappingA(DWORD access, BOOL inherit, const char *name);
K void *MapViewOfFile(HANDLE mapping, DWORD access, DWORD offset_high, DWORD offset_low, size_t size);
K BOOL UnmapViewOfFile(const void *view);
K void *FindResourceA(HMODULE module, const char *name, const char *type);
K void *FindResourceExA(HMODULE module, const char *type, const char *name, unsigned short language);
K void *LoadResource(HMODULE module, void *resource);
K void *LockResource(void *data);
K DWORD SizeofResource(HMODULE module, void *resource);
K HMODULE LoadLibraryA(const char *name);
K HMODULE LoadLibraryExA(const char *name, HANDLE file, DWORD flags);
K BOOL FreeLibrary(HMODULE module);
K void *GetProcAddress(HMODULE module, const char *name);
K HMODULE GetModuleHandleA(const char *name);
K DWORD GetModuleFileNameA(HMODULE module, char *buf, DWORD size);
K NORETURN void ExitProcess(DWORD code);

#define INFINITE 0xffffffff
#define WAIT_TIMEOUT 0x102
#define WAIT_IO_COMPLETION 0xc0
#define GENERIC_READ 0x80000000
#define GENERIC_WRITE 0x40000000
#define CREATE_ALWAYS 2
#define OPEN_EXISTING 3
#define CREATE_SUSPENDED 4
#define FILE_FLAG_OVERLAPPED 0x40000000
#define FILE_FLAG_DELETE_ON_CLOSE 0x04000000
#define INVALID_HANDLE_VALUE ((HANDLE)-1)
#define RT_RCDATA ((const char *)10)

static void say(const char *format, ...) {
    char line[512];
    va_list args;
    __builtin_va_start(args, format);
    int n = __stdio_common_vsprintf(2, line, sizeof line, format, 0, args);
    __builtin_va_end(args);
    DWORD written;
    WriteFile(GetStdHandle((DWORD)-11), line, (DWORD)n, &written, 0);
}

static int ends_with(const char *s, const char *tail) {
    size_t a = 0, b = 0;
    while (s[a]) a++;
    while (tail[b]) b++;
    if (b > a) return 0;
    for (size_t i = 0; i < b; i++)
        if (s[a - b + i] != tail[i]) return 0;
    return 1;
}

static int same(const char *a, const char *b, size_t n) {
    for (size_t i = 0; i < n; i++)
        if (a[i] != b[i]) return 0;
    return 1;
}

// --- DLLs ---
static DWORD __stdcall nothing(void *p) { (void)p; return 0; }

static void dlls(void) {
    int before[4], after[4];
    plugin_stats(before);
    say("plugin.dll (imported): version %d; DllMain told of the process %d time(s), as an import: %s\n",
        plugin_version(), before[0], before[1] ? "yes" : "no");
    HANDLE t = CreateThread(0, 0, nothing, 0, 0, 0);
    WaitForSingleObject(t, INFINITE);
    CloseHandle(t);
    plugin_stats(after);
    say("plugin.dll heard of a thread starting and ending: %d and %d\n", after[2] - before[2], after[3] - before[3]);

    HMODULE extra = LoadLibraryA("extra");
    int (*twice)(int) = (int (*)(int))GetProcAddress(extra, "extra_twice");
    void (*watch)(volatile long *) = (void (*)(volatile long *))GetProcAddress(extra, "extra_watch");
    void *missing = GetProcAddress(extra, "not_there");
    DWORD missing_error = GetLastError();
    char path[260];
    GetModuleFileNameA(extra, path, sizeof path);
    say("extra.dll (LoadLibrary): extra_twice(21) = %d; GetModuleHandle(\"EXTRA.DLL\") finds it: %s; "
        "its file name ends in extra.dll: %s; GetProcAddress(not_there) fails with %lu\n",
        twice ? twice(21) : -1, GetModuleHandleA("EXTRA.DLL") == extra ? "yes" : "no",
        ends_with(path, "extra.dll") ? "yes" : "no", missing ? 0 : missing_error);
    t = CreateThread(0, 0, nothing, 0, 0, 0);
    WaitForSingleObject(t, INFINITE);
    CloseHandle(t);
    volatile long unloaded = 0;
    watch(&unloaded);
    FreeLibrary(extra);
    HMODULE gone = GetModuleHandleA("extra.dll");
    DWORD gone_error = GetLastError();
    say("FreeLibrary(extra.dll): its DllMain heard of it: %s; GetModuleHandle then fails with %lu; "
        "plugin.dll, which it shared, stays: %s\n",
        unloaded ? "yes" : "no", gone ? 0 : gone_error, GetModuleHandleA("plugin.dll") ? "yes" : "no");

    HMODULE refused = LoadLibraryA("refuse.dll");
    DWORD refused_error = GetLastError();
    HMODULE absent = LoadLibraryA("not_there.dll");
    DWORD absent_error = GetLastError();
    say("refuse.dll's DllMain says no: LoadLibrary fails with %lu; a DLL that is not there fails with %lu\n",
        refused ? 0 : refused_error, absent ? 0 : absent_error);
}

// --- resources ---
static const char *resource(HMODULE module, void *found, DWORD *size) {
    *size = SizeofResource(module, found);
    return (const char *)LockResource(LoadResource(module, found));
}

static void resources(void) {
    DWORD n, german_n, id_n;
    const char *english = resource(0, FindResourceA(0, "GREETING", RT_RCDATA), &n);
    const char *german = resource(0, FindResourceExA(0, RT_RCDATA, "GREETING", 0x0407), &german_n);
    void *french = FindResourceExA(0, RT_RCDATA, "greeting", 0x040c);
    DWORD french_error = GetLastError();
    const char *by_id = resource(0, FindResourceA(0, (const char *)101, "text"), &id_n);
    say("resources: GREETING \"%.*s\" (%lu bytes); in German \"%.*s\"; in French: none (%lu); "
        "#101 of type \"text\": \"%.*s\"\n",
        (int)n, english, n, (int)german_n, german, french ? 0 : french_error, (int)id_n, by_id);
    HMODULE data = LoadLibraryExA("plugin.dll", 0, 0x20); // LOAD_LIBRARY_AS_IMAGE_RESOURCE
    DWORD data_n;
    const char *inside = resource(data, FindResourceA(data, "PLUGINDATA", RT_RCDATA), &data_n);
    say("plugin.dll loaded for its resources: handle's low bits %d; PLUGINDATA \"%.*s\"\n",
        (int)((ULONG_PTR)data & 3), (int)data_n, inside);
    FreeLibrary(data);
}

// --- waitable timers and APCs ---
static void *timer_arg;
static void __stdcall on_timer(void *arg, DWORD low, DWORD high) { (void)low, (void)high, timer_arg = arg; }
static DWORD apc_thread;
static void __stdcall on_apc(ULONG_PTR data) { (void)data, apc_thread = GetCurrentThreadId(); }
static DWORD __stdcall wait_alertably(void *never) { return WaitForSingleObjectEx((HANDLE)never, 5000, 1); }

static void timers_and_apcs(void) {
    HANDLE timer = CreateWaitableTimerW(0, 0, 0);
    LONGLONG due = -100000; // 10 ms from now, in 100 ns units
    SetWaitableTimer(timer, &due, 0, on_timer, (void *)7, 0);
    DWORD slept = SleepEx(INFINITE, 1);
    due = -50000;
    SetWaitableTimer(timer, &due, 5, 0, 0, 0);
    int signaled = 0;
    for (int i = 0; i < 3; i++) signaled += WaitForSingleObject(timer, 1000) == 0;
    CancelWaitableTimer(timer);
    CloseHandle(timer);
    say("waitable timer: its routine ran in an alertable SleepEx (%s, argument %d); periodic, signaled %d times\n",
        slept == WAIT_IO_COMPLETION ? "WAIT_IO_COMPLETION" : "?", (int)(ULONG_PTR)timer_arg, signaled);

    HANDLE never = CreateEventA(0, 1, 0, 0);
    DWORD id;
    HANDLE t = CreateThread(0, 0, wait_alertably, never, 0, &id);
    QueueUserAPC(on_apc, t, 1);
    WaitForSingleObject(t, INFINITE);
    DWORD code;
    GetExitCodeThread(t, &code);
    CloseHandle(t);
    CloseHandle(never);
    say("QueueUserAPC to a thread waiting alertably: ran on that thread: %s; its wait returned %s\n",
        apc_thread == id ? "yes" : "no", code == WAIT_IO_COMPLETION ? "WAIT_IO_COMPLETION" : "something else");
}

// --- completion ports and overlapped files ---
static HANDLE port;
static DWORD __stdcall post_keys(void *first) {
    for (ULONG_PTR k = 0; k < 25; k++) PostQueuedCompletionStatus(port, 1, (ULONG_PTR)first + k, 0);
    return 0;
}
static DWORD ex_error = 99, ex_bytes;
static void __stdcall on_read(DWORD error, DWORD bytes, OVERLAPPED *ov) { (void)ov, ex_error = error, ex_bytes = bytes; }

static HANDLE ports_and_files(void) {
    port = CreateIoCompletionPort(INVALID_HANDLE_VALUE, 0, 0, 0);
    HANDLE posters[4];
    for (int i = 0; i < 4; i++) posters[i] = CreateThread(0, 0, post_keys, (void *)(ULONG_PTR)(i * 25), 0, 0);
    ULONG_PTR sum = 0, key;
    DWORD bytes;
    OVERLAPPED *done;
    for (int i = 0; i < 100; i++)
        if (GetQueuedCompletionStatus(port, &bytes, &key, &done, 5000)) sum += key;
    for (int i = 0; i < 4; i++) WaitForSingleObject(posters[i], INFINITE), CloseHandle(posters[i]);

    HANDLE file = CreateFileA("everything.tmp", GENERIC_READ | GENERIC_WRITE, 7, 0, CREATE_ALWAYS,
                              FILE_FLAG_OVERLAPPED | FILE_FLAG_DELETE_ON_CLOSE, 0);
    CreateIoCompletionPort(file, port, 7, 0);
    OVERLAPPED write_ov = {0}, read_ov = {0};
    WriteFile(file, "0123456789", 10, 0, &write_ov);
    char got[8] = {0};
    read_ov.offset = 6;
    ReadFile(file, got, 4, 0, &read_ov);
    ULONG_PTR keys[2] = {0};
    DWORD sizes[2] = {0};
    int ours = 0;
    for (int i = 0; i < 2; i++) {
        GetQueuedCompletionStatus(port, &sizes[i], &keys[i], &done, 1000);
        ours += done == (i ? &read_ov : &write_ov);
    }
    BOOL empty = GetQueuedCompletionStatus(port, &bytes, &key, &done, 0);
    DWORD empty_error = GetLastError();
    say("completion port: 100 packets from 4 threads, keys summing to %llu; an overlapped write and read came back "
        "as packets: key %llu and %llu, %lu and %lu bytes (\"%s\"), their OVERLAPPEDs: %s; empty: %s with %lu\n",
        sum, keys[0], keys[1], sizes[0], sizes[1], got, ours == 2 ? "yes" : "no", empty ? "TRUE" : "FALSE",
        empty_error);

    HANDLE second = CreateFileA("everything.tmp", GENERIC_READ, 7, 0, OPEN_EXISTING, FILE_FLAG_OVERLAPPED, 0);
    OVERLAPPED ex_ov = {0};
    char ex_buf[8] = {0};
    ex_ov.offset = 2;
    ReadFileEx(second, ex_buf, 4, &ex_ov, on_read);
    DWORD slept = SleepEx(INFINITE, 1);
    say("ReadFileEx: its routine ran in SleepEx (%s) with error %lu and %lu bytes (\"%s\")\n",
        slept == WAIT_IO_COMPLETION ? "WAIT_IO_COMPLETION" : "?", ex_error, ex_bytes, ex_buf);
    CloseHandle(second);
    CloseHandle(port);
    return file;
}

// --- the thread pool ---
static volatile long work_count, work_sum, wait_results[2];
static HANDLE pool_done;
static void __stdcall on_work(void *instance, void *context, void *work) {
    (void)instance, (void)context, (void)work;
    long n = __atomic_add_fetch(&work_count, 1, __ATOMIC_SEQ_CST);
    __atomic_add_fetch(&work_sum, n, __ATOMIC_SEQ_CST);
}
static void __stdcall on_wait(void *instance, void *context, void *wait, DWORD result) {
    (void)instance, (void)wait;
    wait_results[(ULONG_PTR)context] = (long)result;
    SetEvent(pool_done);
}
static volatile long registered_fired = -1;
static void __stdcall on_registered(void *context, unsigned char fired) {
    (void)context;
    registered_fired = fired;
    SetEvent(pool_done);
}

static void thread_pool(void) {
    void *work = CreateThreadpoolWork(on_work, 0, 0);
    for (int i = 0; i < 100; i++) SubmitThreadpoolWork(work);
    WaitForThreadpoolWorkCallbacks(work, 0);
    CloseThreadpoolWork(work);

    pool_done = CreateEventA(0, 0, 0, 0);
    HANDLE ready = CreateEventA(0, 1, 0, 0), never = CreateEventA(0, 1, 0, 0);
    void *signaled = CreateThreadpoolWait(on_wait, (void *)0, 0);
    SetThreadpoolWait(signaled, ready, 0);
    SetEvent(ready);
    WaitForSingleObject(pool_done, 5000);
    void *timed = CreateThreadpoolWait(on_wait, (void *)1, 0);
    LONGLONG soon = -100000;
    SetThreadpoolWait(timed, never, &soon);
    WaitForSingleObject(pool_done, 5000);
    WaitForThreadpoolWaitCallbacks(signaled, 0), CloseThreadpoolWait(signaled);
    WaitForThreadpoolWaitCallbacks(timed, 0), CloseThreadpoolWait(timed);

    HANDLE registered;
    RegisterWaitForSingleObject(&registered, never, on_registered, 0, 20, 8); // WT_EXECUTEONLYONCE
    WaitForSingleObject(pool_done, 5000);
    UnregisterWaitEx(registered, INVALID_HANDLE_VALUE);
    say("thread pool: 100 work callbacks, numbered as they ran, sum to %ld; a wait callback saw %s, a timed-out one "
        "%s; RegisterWaitForSingleObject's callback was told it timed out: %s\n",
        work_sum, wait_results[0] == 0 ? "WAIT_OBJECT_0" : "?", wait_results[1] == WAIT_TIMEOUT ? "WAIT_TIMEOUT" : "?",
        registered_fired == 1 ? "yes" : "no");
    CloseHandle(ready), CloseHandle(never), CloseHandle(pool_done);
}

// --- file mappings ---
static void mappings(HANDLE file) {
    HANDLE shared = CreateFileMappingA(INVALID_HANDLE_VALUE, 0, 0x04, 0, 1 << 20, "Local\\larp-everything");
    HANDLE again = OpenFileMappingA(0xf001f, 0, "Local\\larp-everything");
    char *a = (char *)MapViewOfFile(shared, 0xf001f, 0, 0, 0), *b = (char *)MapViewOfFile(again, 0x4, 0, 0x10000, 0);
    a[0x10000 + 3] = 'L';
    void *misaligned = MapViewOfFile(shared, 0x4, 0, 0x1000, 0);
    DWORD misaligned_error = GetLastError();
    HANDLE of_file = CreateFileMappingA(file, 0, 0x02, 0, 0, 0);
    const char *view = (const char *)MapViewOfFile(of_file, 0x4, 0, 0, 0);
    say("file mappings: two views of one named mapping share memory: %s; a view of the file reads \"%.10s\"; "
        "a view at offset 0x1000 fails with %lu\n",
        b[3] == 'L' && a != b ? "yes" : "no", view, misaligned ? 0 : misaligned_error);
    UnmapViewOfFile(a), UnmapViewOfFile(b), UnmapViewOfFile(view);
    CloseHandle(shared), CloseHandle(again), CloseHandle(of_file);
}

// --- _beginthreadex and priorities ---
static void leave(unsigned code) { _endthreadex(code); }
static unsigned __stdcall started(void *p) { (void)p, leave(77); return 0; }
static volatile long plain_ran;
static void __cdecl plain(void *p) { (void)p, plain_ran = 1; }

static void threads(void) {
    unsigned id;
    HANDLE t = (HANDLE)_beginthreadex(0, 0, started, 0, 0, &id);
    WaitForSingleObject(t, INFINITE);
    DWORD code;
    GetExitCodeThread(t, &code);
    CloseHandle(t);
    _beginthread(plain, 0, 0);
    for (int i = 0; i < 5000 && !plain_ran; i++) Sleep(1);
    say("_beginthreadex: ended through _endthreadex(77), exit code %lu; _beginthread's thread ran: %s\n", code,
        plain_ran ? "yes" : "no");

    HANDLE me = GetCurrentThread();
    BOOL high = SetThreadPriority(me, 2);
    int now = GetThreadPriority(me);
    BOOL background = SetThreadPriority(me, 0x10000) && SetThreadPriority(me, 0x20000);
    HANDLE other = CreateThread(0, 0, nothing, 0, CREATE_SUSPENDED, 0);
    BOOL other_background = SetThreadPriority(other, 0x10000);
    DWORD other_error = GetLastError();
    ResumeThread(other), WaitForSingleObject(other, INFINITE), CloseHandle(other);
    BOOL bad = SetThreadPriority(me, 99);
    DWORD bad_error = GetLastError();
    SetThreadPriority(me, 0);
    say("priorities: HIGHEST %s, then GetThreadPriority %d; background mode on and off: %s; for another thread: "
        "%lu; priority 99: %lu\n",
        high ? "set" : "refused", now, background ? "yes" : "no", other_background ? 0 : other_error,
        bad ? 0 : bad_error);
}

int entry(void) {
    _configure_narrow_argv(2);
    say("everything.exe: the rest of the Windows API, natively (DLLs, resources, timers, ports, the pool)\n");
    dlls();
    resources();
    timers_and_apcs();
    HANDLE file = ports_and_files();
    thread_pool();
    mappings(file);
    CloseHandle(file);
    threads();
    say("ExitProcess(0)\n");
    ExitProcess(0);
}
