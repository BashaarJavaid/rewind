//! The host module's calls, as worker/kernel/zig/abi.zig and, for the memory device's, worker/kernel/c/abi.h have them
//! (ABI 2, v0.1.21). Every struct is integers only, so that all zeroes is a value of it.
//!
//! Virtax gives those two files under GPL-2.0-only OR MIT. The layouts are taken from them under MIT (LICENSES/MIT.txt):
//! Copyright (c) 2026 Azin Tech Operating Company B.V.

use std::fs::File;
use std::os::fd::AsRawFd;

pub const PAGE: u64 = 4096;
pub const DEEPEST: usize = 64;

pub type Name = [u8; 64];
pub type Path = [u8; 4096];

unsafe extern "C" {
    fn ioctl(fd: i32, request: u64, ...) -> i32;
}

/// A struct that is one ioctl's argument.
pub trait Argument: Sized {
    const NUMBER: u64;
    /// The module's own answer beside the call's, 0 when there is none to tell.
    fn failure(&self) -> u32;

    /// A new one, all zeroes.
    fn new() -> Box<Self> {
        // SAFETY: integers and arrays of them, for which all zeroes is a value.
        unsafe { Box::<Self>::new_zeroed().assume_init() }
    }

    /// Makes the call; whether the module took it.
    fn call(&mut self, device: &File) -> bool {
        let request =
            3 << 30 | (size_of::<Self>() as u64) << 16 | u64::from(b'x') << 8 | Self::NUMBER;
        // SAFETY: the request names this struct's size, and it lives through the call. The pointers in it are to this
        // process's own memory or to none, which the module must stand (that is what is tried).
        let answer = unsafe { ioctl(device.as_raw_fd(), request, std::ptr::from_mut(self)) };
        answer == 0 && self.failure() == 0
    }
}

/// A call without an argument: SEAL of the memory device, FINISH of the storage device.
pub fn plain(device: &File, number: u64) -> bool {
    // SAFETY: takes no argument.
    unsafe { ioctl(device.as_raw_fd(), u64::from(b'x') << 8 | number) >= 0 }
}
pub const SEAL: u64 = 3;
pub const FINISH: u64 = 4;

/// Out of `struct Region`: a region as the module describes it.
#[repr(C)]
pub struct Region {
    pub name: Name,
    pub size: u64,
    pub depth: u32,
    pub reserved: u32,
    pub chain: [Layer; DEEPEST],
}

#[repr(C)]
pub struct Layer {
    pub name: Name,
    pub is: u32,
    pub reserved: u32,
}

macro_rules! arguments {
    ($($name:ident $number:literal $failure:expr; { $($field:ident: $type:ty),* })*) => {$(
        #[repr(C)]
        pub struct $name { $(pub $field: $type),* }
        impl Argument for $name {
            const NUMBER: u64 = $number;
            fn failure(&self) -> u32 {
                let failure: fn(&Self) -> u32 = $failure;
                failure(self)
            }
        }
    )*};
}

arguments! {
    // The control device.
    Import 1 |a| a.failure; { layer: Name, from: Path, failure: u32, reserved: u32 }
    Create 2 |a| a.failure; { size: u64, depth: u32, failure: u32, over: [Name; DEEPEST], own: Name, missing: Name, region: Region }
    Export 3 |a| a.failure; { layer: Name, to: Path, failure: u32, reserved: u32 }
    Map 4 |a| a.failure; { region: Name, into: Name, at: u64, failure: u32, reserved: u32 }
    Freeze 5 |a| a.failure; { failure: u32, reserved: u32, own: Name, region: Region }
    Written 6 |a| a.failure; { region: Name, runs: u64, capacity: u64, count: u64, from: u64, next: u64, failure: u32, reserved: u32 }
    Receive 7 |a| a.failure; { layer: Name, size: u64, failure: u32, reserved: u32 }
    Holds 8 |a| a.failure; { layer: Name, runs: u64, capacity: u64, count: u64, failure: u32, reserved: u32 }
    Remove 9 |a| a.failure; { region: Name, failure: u32, reserved: u32 }
    Forget 10 |a| a.failure; { layer: Name, failure: u32, reserved: u32 }
    PutAway 11 |a| a.failure; { into: Path, keep: u64, keeping: u64, room: u64, failure: u32, reserved: u32 }
    Held 12 |_| 0; { in_memory: u64, put_away: u64, room: u64, layers: u64, regions: u64 }
    Merge 13 |a| a.failure; { failure: u32, count: u32, layers: [Name; DEEPEST], into: Name, missing: Name, region: Region }
    Read 14 |a| a.failure; { region: Name, from: u64, size: u64, buffer: u64, zeros: u64, capacity: u64, count: u64, failure: u32, reserved: u32 }
    Write 15 |a| a.failure; { region: Name, from: u64, size: u64, buffer: u64, written: u64, failure: u32, reserved: u32 }
    Regions 16 |_| 0; { entries: u64, capacity: u64, from: u64, count: u64, total: u64 }
    // The memory device.
    Take 1 |a| a.failure; { memory: Name, size: u64, failure: u32, mode: u32 }
    Release 2 |_| 0; { first: u64, count: u64, released: u64 }
    // The storage device.
    Outgoing 1 |a| a.failure; { layer: Name, size: u64, failure: u32, reserved: u32 }
    Incoming 2 |a| a.failure; { layer: Name, size: u64, failure: u32, reserved: u32 }
    Runs 3 |_| 0; { runs: u64, capacity: u64, count: u64 }
}
