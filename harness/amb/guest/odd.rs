//! Programs for the host to refuse or to give up on, each for one reason.
//!
//!   odd strange    asks another question each time it is run again
//!   odd turncoat   fails now here and now there, so also where it guessed before
//!   odd deep       guesses more often than the host keeps count of
//!   odd hopeless   fails whatever it is told

mod amb;

fn main() {
    // The clocks go back at a `fail`; how long the machine takes from there does not.
    let jitter = || {
        // SAFETY: every x86-64 processor has it.
        let tsc = unsafe { std::arch::x86_64::_rdtsc() };
        (tsc.wrapping_mul(0x9e37_79b9_7f4a_7c15) >> 32) as u32
    };
    match std::env::args().nth(1).as_deref() {
        Some("strange") => {
            amb::guess(2);
            amb::guess(2 + jitter() % 1_000_000);
            amb::fail();
        }
        Some("turncoat") => {
            (0..3).for_each(|_| _ = amb::guess(2));
            for _ in 0..40 {
                if jitter() % 8 == 0 {
                    amb::fail();
                }
                amb::guess(2);
            }
            // Nothing drawn this time: fail all the same, so that the program is run again.
            amb::fail();
        }
        Some("deep") => {
            for _ in 0..1000 {
                amb::guess(2);
            }
        }
        Some("hopeless") => {
            for _ in 0..3 {
                amb::guess(3);
            }
            amb::fail();
        }
        _ => panic!("strange, turncoat, deep or hopeless"),
    }
    println!("odd: over");
}
