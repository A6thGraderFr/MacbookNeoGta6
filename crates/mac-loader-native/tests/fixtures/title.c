// A tiny Windows x64 executable for mac-loader-native's tests: built freestanding
// (no CRT, no Windows headers) by build.sh, checked in as title.exe.
//
// It has what the mapper must handle in a real title: imports from a DLL
// (host.dll, which the tests provide), absolute pointers (base relocations),
// static TLS with a callback, exports, SEH (__try/__except, through
// __C_specific_handler), and calls into the C runtime, imported from
// vcruntime140.dll and the api-ms-win-crt-* DLLs as an MSVC-built title
// imports them (mac-loader-native's crt module is bound to them).

typedef unsigned long long u64;

__declspec(dllimport) int host_add(int a, int b);
__declspec(dllimport) void host_note(const char *text);
// RaiseException's signature: the tests bind it to mac-loader-native's.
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

// --- the C runtime ------------------------------------------------------------

typedef unsigned long long size_t;
typedef __builtin_va_list va_list;

// The compiler references this from code that uses floating point; the
// CRT's static part defines it, and this title has none.
int _fltused = 0;

__declspec(dllimport) void *malloc(size_t size);
__declspec(dllimport) void free(void *block);
__declspec(dllimport) size_t strlen(const char *s);
__declspec(dllimport) int strcmp(const char *a, const char *b);
__declspec(dllimport) int strcpy_s(char *dest, size_t size, const char *src);
__declspec(dllimport) void *memcpy(void *dest, const void *src, size_t n);
__declspec(dllimport) void qsort(void *base, size_t n, size_t size, int (*compare)(const void *, const void *));
__declspec(dllimport) int __stdio_common_vsprintf(u64 options, char *buf, size_t count, const char *format,
                                                  void *locale, va_list args);
__declspec(dllimport) __attribute__((returns_twice)) int _setjmp(void *buffer, void *frame);
__declspec(dllimport) __declspec(noreturn) void longjmp(void *buffer, int value);

// snprintf as the UCRT's headers define it: a variadic inline over the
// common entry point (C99 truncation, legacy wide specifiers).
static int title_snprintf(char *buf, size_t count, const char *format, ...) {
    va_list args;
    __builtin_va_start(args, format);
    int result = __stdio_common_vsprintf(2 | 4, buf, count, format, 0, args);
    __builtin_va_end(args);
    return result;
}

__declspec(dllexport) int title_format(char *out, size_t size) {
    return title_snprintf(out, size, "%s %d %.3f %I64x %ls %5.1e", "crt", 42, 2.5, 0xdeadbeefcafeULL, L"wide", 12345.0);
}

static int compare_ints(const void *a, const void *b) {
    int x = *(const int *)a, y = *(const int *)b;
    return (x > y) - (x < y);
}

__declspec(dllexport) void title_sort(int *values, size_t n) { qsort(values, n, sizeof(int), compare_ints); }

// The heap and strings: a copy made on the heap, checked, and freed.
__declspec(dllexport) int title_strings(const char *text) {
    size_t n = strlen(text);
    char *copy = malloc(n + 1);
    if (!copy) return -1;
    memcpy(copy, text, n + 1);
    int same = strcmp(copy, text) == 0;
    char small[4];
    int refused = strcpy_s(small, sizeof small, text); // too long: ERANGE (34)
    free(copy);
    return (int)n * 1000 + same * 100 + refused;
}

// setjmp/longjmp across frames: longjmp unwinds to setjmp's frame, so the
// __finally blocks on the way run (as on Windows).
static struct { __declspec(align(16)) u64 parts[32]; } jump_buffer;
static volatile int jump_finally = 0;

static __declspec(noinline) void jump_deep(int depth) {
    if (depth == 0) longjmp(&jump_buffer, 7);
    __try {
        jump_deep(depth - 1);
    } __finally {
        jump_finally++;
    }
}

__declspec(dllexport) int title_jump(void) {
    jump_finally = 0;
    int value = _setjmp(&jump_buffer, __builtin_frame_address(0));
    if (value == 0) {
        jump_deep(3);
        return -1;
    }
    return value * 100 + jump_finally;
}

int entry(void) { return title_add(1, 2); }
