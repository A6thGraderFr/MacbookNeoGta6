// winapi.exe: a Windows x64 console program that leans on the Windows API
// (kernel32) the way games do: threads, critical sections, SRW locks and
// condition variables, events, one-time initialisation, TLS and FLS,
// virtual memory and a fault caught by SEH, heaps, files, modules, text
// conversion and the clocks. mac-loader-native's `run` example runs it natively:
//
//     cargo run -p mac-loader-native --example run -- crates/mac-loader-native/tests/fixtures/winapi.exe
//
// Built freestanding by build.sh (clang, lld-link; no Windows SDK). Every
// line it prints is the same on every run (no ids, no times), so the tests
// compare them. It ends through ExitProcess.

typedef unsigned long long size_t;
typedef unsigned long long ULONG_PTR;
typedef __builtin_va_list va_list;
typedef void *HANDLE;
typedef void *HMODULE;
typedef unsigned long DWORD;
typedef int BOOL;
typedef unsigned short WCHAR;
typedef long long LONGLONG;

int _fltused = 0;
extern char __ImageBase;

// --- the C runtime: only sprintf and the start-up ---
__declspec(dllimport) int __stdio_common_vsprintf(unsigned long long options, char *buffer, size_t size,
                                                  const char *format, void *locale, va_list args);
__declspec(dllimport) int _configure_narrow_argv(int mode);
__declspec(dllimport) int *__p___argc(void);
__declspec(dllimport) char ***__p___argv(void);
__declspec(dllimport) int strcmp(const char *a, const char *b);

// --- kernel32 ---
typedef struct {
    void *debug_info;
    long lock_count, recursion_count;
    HANDLE owning_thread, lock_semaphore;
    ULONG_PTR spin_count;
} CRITICAL_SECTION;
typedef struct { void *p; } SRWLOCK, CONDITION_VARIABLE, INIT_ONCE;
typedef struct {
    unsigned short architecture, reserved;
    DWORD page_size;
    void *minimum_address, *maximum_address;
    ULONG_PTR active_processor_mask;
    DWORD number_of_processors, processor_type, allocation_granularity;
    unsigned short level, revision;
} SYSTEM_INFO;
typedef struct {
    void *base, *allocation_base;
    DWORD allocation_protect;
    unsigned short partition_id;
    size_t region_size;
    DWORD state, protect, type;
} MEMORY_BASIC_INFORMATION;
typedef struct {
    DWORD attributes;
    DWORD times[6];
    DWORD size_high, size_low, reserved0, reserved1;
    char name[260], alternate[14];
} WIN32_FIND_DATAA;
typedef DWORD(__stdcall *THREAD_START)(void *);
typedef BOOL(__stdcall *INIT_ONCE_FN)(INIT_ONCE *, void *, void **);
typedef void(__stdcall *FLS_CALLBACK)(void *);

#define K __declspec(dllimport)
#define NORETURN __declspec(noreturn)
K HANDLE GetStdHandle(DWORD n);
K BOOL WriteFile(HANDLE h, const void *buf, DWORD n, DWORD *written, void *overlapped);
K BOOL ReadFile(HANDLE h, void *buf, DWORD n, DWORD *read, void *overlapped);
K DWORD GetCurrentThreadId(void);
K HANDLE CreateThread(void *attributes, size_t stack, THREAD_START start, void *parameter, DWORD flags, DWORD *id);
K DWORD ResumeThread(HANDLE thread);
K NORETURN void ExitThread(DWORD code);
K BOOL GetExitCodeThread(HANDLE thread, DWORD *code);
K DWORD WaitForSingleObject(HANDLE h, DWORD ms);
K DWORD WaitForMultipleObjects(DWORD n, const HANDLE *handles, BOOL all, DWORD ms);
K BOOL CloseHandle(HANDLE h);
K void InitializeCriticalSection(CRITICAL_SECTION *cs);
K void EnterCriticalSection(CRITICAL_SECTION *cs);
K void LeaveCriticalSection(CRITICAL_SECTION *cs);
K void DeleteCriticalSection(CRITICAL_SECTION *cs);
K void AcquireSRWLockExclusive(SRWLOCK *lock);
K void ReleaseSRWLockExclusive(SRWLOCK *lock);
K BOOL SleepConditionVariableSRW(CONDITION_VARIABLE *cv, SRWLOCK *lock, DWORD ms, DWORD flags);
K void WakeConditionVariable(CONDITION_VARIABLE *cv);
K void WakeAllConditionVariable(CONDITION_VARIABLE *cv);
K BOOL InitOnceExecuteOnce(INIT_ONCE *once, INIT_ONCE_FN fn, void *parameter, void **context);
K HANDLE CreateEventA(void *attributes, BOOL manual, BOOL initial, const char *name);
K BOOL SetEvent(HANDLE event);
K HANDLE CreateSemaphoreA(void *attributes, long initial, long maximum, const char *name);
K BOOL ReleaseSemaphore(HANDLE semaphore, long count, long *previous);
K DWORD TlsAlloc(void);
K void *TlsGetValue(DWORD slot);
K BOOL TlsSetValue(DWORD slot, void *value);
K DWORD FlsAlloc(FLS_CALLBACK callback);
K BOOL FlsSetValue(DWORD slot, void *value);
K void *VirtualAlloc(void *at, size_t size, DWORD type, DWORD protect);
K BOOL VirtualProtect(void *at, size_t size, DWORD protect, DWORD *old);
K size_t VirtualQuery(const void *at, MEMORY_BASIC_INFORMATION *info, size_t length);
K BOOL VirtualFree(void *at, size_t size, DWORD type);
K HANDLE GetProcessHeap(void);
K HANDLE HeapCreate(DWORD options, size_t initial, size_t maximum);
K BOOL HeapDestroy(HANDLE heap);
K void *HeapAlloc(HANDLE heap, DWORD flags, size_t size);
K void *HeapReAlloc(HANDLE heap, DWORD flags, void *p, size_t size);
K size_t HeapSize(HANDLE heap, DWORD flags, const void *p);
K BOOL HeapFree(HANDLE heap, DWORD flags, void *p);
K DWORD GetTempPathA(DWORD size, char *buf);
K HANDLE CreateFileA(const char *name, DWORD access, DWORD share, void *security, DWORD disposition, DWORD flags,
                     HANDLE template_file);
K DWORD SetFilePointer(HANDLE h, long distance, long *high, DWORD method);
K BOOL GetFileSizeEx(HANDLE h, LONGLONG *size);
K DWORD GetFileAttributesA(const char *name);
K HANDLE FindFirstFileA(const char *pattern, WIN32_FIND_DATAA *data);
K BOOL FindNextFileA(HANDLE search, WIN32_FIND_DATAA *data);
K BOOL FindClose(HANDLE search);
K BOOL DeleteFileA(const char *name);
K DWORD GetLastError(void);
K HMODULE GetModuleHandleA(const char *name);
K void *GetProcAddress(HMODULE module, const char *name);
K HMODULE LoadLibraryA(const char *name);
K int MultiByteToWideChar(DWORD cp, DWORD flags, const char *s, int n, WCHAR *out, int size);
K int WideCharToMultiByte(DWORD cp, DWORD flags, const WCHAR *s, int n, char *out, int size, const char *dflt,
                          BOOL *used);
K int CompareStringOrdinal(const WCHAR *a, int na, const WCHAR *b, int nb, BOOL ignore_case);
K void GetSystemInfo(SYSTEM_INFO *info);
K BOOL QueryPerformanceFrequency(LONGLONG *frequency);
K unsigned long long GetTickCount64(void);
K void Sleep(DWORD ms);
K DWORD GetEnvironmentVariableA(const char *name, char *buf, DWORD size);
K BOOL SetEnvironmentVariableA(const char *name, const char *value);
K NORETURN void ExitProcess(DWORD code);

#define INFINITE 0xffffffff
#define WAIT_TIMEOUT 0x102
#define MEM_COMMIT 0x1000
#define MEM_RESERVE 0x2000
#define MEM_RELEASE 0x8000
#define PAGE_READONLY 0x02
#define PAGE_READWRITE 0x04
#define HEAP_ZERO_MEMORY 0x8
#define GENERIC_READ 0x80000000
#define GENERIC_WRITE 0x40000000
#define CREATE_ALWAYS 2
#define CREATE_SUSPENDED 4
#define INVALID_HANDLE_VALUE ((HANDLE)-1)
#define INVALID_FILE_ATTRIBUTES 0xffffffff

// printf, onto the standard output handle through WriteFile.
static void say(const char *format, ...) {
    char line[512];
    va_list args;
    __builtin_va_start(args, format);
    int n = __stdio_common_vsprintf(2, line, sizeof line, format, 0, args);
    __builtin_va_end(args);
    DWORD written;
    WriteFile(GetStdHandle((DWORD)-11), line, (DWORD)n, &written, 0);
}

// --- threads and a critical section ---
static CRITICAL_SECTION counter_lock;
static volatile long counter;

static DWORD __stdcall count_up(void *parameter) {
    long index = (long)(ULONG_PTR)parameter;
    for (int i = 0; i < 10000; i++) {
        EnterCriticalSection(&counter_lock);
        EnterCriticalSection(&counter_lock); // recursion is allowed
        counter = counter + 1;
        LeaveCriticalSection(&counter_lock);
        LeaveCriticalSection(&counter_lock);
    }
    // Odd threads leave through ExitThread, from a frame below their start.
    if (index % 2) ExitThread(100 + index);
    return 100 + index;
}

// --- an SRW lock and a condition variable: a producer and a consumer ---
static SRWLOCK queue_lock;
static CONDITION_VARIABLE queue_changed;
static int queue[8], queue_count, queue_done;

static DWORD __stdcall produce(void *parameter) {
    (void)parameter;
    for (int i = 1; i <= 100; i++) {
        AcquireSRWLockExclusive(&queue_lock);
        while (queue_count == 8) SleepConditionVariableSRW(&queue_changed, &queue_lock, INFINITE, 0);
        queue[queue_count++] = i;
        ReleaseSRWLockExclusive(&queue_lock);
        WakeAllConditionVariable(&queue_changed);
    }
    AcquireSRWLockExclusive(&queue_lock);
    queue_done = 1;
    ReleaseSRWLockExclusive(&queue_lock);
    WakeAllConditionVariable(&queue_changed);
    return 0;
}

// --- events, a semaphore, one-time initialisation ---
static HANDLE go, ready, tickets;
static INIT_ONCE once;
static volatile long init_runs;

static BOOL __stdcall initialise(INIT_ONCE *o, void *parameter, void **context) {
    (void)o, (void)parameter, (void)context;
    init_runs++;
    Sleep(5); // the others wait meanwhile
    return 1;
}

static DWORD __stdcall waiter(void *parameter) {
    (void)parameter;
    WaitForSingleObject(go, INFINITE);
    InitOnceExecuteOnce(&once, initialise, 0, 0);
    WaitForSingleObject(tickets, INFINITE);
    // A semaphore counts every thread (an auto-reset event would hold
    // only one of three signals given at once).
    ReleaseSemaphore(ready, 1, 0);
    return 0;
}

// --- TLS and FLS ---
static DWORD tls_slot, fls_slot;
static volatile ULONG_PTR fls_freed;

static void __stdcall fls_gone(void *value) { fls_freed = (ULONG_PTR)value; }

static DWORD __stdcall tls_thread(void *parameter) {
    (void)parameter;
    TlsSetValue(tls_slot, (void *)222);
    FlsSetValue(fls_slot, (void *)333);
    return (DWORD)(ULONG_PTR)TlsGetValue(tls_slot);
}

// --- SEH over VirtualProtect ---
static unsigned long fault_code;
static int write_read_only(volatile int *p) {
    __try {
        *p = 5;
        return 0;
    } __except (fault_code = _exception_code(), 1) {
        return 1;
    }
}

static int run(void) {
    say("winapi.exe: the Windows API, natively (kernel32 without Windows)\n");
    say("thread id is a multiple of 4: %s\n", GetCurrentThreadId() % 4 == 0 && GetCurrentThreadId() ? "yes" : "no");

    // Threads.
    InitializeCriticalSection(&counter_lock);
    HANDLE threads[4];
    for (int i = 0; i < 4; i++) threads[i] = CreateThread(0, 0, count_up, (void *)(ULONG_PTR)i, CREATE_SUSPENDED, 0);
    for (int i = 0; i < 4; i++) ResumeThread(threads[i]);
    WaitForMultipleObjects(4, threads, 1, INFINITE);
    DWORD codes[4];
    for (int i = 0; i < 4; i++) {
        GetExitCodeThread(threads[i], &codes[i]);
        CloseHandle(threads[i]);
    }
    DeleteCriticalSection(&counter_lock);
    say("threads: 4 x 10000 increments under a critical section = %ld; exit codes %lu %lu %lu %lu\n", counter, codes[0],
        codes[1], codes[2], codes[3]);

    // Producer and consumer.
    HANDLE producer = CreateThread(0, 0, produce, 0, 0, 0);
    int sum = 0, items = 0;
    AcquireSRWLockExclusive(&queue_lock);
    for (;;) {
        while (queue_count == 0 && !queue_done) SleepConditionVariableSRW(&queue_changed, &queue_lock, INFINITE, 0);
        if (queue_count == 0 && queue_done) break;
        sum += queue[--queue_count];
        items++;
        WakeConditionVariable(&queue_changed);
    }
    ReleaseSRWLockExclusive(&queue_lock);
    WaitForSingleObject(producer, INFINITE);
    CloseHandle(producer);
    say("SRW lock + condition variable: consumed %d items, sum %d\n", items, sum);

    // Events, a semaphore, InitOnce.
    go = CreateEventA(0, 1, 0, 0);
    ready = CreateSemaphoreA(0, 0, 3, 0);
    tickets = CreateSemaphoreA(0, 0, 3, 0);
    HANDLE waiters[3];
    for (int i = 0; i < 3; i++) waiters[i] = CreateThread(0, 0, waiter, 0, 0, 0);
    DWORD early = WaitForSingleObject(ready, 20);
    SetEvent(go);
    ReleaseSemaphore(tickets, 3, 0);
    int readies = 0;
    for (int i = 0; i < 3; i++) readies += WaitForSingleObject(ready, INFINITE) == 0;
    WaitForMultipleObjects(3, waiters, 1, INFINITE);
    for (int i = 0; i < 3; i++) CloseHandle(waiters[i]);
    say("events and semaphores: a wait before the signal timed out (%s); %d threads got through; InitOnce ran %ld time(s)\n",
        early == WAIT_TIMEOUT ? "WAIT_TIMEOUT" : "?", readies, init_runs);

    // TLS and FLS.
    tls_slot = TlsAlloc();
    fls_slot = FlsAlloc(fls_gone);
    TlsSetValue(tls_slot, (void *)111);
    HANDLE t = CreateThread(0, 0, tls_thread, 0, 0, 0);
    WaitForSingleObject(t, INFINITE);
    DWORD theirs;
    GetExitCodeThread(t, &theirs);
    CloseHandle(t);
    say("TLS: this thread %llu, the other %lu; FLS callback at its exit got %llu\n",
        (unsigned long long)(ULONG_PTR)TlsGetValue(tls_slot), theirs, (unsigned long long)fls_freed);

    // Virtual memory and SEH.
    char *region = VirtualAlloc(0, 1 << 20, MEM_RESERVE, PAGE_READWRITE);
    char *page = VirtualAlloc(region, 1 << 16, MEM_COMMIT, PAGE_READWRITE);
    page[100] = 42;
    DWORD old;
    VirtualProtect(page, 4096, PAGE_READONLY, &old);
    MEMORY_BASIC_INFORMATION info;
    VirtualQuery(page, &info, sizeof info);
    int caught = write_read_only((volatile int *)page);
    say("VirtualAlloc: reserved 1 MiB, committed 64 KiB, byte %d; read-only page %s (%#lx), region %#zx bytes\n",
        page[100], caught ? "faulted into __except" : "did not fault", fault_code, info.region_size);
    VirtualFree(region, 0, MEM_RELEASE);

    // Heaps.
    HANDLE heap = GetProcessHeap();
    unsigned char *block = HeapAlloc(heap, HEAP_ZERO_MEMORY, 100);
    int zeros = 1;
    for (int i = 0; i < 100; i++) zeros &= block[i] == 0;
    size_t before = HeapSize(heap, 0, block);
    block = HeapReAlloc(heap, 0, block, 1000);
    size_t after = HeapSize(heap, 0, block);
    HeapFree(heap, 0, block);
    HANDLE own = HeapCreate(0, 0, 0);
    for (int i = 0; i < 1000; i++) HeapAlloc(own, 0, 64);
    BOOL destroyed = HeapDestroy(own);
    say("heaps: zeroed %s, HeapSize %zu then %zu after HeapReAlloc; a private heap of 1000 blocks destroyed: %s\n",
        zeros ? "yes" : "no", before, after, destroyed ? "yes" : "no");

    // Files.
    char path[300], pattern[300];
    DWORD dir = GetTempPathA(sizeof path, path);
    char *end = path + dir;
    const char *name = "larp-winapi-test.txt";
    for (const char *s = name; (*end++ = *s++);) {}
    HANDLE file = CreateFileA(path, GENERIC_READ | GENERIC_WRITE, 0, 0, CREATE_ALWAYS, 0, 0);
    DWORD n;
    WriteFile(file, "hello file", 10, &n, 0);
    SetFilePointer(file, 6, 0, 0);
    char got[8] = {0};
    ReadFile(file, got, 4, &n, 0);
    LONGLONG size;
    GetFileSizeEx(file, &size);
    CloseHandle(file);
    for (int i = 0; i < 300 && (pattern[i] = path[i]); i++) {}
    pattern[dir + 12] = '*'; // "larp-winapi-*"
    pattern[dir + 13] = 0;
    WIN32_FIND_DATAA found;
    HANDLE search = FindFirstFileA(pattern, &found);
    int matches = 0, ours = 0;
    if (search != INVALID_HANDLE_VALUE) {
        do {
            matches++;
            ours |= strcmp(found.name, name) == 0 && found.size_low == 10;
        } while (FindNextFileA(search, &found));
        FindClose(search);
    }
    DeleteFileA(path);
    DWORD gone = GetFileAttributesA(path);
    say("files: wrote 10 bytes, read \"%s\" at offset 6, size %lld; FindFirstFile found it: %s; deleted (error %lu)\n",
        got, size, ours ? "yes" : "no", gone == INVALID_FILE_ATTRIBUTES ? GetLastError() : 0);

    // Modules.
    HMODULE self = GetModuleHandleA(0);
    HMODULE kernel32 = GetModuleHandleA("KERNEL32.DLL");
    unsigned long long (*tick)(void) = (unsigned long long (*)(void))GetProcAddress(kernel32, "GetTickCount64");
    HMODULE d3d = LoadLibraryA("d3d12.dll");
    DWORD missing = GetLastError();
    say("modules: GetModuleHandle(NULL) is the image: %s; kernel32 starts with MZ: %s; GetProcAddress works: %s; "
        "LoadLibrary(d3d12.dll) fails with %lu\n",
        self == (HMODULE)&__ImageBase ? "yes" : "no", *(unsigned short *)kernel32 == 0x5a4d ? "yes" : "no",
        tick && tick() > 0 ? "yes" : "no", d3d ? 0 : missing);

    // Text.
    WCHAR wide[16];
    int units = MultiByteToWideChar(65001, 0, "h\xc3\xa9llo", -1, wide, 16);
    char back[16];
    int bytes = WideCharToMultiByte(65001, 0, wide, -1, back, 16, 0, 0);
    WCHAR upper[] = {'A', 'B', 'C', 0}, lower[] = {'a', 'b', 'c', 0};
    say("text: \"h\xc3\xa9llo\" is %d UTF-16 units and %d UTF-8 bytes (NULs counted); ABC vs abc ignoring case: %s\n",
        units, bytes, CompareStringOrdinal(upper, -1, lower, -1, 1) == 2 ? "equal" : "different");

    // The system and the clocks.
    SYSTEM_INFO system;
    GetSystemInfo(&system);
    LONGLONG frequency;
    QueryPerformanceFrequency(&frequency);
    unsigned long long t0 = GetTickCount64();
    Sleep(30);
    unsigned long long slept = GetTickCount64() - t0;
    SetEnvironmentVariableA("LARP_WINAPI", "set by the program");
    char value[64];
    GetEnvironmentVariableA("LARP_WINAPI", value, sizeof value);
    say("system: page %lu, granularity %lu, QPC %lld Hz; Sleep(30) took 30 ms or more: %s; environment: %s\n",
        system.page_size, system.allocation_granularity, frequency, slept >= 25 ? "yes" : "no", value);
    return 0;
}

int entry(void) {
    _configure_narrow_argv(2);
    int argc = *__p___argc();
    char **argv = *__p___argv();
    // `winapi.exe --exit N` ends through ExitProcess(N) at once.
    if (argc == 3 && strcmp(argv[1], "--exit") == 0) ExitProcess((DWORD)(argv[2][0] - '0'));
    int code = run();
    say("ExitProcess(%d)\n", code);
    ExitProcess(code);
}
