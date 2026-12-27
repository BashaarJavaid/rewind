//! The harness inside a Valkey server (targets/valkey). The server's own loop runs as it does anywhere; its wait for
//! events is targets/valkey/drive.c's, which asks here for the next input once the server has nothing left to do.

use std::ffi::{CStr, CString, c_char, c_int};
use std::sync::Mutex;

#[path = "../guards.rs"]
mod guards;

unsafe extern "C" {
    /// The server's `main`, under another name.
    fn valkey_main(count: c_int, words: *const *const c_char) -> c_int;
}

struct State(harness::Turns, bool);
// SAFETY: only the server's main thread asks for inputs.
unsafe impl Send for State {}

static TURNS: Mutex<Option<State>> = Mutex::new(None);

/// Says READY the first time and DONE every other, then waits for the next input.
#[unsafe(no_mangle)]
extern "C" fn harness_next(size: &mut usize) -> *const u8 {
    let mut turns = TURNS.lock().expect("one thread asks");
    let State(turns, ready) = turns.as_mut().expect("main made it");
    match std::mem::replace(ready, true) {
        false => turns.ready(),
        true => turns.done(),
    }
    let input = turns.input();
    *size = input.len();
    input.as_ptr()
}

#[unsafe(no_mangle)]
extern "C" fn harness_called(accepted: bool) {
    harness::called(accepted);
}

/// AddressSanitizer's report, which has "ERROR: AddressSanitizer: KIND on address ...".
#[unsafe(no_mangle)]
unsafe extern "C" fn harness_found(report: *const c_char) {
    // SAFETY: the sanitizer gives a string.
    let report = unsafe { CStr::from_ptr(report) }.to_string_lossy();
    let report = report
        .split_once("AddressSanitizer: ")
        .map_or(&*report, |(_, report)| report);
    let kind = report.split([' ', ':', '\n']).next().unwrap_or_default();
    harness::found(kind, report);
}

fn main() -> std::io::Result<()> {
    *TURNS.lock().expect("nothing else has it") = Some(State(harness::open(false)?, false));
    let words: Vec<CString> = std::env::args()
        .map(|word| CString::new(word).expect("a word has no 0 in it"))
        .collect();
    let mut words: Vec<_> = words.iter().map(|word| word.as_ptr()).collect();
    words.push(std::ptr::null());
    // SAFETY: as C's main is called; the words live as long as this function, which the server does not leave.
    let code = unsafe { valkey_main(words.len() as c_int - 1, words.as_ptr()) };
    std::process::exit(code)
}
