//! The harness for a target that has the usual fuzzing entry point and was built by clang with
//! -fsanitize-coverage=trace-pc-guard (clang.llvm.org/docs/SanitizerCoverage.html). Linked with it by ./build.

unsafe extern "C" {
    fn LLVMFuzzerTestOneInput(data: *const u8, size: usize) -> i32;
}

/// Numbers the target's edges, before main.
#[unsafe(no_mangle)]
unsafe extern "C" fn __sanitizer_cov_trace_pc_guard_init(start: *mut u32, stop: *mut u32) {
    // SAFETY: the compiler gives the bounds of the program's guards, u32 each, that only this writes. It may do so once
    // for each object linked in, with the same bounds.
    let guards = unsafe { std::slice::from_raw_parts_mut(start, stop.offset_from_unsigned(start)) };
    for (edge, guard) in guards.iter_mut().enumerate() {
        *guard = edge as u32;
    }
}

#[unsafe(no_mangle)]
unsafe extern "C" fn __sanitizer_cov_trace_pc_guard(guard: *const u32) {
    // SAFETY: the compiler gives one of the guards numbered above.
    harness::cover(unsafe { *guard } as usize);
}

fn main() -> std::io::Result<()> {
    harness::run(|input| {
        // SAFETY: the input is as long as said; the target's crashes are what is looked for.
        unsafe { LLVMFuzzerTestOneInput(input.as_ptr(), input.len()) };
    })
}
