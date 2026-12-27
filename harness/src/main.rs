//! The harness for a target that has the usual fuzzing entry point and was built by clang with
//! -fsanitize-coverage=trace-pc-guard (clang.llvm.org/docs/SanitizerCoverage.html). Linked with it by ./build.

mod guards;

unsafe extern "C" {
    fn LLVMFuzzerTestOneInput(data: *const u8, size: usize) -> i32;
}

fn main() -> std::io::Result<()> {
    harness::run(false, || {
        Ok(|input: &[u8]| {
            // SAFETY: the input is as long as said; the target's crashes are what is looked for.
            unsafe { LLVMFuzzerTestOneInput(input.as_ptr(), input.len()) };
        })
    })
}
