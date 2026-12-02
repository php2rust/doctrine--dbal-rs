//! `SQLite`'s built-in math functions (`sqrt()`, `ln()`, `pi()`, ...), on
//! every connection. PHP's `pdo_sqlite` links an `SQLite` built with
//! `SQLITE_ENABLE_MATH_FUNCTIONS`, so the SQL that Doctrine writes for
//! `SQRT`, `MOD` and the like runs there; the `SQLite` that rusqlite
//! bundles is built without them. This module registers them again as
//! application functions.
//!
//! Each function does what `SQLite`'s `func.c` does: an argument that is
//! not a number (NULL, or text or a blob that does not look like one) makes
//! the result NULL; text that looks like a number is read as one; the
//! result is a REAL, and NaN (`sqrt(-1)`) comes back as NULL. `ceil()`,
//! `ceiling()`, `floor()` and `trunc()` give an INTEGER argument back
//! unchanged. `log(X)` is the base-10 logarithm and `log(B, X)` the
//! base-`B` one.
//!
//! `tests/pdo_sqlite_vectors.rs` checks them against PHP's answers.
//!
//! This is the crate's only `unsafe` code: the `SQLite` C API through
//! `libsqlite3-sys`, the bindings that rusqlite itself uses. (rusqlite's
//! safe function API reads an argument's storage class; these functions
//! need `sqlite3_value_numeric_type()`, which reads text that looks like a
//! number as one.)
//!
//! Upstream: none

#![allow(unsafe_code)]

use std::f64::consts::{LN_2, LN_10};
use std::ffi::{CStr, c_int, c_void};
use std::ptr;

use libsqlite3_sys as ffi;

/// A function name and what it computes on one REAL.
type Unary = (&'static CStr, fn(f64) -> f64);

/// A function name and what it computes on two REALs.
type Binary = (&'static CStr, fn(f64, f64) -> f64);

/// The functions that `mathFunc()` computes on one REAL.
static MATH1: [Unary; 16] = [
    (c"exp", f64::exp),
    (c"acos", f64::acos),
    (c"asin", f64::asin),
    (c"atan", f64::atan),
    (c"acosh", f64::acosh),
    (c"asinh", f64::asinh),
    (c"atanh", f64::atanh),
    (c"cos", f64::cos),
    (c"sin", f64::sin),
    (c"tan", f64::tan),
    (c"cosh", f64::cosh),
    (c"sinh", f64::sinh),
    (c"tanh", f64::tanh),
    (c"sqrt", f64::sqrt),
    (c"degrees", f64::to_degrees),
    (c"radians", f64::to_radians),
];

/// The functions that `math2Func()` computes on two REALs.
static MATH2: [Binary; 4] = [
    (c"atan2", f64::atan2),
    (c"pow", f64::powf),
    (c"power", f64::powf),
    // C's `fmod()`: the remainder has the sign of the dividend.
    (c"mod", |x, y| x % y),
];

/// The functions that `ceilingFunc()` computes; an INTEGER stays as it is.
static CEILING: [Unary; 4] = [
    (c"ceil", f64::ceil),
    (c"ceiling", f64::ceil),
    (c"floor", f64::floor),
    (c"trunc", f64::trunc),
];

/// The one-argument logarithms of `logFunc()`: `log()` is base 10. As in
/// `SQLite`, the base-10 and base-2 ones divide the natural logarithm
/// (`log10(1000)` is `2.9999999999999996`).
static LOG1: [Unary; 4] = [
    (c"ln", f64::ln),
    (c"log", |x| x.ln() / LN_10),
    (c"log10", |x| x.ln() / LN_10),
    (c"log2", |x| x.ln() / LN_2),
];

/// The flags of `SQLite`'s own math functions.
const FLAGS: c_int = ffi::SQLITE_UTF8 | ffi::SQLITE_DETERMINISTIC | ffi::SQLITE_INNOCUOUS;

type Function =
    unsafe extern "C" fn(*mut ffi::sqlite3_context, c_int, *mut *mut ffi::sqlite3_value);

/// Registers the functions on `connection`. Fails with the first result
/// code that is not `SQLITE_OK`, and its `sqlite3_errstr()` text.
pub(crate) fn register(connection: &rusqlite::Connection) -> Result<(), (i64, String)> {
    // SAFETY: the handle is used only while `connection` is borrowed, and
    // only to register functions, which rusqlite does not track.
    let handle = unsafe { connection.handle() };
    let Some(db) = ptr::NonNull::new(handle) else {
        return Err((21, "bad parameter or other API misuse".to_owned()));
    };
    let tables: [(&[Unary], c_int, Function); 3] =
        [(&MATH1, 1, math1), (&CEILING, 1, ceiling), (&LOG1, 1, log1)];
    for (table, n_arg, function) in tables {
        for (index, (name, _)) in table.iter().enumerate() {
            create(db, name, n_arg, index, function)?;
        }
    }
    for (index, (name, _)) in MATH2.iter().enumerate() {
        create(db, name, 2, index, math2)?;
    }
    create(db, c"log", 2, 0, log2)?;
    create(db, c"pi", 0, 0, pi)
}

/// `sqlite3_create_function_v2()` for a scalar function whose user data is
/// `index`, its row in its table.
fn create(
    db: ptr::NonNull<ffi::sqlite3>,
    name: &CStr,
    n_arg: c_int,
    index: usize,
    function: Function,
) -> Result<(), (i64, String)> {
    // SAFETY: `db` is an open connection that the caller holds; `name` is
    // NUL-terminated and outlives the call (SQLite copies it); the user
    // data is an integer, never dereferenced, so it needs no destructor.
    let code = unsafe {
        ffi::sqlite3_create_function_v2(
            db.as_ptr(),
            name.as_ptr(),
            n_arg,
            FLAGS,
            ptr::without_provenance_mut::<c_void>(index),
            Some(function),
            None,
            None,
            None,
        )
    };
    if code == ffi::SQLITE_OK {
        return Ok(());
    }
    // SAFETY: `sqlite3_errstr()` returns a static NUL-terminated string.
    let message = unsafe { CStr::from_ptr(ffi::sqlite3_errstr(code)) };
    Err((i64::from(code), message.to_string_lossy().into_owned()))
}

/// The arguments of a call, and the row of the function in its table.
///
/// # Safety
///
/// `SQLite` must have called the function with this context and argument
/// list.
unsafe fn arguments<'a>(
    context: *mut ffi::sqlite3_context,
    count: c_int,
    values: *mut *mut ffi::sqlite3_value,
) -> (&'a [*mut ffi::sqlite3_value], usize) {
    // SAFETY: SQLite passes `count` valid values in `values` (the function is
    // registered with that many arguments), and the user data given to
    // `create()`.
    unsafe {
        let len = usize::try_from(count).unwrap_or(0);
        let slice = if len == 0 {
            &[][..]
        } else {
            std::slice::from_raw_parts(values, len)
        };
        (slice, ffi::sqlite3_user_data(context).addr())
    }
}

/// The argument as a REAL when it is a number (`sqlite3_value_numeric_type()`
/// says INTEGER or FLOAT), else `None`.
///
/// # Safety
///
/// `value` must be an argument of the current call.
unsafe fn number(value: *mut ffi::sqlite3_value) -> Option<f64> {
    // SAFETY: the caller's guarantee.
    unsafe {
        match ffi::sqlite3_value_numeric_type(value) {
            ffi::SQLITE_INTEGER | ffi::SQLITE_FLOAT => Some(ffi::sqlite3_value_double(value)),
            _ => None,
        }
    }
}

/// Sets a REAL result; `SQLite` makes NaN NULL.
///
/// # Safety
///
/// `context` must be the context of the current call.
unsafe fn result(context: *mut ffi::sqlite3_context, value: f64) {
    // SAFETY: the caller's guarantee.
    unsafe { ffi::sqlite3_result_double(context, value) }
}

/// `mathFunc()`.
unsafe extern "C" fn math1(
    context: *mut ffi::sqlite3_context,
    count: c_int,
    values: *mut *mut ffi::sqlite3_value,
) {
    // SAFETY: SQLite calls this with the context and arguments of the call.
    unsafe {
        let (given, index) = arguments(context, count, values);
        if let (Some(&arg), Some((_, f))) = (given.first(), MATH1.get(index))
            && let Some(x) = number(arg)
        {
            result(context, f(x));
        }
    }
}

/// `math2Func()`.
unsafe extern "C" fn math2(
    context: *mut ffi::sqlite3_context,
    count: c_int,
    values: *mut *mut ffi::sqlite3_value,
) {
    // SAFETY: SQLite calls this with the context and arguments of the call.
    unsafe {
        let (given, index) = arguments(context, count, values);
        if let (&[a, b], Some((_, f))) = (given, MATH2.get(index))
            && let Some(x) = number(a)
            && let Some(y) = number(b)
        {
            result(context, f(x, y));
        }
    }
}

/// `ceilingFunc()`: an INTEGER is the result as it is.
unsafe extern "C" fn ceiling(
    context: *mut ffi::sqlite3_context,
    count: c_int,
    values: *mut *mut ffi::sqlite3_value,
) {
    // SAFETY: SQLite calls this with the context and arguments of the call.
    unsafe {
        let (given, index) = arguments(context, count, values);
        let (Some(&arg), Some((_, f))) = (given.first(), CEILING.get(index)) else {
            return;
        };
        match ffi::sqlite3_value_numeric_type(arg) {
            ffi::SQLITE_INTEGER => {
                ffi::sqlite3_result_int64(context, ffi::sqlite3_value_int64(arg));
            }
            ffi::SQLITE_FLOAT => result(context, f(ffi::sqlite3_value_double(arg))),
            _ => {}
        }
    }
}

/// `logFunc()` with one argument: NULL unless the argument is positive.
unsafe extern "C" fn log1(
    context: *mut ffi::sqlite3_context,
    count: c_int,
    values: *mut *mut ffi::sqlite3_value,
) {
    // SAFETY: SQLite calls this with the context and arguments of the call.
    unsafe {
        let (given, index) = arguments(context, count, values);
        if let (Some(&arg), Some((_, f))) = (given.first(), LOG1.get(index))
            && let Some(x) = number(arg)
            && x > 0.0
        {
            result(context, f(x));
        }
    }
}

/// `logFunc()` with two arguments, `log(B, X)`: NULL unless `B` is a number
/// greater than 1 (`ln(B)` positive) and `X` is positive. As in `SQLite`,
/// only `B` must be a number: `X` is read with `sqlite3_value_double()`,
/// so text is read up to the first character that is not part of a number.
unsafe extern "C" fn log2(
    context: *mut ffi::sqlite3_context,
    count: c_int,
    values: *mut *mut ffi::sqlite3_value,
) {
    // SAFETY: SQLite calls this with the context and arguments of the call.
    unsafe {
        let (given, _) = arguments(context, count, values);
        if let &[base, arg] = given
            && let Some(base) = number(base).filter(|&b| b > 0.0).map(f64::ln)
            && base > 0.0
            && let x = ffi::sqlite3_value_double(arg)
            && x > 0.0
        {
            result(context, x.ln() / base);
        }
    }
}

/// `piFunc()`.
unsafe extern "C" fn pi(
    context: *mut ffi::sqlite3_context,
    _count: c_int,
    _values: *mut *mut ffi::sqlite3_value,
) {
    // SAFETY: SQLite calls this with the context of the call.
    unsafe { result(context, std::f64::consts::PI) }
}
