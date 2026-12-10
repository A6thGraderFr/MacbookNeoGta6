//! `math.h`: the host's libm under the Windows convention, and the
//! classification helpers the UCRT's headers inline calls to (`_dclass`,
//! `_dsign`, `_dtest`, `_dpcomp`). `long` results are 32 bits.

use super::errno::EDOM;
use super::{Table, set_errno};

mod host {
    unsafe extern "C" {
        pub fn acos(x: f64) -> f64;
        pub fn asin(x: f64) -> f64;
        pub fn atan(x: f64) -> f64;
        pub fn atan2(y: f64, x: f64) -> f64;
        pub fn cos(x: f64) -> f64;
        pub fn sin(x: f64) -> f64;
        pub fn tan(x: f64) -> f64;
        pub fn cosh(x: f64) -> f64;
        pub fn sinh(x: f64) -> f64;
        pub fn tanh(x: f64) -> f64;
        pub fn acosh(x: f64) -> f64;
        pub fn asinh(x: f64) -> f64;
        pub fn atanh(x: f64) -> f64;
        pub fn exp(x: f64) -> f64;
        pub fn exp2(x: f64) -> f64;
        pub fn expm1(x: f64) -> f64;
        pub fn log(x: f64) -> f64;
        pub fn log10(x: f64) -> f64;
        pub fn log1p(x: f64) -> f64;
        pub fn log2(x: f64) -> f64;
        pub fn logb(x: f64) -> f64;
        pub fn pow(x: f64, y: f64) -> f64;
        pub fn sqrt(x: f64) -> f64;
        pub fn cbrt(x: f64) -> f64;
        pub fn hypot(x: f64, y: f64) -> f64;
        pub fn fabs(x: f64) -> f64;
        pub fn ceil(x: f64) -> f64;
        pub fn floor(x: f64) -> f64;
        pub fn fmod(x: f64, y: f64) -> f64;
        pub fn modf(x: f64, i: *mut f64) -> f64;
        pub fn frexp(x: f64, e: *mut i32) -> f64;
        pub fn ldexp(x: f64, e: i32) -> f64;
        pub fn round(x: f64) -> f64;
        pub fn trunc(x: f64) -> f64;
        pub fn nearbyint(x: f64) -> f64;
        pub fn rint(x: f64) -> f64;
        pub fn copysign(x: f64, y: f64) -> f64;
        pub fn fmin(x: f64, y: f64) -> f64;
        pub fn fmax(x: f64, y: f64) -> f64;
        pub fn fdim(x: f64, y: f64) -> f64;
        pub fn fma(x: f64, y: f64, z: f64) -> f64;
        pub fn erf(x: f64) -> f64;
        pub fn erfc(x: f64) -> f64;
        pub fn tgamma(x: f64) -> f64;
        pub fn lgamma(x: f64) -> f64;
        pub fn remainder(x: f64, y: f64) -> f64;
        pub fn remquo(x: f64, y: f64, q: *mut i32) -> f64;
        pub fn scalbn(x: f64, n: i32) -> f64;
        pub fn ilogb(x: f64) -> i32;
        pub fn nextafter(x: f64, y: f64) -> f64;

        pub fn acosf(x: f32) -> f32;
        pub fn asinf(x: f32) -> f32;
        pub fn atanf(x: f32) -> f32;
        pub fn atan2f(y: f32, x: f32) -> f32;
        pub fn cosf(x: f32) -> f32;
        pub fn sinf(x: f32) -> f32;
        pub fn tanf(x: f32) -> f32;
        pub fn coshf(x: f32) -> f32;
        pub fn sinhf(x: f32) -> f32;
        pub fn tanhf(x: f32) -> f32;
        pub fn acoshf(x: f32) -> f32;
        pub fn asinhf(x: f32) -> f32;
        pub fn atanhf(x: f32) -> f32;
        pub fn expf(x: f32) -> f32;
        pub fn exp2f(x: f32) -> f32;
        pub fn expm1f(x: f32) -> f32;
        pub fn logf(x: f32) -> f32;
        pub fn log10f(x: f32) -> f32;
        pub fn log1pf(x: f32) -> f32;
        pub fn log2f(x: f32) -> f32;
        pub fn logbf(x: f32) -> f32;
        pub fn powf(x: f32, y: f32) -> f32;
        pub fn sqrtf(x: f32) -> f32;
        pub fn cbrtf(x: f32) -> f32;
        pub fn hypotf(x: f32, y: f32) -> f32;
        pub fn fabsf(x: f32) -> f32;
        pub fn ceilf(x: f32) -> f32;
        pub fn floorf(x: f32) -> f32;
        pub fn fmodf(x: f32, y: f32) -> f32;
        pub fn modff(x: f32, i: *mut f32) -> f32;
        pub fn frexpf(x: f32, e: *mut i32) -> f32;
        pub fn ldexpf(x: f32, e: i32) -> f32;
        pub fn roundf(x: f32) -> f32;
        pub fn truncf(x: f32) -> f32;
        pub fn nearbyintf(x: f32) -> f32;
        pub fn rintf(x: f32) -> f32;
        pub fn copysignf(x: f32, y: f32) -> f32;
        pub fn fminf(x: f32, y: f32) -> f32;
        pub fn fmaxf(x: f32, y: f32) -> f32;
        pub fn fdimf(x: f32, y: f32) -> f32;
        pub fn fmaf(x: f32, y: f32, z: f32) -> f32;
        pub fn erff(x: f32) -> f32;
        pub fn erfcf(x: f32) -> f32;
        pub fn tgammaf(x: f32) -> f32;
        pub fn lgammaf(x: f32) -> f32;
        pub fn remainderf(x: f32, y: f32) -> f32;
        pub fn remquof(x: f32, y: f32, q: *mut i32) -> f32;
        pub fn scalbnf(x: f32, n: i32) -> f32;
        pub fn ilogbf(x: f32) -> i32;
        pub fn nextafterf(x: f32, y: f32) -> f32;
    }
}

/// Wrappers with the same signature as the host function.
macro_rules! wrap {
    ($t:ident: $( $name:ident ( $($arg:ident : $ty:ty),* ) -> $ret:ty ),* $(,)?) => {
        $(
            unsafe extern "win64" fn $name($($arg: $ty),*) -> $ret {
                // SAFETY: the host's libm, same arguments.
                unsafe { host::$name($($arg),*) }
            }
            $t.insert(stringify!($name), $name as *const () as usize);
        )*
    };
}

// --- Windows' own -----------------------------------------------------------

/// `FP_*` as Windows numbers them.
const FP_INFINITE: i16 = 1;
const FP_NAN: i16 = 2;
const FP_NORMAL: i16 = -1;
const FP_SUBNORMAL: i16 = -2;
const FP_ZERO: i16 = 0;

fn class64(x: f64) -> i16 {
    match x.classify() {
        std::num::FpCategory::Infinite => FP_INFINITE,
        std::num::FpCategory::Nan => FP_NAN,
        std::num::FpCategory::Normal => FP_NORMAL,
        std::num::FpCategory::Subnormal => FP_SUBNORMAL,
        std::num::FpCategory::Zero => FP_ZERO,
    }
}

unsafe extern "win64" fn _dclass(x: f64) -> i16 {
    class64(x)
}

unsafe extern "win64" fn _fdclass(x: f32) -> i16 {
    class64(f64::from(x))
}

unsafe extern "win64" fn _dsign(x: f64) -> i32 {
    if x.is_sign_negative() { 0x8000 } else { 0 }
}

unsafe extern "win64" fn _fdsign(x: f32) -> i32 {
    if x.is_sign_negative() { 0x8000 } else { 0 }
}

unsafe extern "win64" fn _dtest(x: *const f64) -> i16 {
    // SAFETY: the title's number.
    class64(unsafe { *x })
}

unsafe extern "win64" fn _fdtest(x: *const f32) -> i16 {
    // SAFETY: the title's number.
    class64(f64::from(unsafe { *x }))
}

/// `_dpcomp`: `_FP_LT` 1, `_FP_EQ` 2, `_FP_GT` 4, 0 if unordered.
unsafe extern "win64" fn _dpcomp(x: f64, y: f64) -> i32 {
    match x.partial_cmp(&y) {
        Some(std::cmp::Ordering::Less) => 1,
        Some(std::cmp::Ordering::Equal) => 2,
        Some(std::cmp::Ordering::Greater) => 4,
        None => 0,
    }
}

unsafe extern "win64" fn _fdpcomp(x: f32, y: f32) -> i32 {
    // SAFETY: plain arithmetic.
    unsafe { _dpcomp(f64::from(x), f64::from(y)) }
}

unsafe extern "win64" fn _isnan(x: f64) -> i32 {
    i32::from(x.is_nan())
}

unsafe extern "win64" fn _isnanf(x: f32) -> i32 {
    i32::from(x.is_nan())
}

unsafe extern "win64" fn _finite(x: f64) -> i32 {
    i32::from(x.is_finite())
}

unsafe extern "win64" fn _finitef(x: f32) -> i32 {
    i32::from(x.is_finite())
}

/// `_fpclass`: `_FPCLASS_*` bits.
unsafe extern "win64" fn _fpclass(x: f64) -> i32 {
    let neg = x.is_sign_negative();
    match x.classify() {
        std::num::FpCategory::Nan => {
            if x.to_bits() & (1 << 51) != 0 { 0x0002 } else { 0x0001 } // QNAN / SNAN
        }
        std::num::FpCategory::Infinite => {
            if neg { 0x0004 } else { 0x0200 }
        }
        std::num::FpCategory::Normal => {
            if neg { 0x0008 } else { 0x0100 }
        }
        std::num::FpCategory::Subnormal => {
            if neg { 0x0010 } else { 0x0080 }
        }
        std::num::FpCategory::Zero => {
            if neg { 0x0020 } else { 0x0040 }
        }
    }
}

unsafe extern "win64" fn _fpclassf(x: f32) -> i32 {
    // SAFETY: plain arithmetic.
    unsafe { _fpclass(f64::from(x)) }
}

unsafe extern "win64" fn _chgsign(x: f64) -> f64 {
    -x
}

unsafe extern "win64" fn _chgsignf(x: f32) -> f32 {
    -x
}

unsafe extern "win64" fn _logb(x: f64) -> f64 {
    // SAFETY: the host's libm.
    unsafe { host::logb(x) }
}

unsafe extern "win64" fn _scalb(x: f64, n: i32) -> f64 {
    // SAFETY: the host's libm.
    unsafe { host::scalbn(x, n) }
}

unsafe extern "win64" fn scalbln(x: f64, n: i32) -> f64 {
    // SAFETY: the host's libm; `long` is 32 bits.
    unsafe { host::scalbn(x, n) }
}

unsafe extern "win64" fn scalblnf(x: f32, n: i32) -> f32 {
    // SAFETY: the host's libm; `long` is 32 bits.
    unsafe { host::scalbnf(x, n) }
}

/// `lround`/`lrint` and friends: Windows' `long` is 32 bits; out of range
/// is a domain error with an unspecified result.
fn to_long(x: f64) -> i32 {
    if x.is_nan() || x < f64::from(i32::MIN) || x > f64::from(i32::MAX) {
        set_errno(EDOM);
        return i32::MIN;
    }
    x as i32
}

fn to_llong(x: f64) -> i64 {
    const LIMIT: f64 = -(i64::MIN as f64); // 2^63, exactly
    if x.is_nan() || x < -LIMIT || x >= LIMIT {
        set_errno(EDOM);
        return i64::MIN;
    }
    x as i64
}

unsafe extern "win64" fn lround(x: f64) -> i32 {
    // SAFETY: the host's libm.
    to_long(unsafe { host::round(x) })
}

unsafe extern "win64" fn lroundf(x: f32) -> i32 {
    // SAFETY: the host's libm.
    to_long(f64::from(unsafe { host::roundf(x) }))
}

unsafe extern "win64" fn llround(x: f64) -> i64 {
    // SAFETY: the host's libm.
    to_llong(unsafe { host::round(x) })
}

unsafe extern "win64" fn llroundf(x: f32) -> i64 {
    // SAFETY: the host's libm.
    to_llong(f64::from(unsafe { host::roundf(x) }))
}

unsafe extern "win64" fn lrint(x: f64) -> i32 {
    // SAFETY: the host's libm.
    to_long(unsafe { host::rint(x) })
}

unsafe extern "win64" fn lrintf(x: f32) -> i32 {
    // SAFETY: the host's libm.
    to_long(f64::from(unsafe { host::rintf(x) }))
}

unsafe extern "win64" fn llrint(x: f64) -> i64 {
    // SAFETY: the host's libm.
    to_llong(unsafe { host::rint(x) })
}

unsafe extern "win64" fn llrintf(x: f32) -> i64 {
    // SAFETY: the host's libm.
    to_llong(f64::from(unsafe { host::rintf(x) }))
}

unsafe extern "win64" fn nan(_tag: *const u8) -> f64 {
    f64::NAN
}

unsafe extern "win64" fn nanf(_tag: *const u8) -> f32 {
    f32::NAN
}

unsafe extern "win64" fn nexttoward(x: f64, y: f64) -> f64 {
    // SAFETY: the host's libm (`long double` is `double` on Windows).
    unsafe { host::nextafter(x, y) }
}

unsafe extern "win64" fn nexttowardf(x: f32, y: f64) -> f32 {
    if f64::from(x) == y {
        return y as f32;
    }
    let toward = if y > f64::from(x) { f32::INFINITY } else { f32::NEG_INFINITY };
    // SAFETY: the host's libm.
    unsafe { host::nextafterf(x, toward) }
}

/// `abs`, `labs` and friends; `div` and `ldiv` (32-bit) return in `rax`.
unsafe extern "win64" fn abs(x: i32) -> i32 {
    x.wrapping_abs()
}

unsafe extern "win64" fn llabs(x: i64) -> i64 {
    x.wrapping_abs()
}

#[repr(C)]
struct Div {
    quot: i32,
    rem: i32,
}

#[repr(C)]
struct LlDiv {
    quot: i64,
    rem: i64,
}

unsafe extern "win64" fn div(a: i32, b: i32) -> Div {
    Div { quot: a.wrapping_div(b), rem: a.wrapping_rem(b) }
}

unsafe extern "win64" fn lldiv(a: i64, b: i64) -> LlDiv {
    LlDiv { quot: a.wrapping_div(b), rem: a.wrapping_rem(b) }
}

unsafe extern "win64" fn _byteswap_ushort(x: u16) -> u16 {
    x.swap_bytes()
}

unsafe extern "win64" fn _byteswap_ulong(x: u32) -> u32 {
    x.swap_bytes()
}

unsafe extern "win64" fn _byteswap_uint64(x: u64) -> u64 {
    x.swap_bytes()
}

unsafe extern "win64" fn _rotl(x: u32, n: i32) -> u32 {
    x.rotate_left(n as u32 & 31)
}

unsafe extern "win64" fn _rotr(x: u32, n: i32) -> u32 {
    x.rotate_right(n as u32 & 31)
}

unsafe extern "win64" fn _rotl64(x: u64, n: i32) -> u64 {
    x.rotate_left(n as u32 & 63)
}

unsafe extern "win64" fn _rotr64(x: u64, n: i32) -> u64 {
    x.rotate_right(n as u32 & 63)
}

pub(super) fn exports(t: &mut Table) {
    wrap!(t:
        acos(x: f64) -> f64, asin(x: f64) -> f64, atan(x: f64) -> f64, atan2(y: f64, x: f64) -> f64,
        cos(x: f64) -> f64, sin(x: f64) -> f64, tan(x: f64) -> f64, cosh(x: f64) -> f64, sinh(x: f64) -> f64,
        tanh(x: f64) -> f64, acosh(x: f64) -> f64, asinh(x: f64) -> f64, atanh(x: f64) -> f64, exp(x: f64) -> f64,
        exp2(x: f64) -> f64, expm1(x: f64) -> f64, log(x: f64) -> f64, log10(x: f64) -> f64, log1p(x: f64) -> f64,
        log2(x: f64) -> f64, logb(x: f64) -> f64, pow(x: f64, y: f64) -> f64, sqrt(x: f64) -> f64,
        cbrt(x: f64) -> f64, hypot(x: f64, y: f64) -> f64, fabs(x: f64) -> f64, ceil(x: f64) -> f64,
        floor(x: f64) -> f64, fmod(x: f64, y: f64) -> f64, modf(x: f64, i: *mut f64) -> f64,
        frexp(x: f64, e: *mut i32) -> f64, ldexp(x: f64, e: i32) -> f64, round(x: f64) -> f64,
        trunc(x: f64) -> f64, nearbyint(x: f64) -> f64, rint(x: f64) -> f64, copysign(x: f64, y: f64) -> f64,
        fmin(x: f64, y: f64) -> f64, fmax(x: f64, y: f64) -> f64, fdim(x: f64, y: f64) -> f64,
        fma(x: f64, y: f64, z: f64) -> f64, erf(x: f64) -> f64, erfc(x: f64) -> f64, tgamma(x: f64) -> f64,
        lgamma(x: f64) -> f64, remainder(x: f64, y: f64) -> f64, remquo(x: f64, y: f64, q: *mut i32) -> f64,
        scalbn(x: f64, n: i32) -> f64, ilogb(x: f64) -> i32, nextafter(x: f64, y: f64) -> f64,
    );
    wrap!(t:
        acosf(x: f32) -> f32, asinf(x: f32) -> f32, atanf(x: f32) -> f32, atan2f(y: f32, x: f32) -> f32,
        cosf(x: f32) -> f32, sinf(x: f32) -> f32, tanf(x: f32) -> f32, coshf(x: f32) -> f32, sinhf(x: f32) -> f32,
        tanhf(x: f32) -> f32, acoshf(x: f32) -> f32, asinhf(x: f32) -> f32, atanhf(x: f32) -> f32,
        expf(x: f32) -> f32, exp2f(x: f32) -> f32, expm1f(x: f32) -> f32, logf(x: f32) -> f32,
        log10f(x: f32) -> f32, log1pf(x: f32) -> f32, log2f(x: f32) -> f32, logbf(x: f32) -> f32,
        powf(x: f32, y: f32) -> f32, sqrtf(x: f32) -> f32, cbrtf(x: f32) -> f32, hypotf(x: f32, y: f32) -> f32,
        fabsf(x: f32) -> f32, ceilf(x: f32) -> f32, floorf(x: f32) -> f32, fmodf(x: f32, y: f32) -> f32,
        modff(x: f32, i: *mut f32) -> f32, frexpf(x: f32, e: *mut i32) -> f32, ldexpf(x: f32, e: i32) -> f32,
        roundf(x: f32) -> f32, truncf(x: f32) -> f32, nearbyintf(x: f32) -> f32, rintf(x: f32) -> f32,
        copysignf(x: f32, y: f32) -> f32, fminf(x: f32, y: f32) -> f32, fmaxf(x: f32, y: f32) -> f32,
        fdimf(x: f32, y: f32) -> f32, fmaf(x: f32, y: f32, z: f32) -> f32, erff(x: f32) -> f32,
        erfcf(x: f32) -> f32, tgammaf(x: f32) -> f32, lgammaf(x: f32) -> f32,
        remainderf(x: f32, y: f32) -> f32, remquof(x: f32, y: f32, q: *mut i32) -> f32,
        scalbnf(x: f32, n: i32) -> f32, ilogbf(x: f32) -> i32, nextafterf(x: f32, y: f32) -> f32,
    );
    super::exports!(t: _dclass, _fdclass, _dsign, _fdsign, _dtest, _fdtest, _dpcomp, _fdpcomp, _isnan, _isnanf,
        _finite, _finitef, _fpclass, _fpclassf, _chgsign, _chgsignf, _logb, _scalb, scalbln, scalblnf, lround,
        lroundf, llround, llroundf, lrint, lrintf, llrint, llrintf, nan, nanf, nexttoward, nexttowardf, abs, llabs,
        div, lldiv, _byteswap_ushort, _byteswap_ulong, _byteswap_uint64, _rotl, _rotr, _rotl64, _rotr64);
    // `long double` is `double` on Windows; `long` is `int`.
    let aliases: &[(&'static str, &'static str)] = &[
        ("_ldclass", "_dclass"),
        ("_ldsign", "_dsign"),
        ("_ldtest", "_dtest"),
        ("_ldpcomp", "_dpcomp"),
        ("_hypot", "hypot"),
        ("_hypotf", "hypotf"),
        ("_copysign", "copysign"),
        ("_copysignf", "copysignf"),
        ("_nextafter", "nextafter"),
        ("_nextafterf", "nextafterf"),
        ("labs", "abs"),
        ("_abs64", "llabs"),
        ("imaxabs", "llabs"),
        ("ldiv", "div"),
        ("imaxdiv", "lldiv"),
        ("_lrotl", "_rotl"),
        ("_lrotr", "_rotr"),
        ("nanl", "nan"),
    ];
    for &(alias, name) in aliases {
        let at = t[name];
        t.insert(alias, at);
    }
}
