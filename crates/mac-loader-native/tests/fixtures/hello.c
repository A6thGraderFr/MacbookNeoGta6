// hello.exe: a small Windows x64 console program, started the way an
// MSVC-built one is (argv and the environment set up through the C
// runtime, then exit(main(...))), that mac-loader-native's `run` example runs
// natively, without Wine:
//
//     cargo run -p mac-loader-native --example run -- crates/mac-loader-native/tests/fixtures/hello.exe
//
// Built freestanding by build.sh (clang, lld-link; no Windows SDK). It
// imports only the C runtime (ucrtbase through the api-ms-win-crt-* DLLs,
// and vcruntime140), which mac-loader-native provides, and uses SEH.

typedef unsigned long long size_t;
typedef long long time64;
typedef __builtin_va_list va_list;
typedef struct file FILE;
struct tm {
    int tm_sec, tm_min, tm_hour, tm_mday, tm_mon, tm_year, tm_wday, tm_yday, tm_isdst;
};

// The compiler references this from code that uses floating point.
int _fltused = 0;

__declspec(dllimport) int _configure_narrow_argv(int mode);
__declspec(dllimport) int _initialize_narrow_environment(void);
__declspec(dllimport) int *__p___argc(void);
__declspec(dllimport) char ***__p___argv(void);
__declspec(dllimport) __declspec(noreturn) void exit(int code);
// atexit is in the CRT's static part, over this.
__declspec(dllimport) int _crt_atexit(void (*function)(void));
__declspec(dllimport) FILE *__acrt_iob_func(unsigned index);
__declspec(dllimport) int __stdio_common_vfprintf(unsigned long long options, FILE *stream, const char *format,
                                                  void *locale, va_list args);
__declspec(dllimport) void *malloc(size_t size);
__declspec(dllimport) void free(void *block);
__declspec(dllimport) int strcpy_s(char *dest, size_t size, const char *src);
__declspec(dllimport) int strcat_s(char *dest, size_t size, const char *src);
__declspec(dllimport) size_t strlen(const char *s);
__declspec(dllimport) int strcmp(const char *a, const char *b);
__declspec(dllimport) void qsort(void *base, size_t n, size_t size, int (*compare)(const void *, const void *));
__declspec(dllimport) double sqrt(double x);
__declspec(dllimport) time64 _time64(time64 *out);
__declspec(dllimport) int _gmtime64_s(struct tm *out, const time64 *time);
__declspec(dllimport) size_t strftime(char *out, size_t size, const char *format, const struct tm *tm);
__declspec(dllimport) char *getenv(const char *name);
__declspec(dllimport) void srand(unsigned seed);
__declspec(dllimport) int rand(void);

// printf as the UCRT's headers define it: a variadic inline over the
// common entry point.
static int print(const char *format, ...) {
    va_list args;
    __builtin_va_start(args, format);
    int result = __stdio_common_vfprintf(4, __acrt_iob_func(1), format, 0, args);
    __builtin_va_end(args);
    return result;
}

static int compare_ints(const void *a, const void *b) {
    int x = *(const int *)a, y = *(const int *)b;
    return (x > y) - (x < y);
}

static void goodbye(void) { print("atexit: goodbye from the Windows side\n"); }

// A write through a null pointer, caught by this program's own __except.
static unsigned long caught_code = 0;
static int catch_a_fault(void) {
    __try {
        *(volatile int *)0 = 1;
        return 0;
    } __except (caught_code = _exception_code(), 1) {
        return 1;
    }
}

int main(int argc, char **argv) {
    // `hello.exe --exit N` only exits with N (the tests' way of checking
    // exit codes).
    if (argc == 3 && strcmp(argv[1], "--exit") == 0) return argv[2][0] - '0';

    print("Hello from a Windows x64 program, running natively: no Wine, no Windows.\n");

    print("argv (%d):", argc);
    for (int i = 0; i < argc; i++) print(" [%s]", argv[i]);
    print("\n");

    int values[] = {42, 7, 19, 3, 88, 1, 64};
    qsort(values, sizeof values / sizeof values[0], sizeof values[0], compare_ints);
    print("qsort with the program's own comparator:");
    for (int i = 0; i < 7; i++) print(" %d", values[i]);
    print("\n");

    char *text = malloc(64);
    strcpy_s(text, 64, "the heap and ");
    strcat_s(text, 64, "the secure string functions");
    print("malloc + strcpy_s + strcat_s: \"%s\" (%zu characters)\n", text, strlen(text));
    free(text);

    print("printf: %I64d | %#llx | %.10f | %e | %ls | %5.1f%%\n", -9000000000LL, 0xdeadbeefULL, sqrt(2.0), 6.02214076e23,
          L"wide text", 99.5);

    srand(1);
    int first = rand(), second = rand();
    print("rand after srand(1): %d %d (the numbers Windows gives)\n", first, second);

    time64 now = _time64(0);
    struct tm tm;
    char when[64];
    _gmtime64_s(&tm, &now);
    strftime(when, sizeof when, "%Y-%m-%d %H:%M:%S UTC", &tm);
    print("time: %s\n", when);

    const char *home = getenv("HOME");
    print("getenv(\"HOME\"): %s\n", home ? home : "(not set)");

    if (catch_a_fault()) print("SEH: __except caught the null-pointer write (exception code %#lx)\n", caught_code);
    else print("SEH: the fault was not caught\n");

    _crt_atexit(goodbye);
    return 0;
}

// What the CRT's mainCRTStartup does, in short.
int entry(void) {
    _configure_narrow_argv(2);
    _initialize_narrow_environment();
    exit(main(*__p___argc(), *__p___argv()));
}
