//! `__C_specific_handler`: the language handler of C's `__try` blocks.
//!
//! Every function with a `__try` names it as its handler, with a scope
//! table of its `__try` ranges: each with a filter (or the constant
//! `EXCEPTION_EXECUTE_HANDLER`) and the `__except` block to go to, or a
//! `__finally` block (no target) to run when the range is unwound.

use super::{
    Context, DispatcherContext, EXCEPTION_CONTINUE_SEARCH, EXCEPTION_DISPOSITION_CONTINUE_EXECUTION,
    EXCEPTION_DISPOSITION_CONTINUE_SEARCH, EXCEPTION_EXECUTE_HANDLER, EXCEPTION_EXIT_UNWIND, EXCEPTION_TARGET_UNWIND,
    EXCEPTION_UNWINDING, ExceptionPointers, ExceptionRecord,
};

#[repr(C)]
#[derive(Clone, Copy)]
struct ScopeRecord {
    begin: u32,
    end: u32,
    handler: u32,
    target: u32,
}

type Filter = unsafe extern "win64" fn(*mut ExceptionPointers, u64) -> i32;
type Termination = unsafe extern "win64" fn(u8, u64);

/// `__C_specific_handler`, which the title imports (from the CRT) and
/// Mac-Loader's runtime binds here.
///
/// # Safety
/// Called by the dispatcher with the records of a frame whose handler data
/// is a scope table.
pub unsafe extern "win64" fn c_specific_handler(
    record: *mut ExceptionRecord,
    frame: u64,
    context: *mut Context,
    dispatch: *mut DispatcherContext,
) -> u32 {
    // SAFETY: the dispatcher's records.
    let (record, dispatch) = unsafe { (&mut *record, &mut *dispatch) };
    let table = dispatch.handler_data as *const u32;
    // SAFETY: the frame's scope table: a count, then the records.
    let (count, scopes) = unsafe { (table.read_unaligned(), table.add(1) as *const ScopeRecord) };
    let base = dispatch.image_base;
    let pc = dispatch.control_pc;
    // SAFETY: inside the table.
    let scope = |i: u32| unsafe { scopes.add(i as usize).read_unaligned() };
    let holds = |s: &ScopeRecord, at: u64| at >= base + u64::from(s.begin) && at < base + u64::from(s.end);

    if record.flags & (EXCEPTION_UNWINDING | EXCEPTION_EXIT_UNWIND) != 0 {
        for i in dispatch.scope_index..count {
            let s = scope(i);
            if !holds(&s, pc) || s.target != 0 {
                continue;
            }
            if record.flags & EXCEPTION_TARGET_UNWIND != 0 && holds(&s, dispatch.target_ip) {
                break; // the target is inside: the block is not left
            }
            dispatch.scope_index = i + 1;
            // SAFETY: the scope's `__finally` block, called as abnormal.
            unsafe {
                let finally: Termination = std::mem::transmute(base + u64::from(s.handler));
                finally(1, frame);
            }
        }
        return EXCEPTION_DISPOSITION_CONTINUE_SEARCH;
    }

    for i in dispatch.scope_index..count {
        let s = scope(i);
        if !holds(&s, pc) || s.target == 0 {
            continue;
        }
        if s.handler != EXCEPTION_EXECUTE_HANDLER as u32 {
            let mut pointers = ExceptionPointers { record, context };
            // SAFETY: the scope's filter.
            let verdict = unsafe {
                let filter: Filter = std::mem::transmute(base + u64::from(s.handler));
                filter(&mut pointers, frame)
            };
            match verdict {
                EXCEPTION_CONTINUE_SEARCH => continue,
                v if v < 0 => return EXCEPTION_DISPOSITION_CONTINUE_EXECUTION,
                _ => {}
            }
        }
        let code = u64::from(record.code);
        // SAFETY: the dispatch's context; the `__except` block of this
        // frame. The block reads the exception code in `eax`.
        unsafe { super::unwind(frame, base + u64::from(s.target), Some(record), code, &*dispatch.context_record) }
    }
    EXCEPTION_DISPOSITION_CONTINUE_SEARCH
}
