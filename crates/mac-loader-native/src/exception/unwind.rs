//! Walking the title's frames with its unwind tables (`.pdata`, `.xdata`):
//! `RtlVirtualUnwind` and `RtlUnwindEx`.

use super::context::{Context, M128};
use crate::image::RuntimeFunction;

pub const UNW_FLAG_NHANDLER: u32 = 0;
pub const UNW_FLAG_EHANDLER: u32 = 1;
pub const UNW_FLAG_UHANDLER: u32 = 2;
pub const UNW_FLAG_CHAININFO: u32 = 4;

const UWOP_PUSH_NONVOL: u8 = 0;
const UWOP_ALLOC_LARGE: u8 = 1;
const UWOP_ALLOC_SMALL: u8 = 2;
const UWOP_SET_FPREG: u8 = 3;
const UWOP_SAVE_NONVOL: u8 = 4;
const UWOP_SAVE_NONVOL_FAR: u8 = 5;
/// Version 1: `UWOP_SAVE_XMM`; version 2: `UWOP_EPILOG`. Two slots either way.
const UWOP_EPILOG: u8 = 6;
/// Version 1: `UWOP_SAVE_XMM_FAR`; version 2: spare. Three slots.
const UWOP_SPARE: u8 = 7;
const UWOP_SAVE_XMM128: u8 = 8;
const UWOP_SAVE_XMM128_FAR: u8 = 9;
const UWOP_PUSH_MACHFRAME: u8 = 10;

fn read8(at: u64) -> u8 {
    // SAFETY: callers read code bytes of a mapped image.
    unsafe { (at as *const u8).read() }
}

fn read16(at: u64) -> u16 {
    // SAFETY: callers read unwind data of a mapped image.
    unsafe { (at as *const u16).read_unaligned() }
}

fn read32(at: u64) -> u32 {
    // SAFETY: callers read unwind data or code of a mapped image.
    unsafe { (at as *const u32).read_unaligned() }
}

fn read64(at: u64) -> u64 {
    // SAFETY: callers read the stack the context describes.
    unsafe { (at as *const u64).read_unaligned() }
}

fn read128(at: u64) -> M128 {
    M128 { low: read64(at), high: read64(at + 8) }
}

/// What [`virtual_unwind`] found.
#[derive(Debug, Clone, Copy)]
pub struct Unwound {
    /// The language handler of the frame, if it has one of the kind asked
    /// for and the code was past its prolog.
    pub handler: Option<u64>,
    /// The handler's data (a scope table for `__C_specific_handler`).
    pub handler_data: u64,
    /// The frame's establisher frame.
    pub frame: u64,
}

/// How many slots an unwind code takes.
fn slots(op: u8, info: u8) -> usize {
    match op {
        UWOP_ALLOC_LARGE if info == 0 => 2,
        UWOP_ALLOC_LARGE => 3,
        UWOP_SAVE_NONVOL | UWOP_EPILOG | UWOP_SAVE_XMM128 => 2,
        UWOP_SAVE_NONVOL_FAR | UWOP_SPARE | UWOP_SAVE_XMM128_FAR => 3,
        _ => 1,
    }
}

/// Whether the code at `pc` is an epilog of `function`: an optional
/// `add rsp, n` or `lea rsp, [reg + n]`, `pop`s, then `ret`, a jump within
/// the function, or a tail call through memory.
fn inside_epilog(mut pc: u64, base: u64, function: &RuntimeFunction) -> bool {
    let within = |at: u64| at >= base + u64::from(function.begin) && at < base + u64::from(function.end);
    let b0 = read8(pc);
    if b0 & 0xf8 == 0x48 {
        match read8(pc + 1) {
            0x81 if b0 == 0x48 && read8(pc + 2) == 0xc4 => pc += 7,
            0x83 if b0 == 0x48 && read8(pc + 2) == 0xc4 => pc += 4,
            0x8d => {
                let modrm = read8(pc + 2);
                if b0 & 0x06 != 0 || (modrm >> 3) & 7 != 4 || modrm & 7 == 4 {
                    return false;
                }
                match modrm >> 6 {
                    1 => pc += 4,
                    2 => pc += 7,
                    _ => return false,
                }
            }
            0x81 | 0x83 => return false,
            _ => {}
        }
    }
    for _ in 0..32 {
        let mut rex = 0;
        if read8(pc) & 0xf0 == 0x40 {
            rex = read8(pc);
            pc += 1;
        }
        match read8(pc) {
            0x58..=0x5f => pc += 1,
            0xc2 | 0xc3 => return true,
            0xf3 => return read8(pc + 1) == 0xc3,
            0xe9 => {
                pc = pc.wrapping_add(5).wrapping_add(read32(pc + 1) as i32 as i64 as u64);
                if !within(pc) {
                    return false;
                }
            }
            0xeb => {
                pc = pc.wrapping_add(2).wrapping_add(read8(pc + 1) as i8 as i64 as u64);
                if !within(pc) {
                    return false;
                }
            }
            // `rex.w jmp [rip + n]`: a tail call, the epilog's last word.
            0xff => return rex == 0x48 && read8(pc + 1) == 0x25,
            _ => return false,
        }
    }
    false
}

/// Runs the epilog at `pc` forward on `context` (already known to be one).
fn run_epilog(mut pc: u64, context: &mut Context) {
    let b0 = read8(pc);
    if b0 & 0xf8 == 0x48 {
        match read8(pc + 1) {
            0x81 => {
                context.rsp = context.rsp.wrapping_add(read32(pc + 3) as i32 as i64 as u64);
                pc += 7;
            }
            0x83 => {
                context.rsp = context.rsp.wrapping_add(read8(pc + 3) as i8 as i64 as u64);
                pc += 4;
            }
            0x8d => {
                let modrm = read8(pc + 2);
                let reg = (modrm & 7) + (b0 & 1) * 8;
                let value = *context.gpr(reg);
                if modrm >> 6 == 1 {
                    context.rsp = value.wrapping_add(read8(pc + 3) as i8 as i64 as u64);
                    pc += 4;
                } else {
                    context.rsp = value.wrapping_add(read32(pc + 3) as i32 as i64 as u64);
                    pc += 7;
                }
            }
            _ => {}
        }
    }
    for _ in 0..32 {
        let mut rex = 0;
        if read8(pc) & 0xf0 == 0x40 {
            rex = read8(pc) & 0xf;
            pc += 1;
        }
        match read8(pc) {
            op @ 0x58..=0x5f => {
                let value = read64(context.rsp);
                *context.gpr((op - 0x58) + (rex & 1) * 8) = value;
                context.rsp += 8;
                pc += 1;
            }
            0xc2 => {
                context.rip = read64(context.rsp);
                context.rsp += 8 + u64::from(read16(pc + 1));
                return;
            }
            0xe9 => pc = pc.wrapping_add(5).wrapping_add(read32(pc + 1) as i32 as i64 as u64),
            0xeb => pc = pc.wrapping_add(2).wrapping_add(read8(pc + 1) as i8 as i64 as u64),
            // ret, rep ret, or a tail call: the caller is next either way.
            _ => {
                context.rip = read64(context.rsp);
                context.rsp += 8;
                return;
            }
        }
    }
}

/// `RtlVirtualUnwind`: undoes the frame of `function` (of the image at
/// `base`) that `context` is in, at `pc`, leaving `context` as its caller
/// saw it. `handler_type` is `UNW_FLAG_EHANDLER` (dispatch) or
/// `UNW_FLAG_UHANDLER` (unwind).
///
/// # Safety
/// `function` belongs to a mapped image at `base`, `pc` lies in it, and
/// `context`'s stack is readable.
pub unsafe fn virtual_unwind(handler_type: u32, base: u64, pc: u64, function: &RuntimeFunction, context: &mut Context) -> Unwound {
    let mut function = *function;
    let mut frame = context.rsp;
    let mut first = true;
    let mut in_prolog = false;
    let mut mach_frame = false;
    let mut info;
    loop {
        info = base + u64::from(function.unwind_info);
        let header = read32(info);
        let version = (header & 7) as u8;
        let size_of_prolog = u64::from((header >> 8) & 0xff);
        let count = ((header >> 16) & 0xff) as usize;
        let frame_register = ((header >> 24) & 0xf) as u8;
        let frame_offset = u64::from((header >> 28) & 0xf);
        let codes = info + 4;

        let rva = pc.wrapping_sub(base);
        let begin = u64::from(function.begin);
        // Past the prolog (or in a chained parent): every code applies.
        let prolog_offset = if rva >= begin && rva < begin + size_of_prolog { rva - begin } else { u64::MAX };
        if first {
            in_prolog = prolog_offset != u64::MAX;
        }
        if frame_register != 0 {
            frame = context.gpr(frame_register).wrapping_sub(frame_offset * 16);
        }
        if first && !in_prolog && (version == 1 || version == 2) && inside_epilog(pc, base, &function) {
            run_epilog(pc, context);
            return Unwound { handler: None, handler_data: 0, frame };
        }

        let mut i = 0;
        while i < count {
            let slot = read16(codes + 2 * i as u64);
            let (offset, op, op_info) = (u64::from(slot & 0xff), ((slot >> 8) & 0xf) as u8, (slot >> 12) as u8);
            let n = slots(op, op_info);
            let arg16 = |k: usize| u64::from(read16(codes + 2 * (i + k) as u64));
            let arg32 = || arg16(1) | (arg16(2) << 16);
            if prolog_offset < offset {
                i += n; // not executed yet
                continue;
            }
            match op {
                UWOP_PUSH_NONVOL => {
                    let value = read64(context.rsp);
                    *context.gpr(op_info) = value;
                    context.rsp += 8;
                }
                UWOP_ALLOC_LARGE => context.rsp += if op_info == 0 { arg16(1) * 8 } else { arg32() },
                UWOP_ALLOC_SMALL => context.rsp += u64::from(op_info) * 8 + 8,
                UWOP_SET_FPREG => context.rsp = frame,
                UWOP_SAVE_NONVOL => *context.gpr(op_info) = read64(frame + arg16(1) * 8),
                UWOP_SAVE_NONVOL_FAR => *context.gpr(op_info) = read64(frame + arg32()),
                UWOP_SAVE_XMM128 => {
                    context.flt_save.xmm_registers[usize::from(op_info)] = read128(frame + arg16(1) * 16);
                }
                UWOP_SAVE_XMM128_FAR => context.flt_save.xmm_registers[usize::from(op_info)] = read128(frame + arg32()),
                UWOP_PUSH_MACHFRAME => {
                    if op_info != 0 {
                        context.rsp += 8; // the error code
                    }
                    context.rip = read64(context.rsp);
                    context.rsp = read64(context.rsp + 24);
                    mach_frame = true;
                }
                _ => {} // UWOP_EPILOG and spare codes: nothing to undo
            }
            i += n;
        }

        if header & (UNW_FLAG_CHAININFO << 3) == 0 {
            break;
        }
        let chained = codes + 2 * ((count + 1) & !1) as u64;
        function = RuntimeFunction { begin: read32(chained), end: read32(chained + 4), unwind_info: read32(chained + 8) };
        first = false;
    }
    if !mach_frame {
        context.rip = read64(context.rsp);
        context.rsp += 8;
    }

    let header = read32(info);
    let flags = (header >> 3) & 0x1f;
    if flags & handler_type == 0 || in_prolog {
        return Unwound { handler: None, handler_data: 0, frame };
    }
    let count = ((header >> 16) & 0xff) as u64;
    let handler_at = info + 4 + 2 * ((count + 1) & !1);
    Unwound { handler: Some(base + u64::from(read32(handler_at))), handler_data: handler_at + 4, frame }
}

/// Undoes one frame of `context` at its `Rip`, whatever it is: through its
/// function-table entry, or as a leaf (the return address at `Rsp`).
/// `None` when `Rip` is in no image of the title's (Mac-Loader's own code, which
/// has no Windows unwind tables): the walk ends there.
pub(crate) fn step(handler_type: u32, context: &mut Context) -> Option<(Unwound, u64, Option<*const RuntimeFunction>)> {
    let pc = context.rip;
    if let Some((base, function)) = crate::image::lookup_function_entry(pc as usize) {
        // SAFETY: the entry of a mapped image holding `pc`.
        let unwound = unsafe { virtual_unwind(handler_type, base as u64, pc, &*function, context) };
        return Some((unwound, base as u64, Some(function)));
    }
    let base = crate::image::image_base_of(pc as usize)?;
    let frame = context.rsp;
    context.rip = read64(context.rsp);
    context.rsp += 8;
    Some((Unwound { handler: None, handler_data: 0, frame }, base as u64, None))
}
