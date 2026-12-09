// A tiny Windows x64 executable for larp-native's tests: built freestanding
// (no CRT, no Windows headers) by build.sh, checked in as title.exe.
//
// It has what the mapper must handle in a real title: imports from a DLL
// (host.dll, which the tests provide), absolute pointers (base relocations),
// static TLS with a callback, exports, and SEH (__try/__except, through
// __C_specific_handler, which host.dll provides too).

typedef unsigned long long u64;

__declspec(dllimport) int host_add(int a, int b);
__declspec(dllimport) void host_note(const char *text);
// RaiseException's signature: the tests bind it to larp-native's.
__declspec(dllimport) void host_raise(unsigned long code, unsigned long flags, unsigned long count, const u64 *args);

// --- static TLS, as the MSVC CRT's tlssup.c sets it up ---------------------

unsigned int _tls_index = 0;
__attribute__((section(".tls"))) char _tls_start = 0;
__attribute__((section(".tls$ZZZ"))) char _tls_end = 0;

typedef void (*tls_callback)(void *module, unsigned long reason, void *reserved);
__attribute__((section(".CRT$XLA"))) tls_callback __xl_a = 0;
__attribute__((section(".CRT$XLZ"))) tls_callback __xl_z = 0;

struct tls_directory {
    u64 start, end, index, callbacks;
    unsigned int zero_fill, characteristics;
};
const struct tls_directory _tls_used = {
    (u64)&_tls_start, (u64)&_tls_end, (u64)&_tls_index, (u64)(&__xl_a + 1), 0, 0,
};

static unsigned long callback_reasons = 0;
static void on_tls(void *module, unsigned long reason, void *reserved) {
    (void)module;
    (void)reserved;
    callback_reasons = callback_reasons * 10 + reason + 1;
}
__attribute__((section(".CRT$XLB"), used)) tls_callback __xl_b = on_tls;

__declspec(thread) int tls_counter = 0x1234;
__declspec(thread) char tls_zeros[64];

// --- data with absolute pointers -------------------------------------------

static int counter = 5;
int *counter_ptr = &counter;
const char *message = "hello from the title";

// --- exports ----------------------------------------------------------------

__declspec(dllexport) int title_add(int a, int b) { return host_add(a, b) + *counter_ptr; }
__declspec(dllexport) const char *title_message(void) {
    host_note(message);
    return message;
}
__declspec(dllexport) int title_bump(void) { return ++counter; }
__declspec(dllexport) unsigned long title_callback_reasons(void) { return callback_reasons; }

// TLS: each thread sees its own copy, initialised from the template.
__declspec(dllexport) int title_tls_bump(void) { return ++tls_counter; }
__declspec(dllexport) int title_tls_zeros(void) {
    int sum = 0;
    for (int i = 0; i < 64; i++) sum += tls_zeros[i];
    return sum;
}

// SEH: a fault inside __try lands in __except.
__declspec(dllexport) int title_fault(volatile int *where) {
    int result = 1;
    __try {
        *where = 42;
        result = 2;
    } __except (1) {
        result = 3;
    }
    return result;
}

// SEH around a raised exception: the filter takes only 0xE0000001; the
// __finally runs whether the block is left by the exception or normally.
static int finally_count = 0;
static int wanted(unsigned long code) { return code == 0xE0000001; }
__declspec(dllexport) int title_catch(unsigned long code) {
    __try {
        __try {
            u64 args[2] = {code, 7};
            host_raise(code, 0, 2, args);
        } __finally {
            finally_count++;
        }
    } __except (wanted(_exception_code())) {
        return 100 + finally_count;
    }
    return 50 + finally_count;
}

// Takes a callback from the host and calls it: the host's function runs
// with the title's (Windows x64) calling convention.
__declspec(dllexport) u64 title_call(u64 (*callback)(u64, u64, u64, u64, u64, u64), u64 seed) {
    return callback(seed, seed + 1, seed + 2, seed + 3, seed + 4, seed + 5) * 2;
}

int entry(void) { return title_add(1, 2); }
