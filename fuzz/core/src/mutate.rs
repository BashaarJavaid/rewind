use crate::rng::Rng;

/// Values that often sit on a boundary. Cast down for narrower fields.
const INTERESTING: [u32; 16] = [
    0,
    1,
    16,
    32,
    64,
    100,
    127,
    128,
    255,
    256,
    1024,
    0x7fff,
    0x8000,
    0xffff,
    0x7fff_ffff,
    0xffff_ffff,
];

/// The longest block one operation inserts, copies or removes.
const MAX_BLOCK: usize = 32;

/// Applies 1 to 16 random operations to `input`. `other` is another input to
/// take blocks from. The result is never longer than `max_len`.
pub fn havoc(rng: &mut Rng, input: &mut Vec<u8>, other: &[u8], max_len: usize) {
    for _ in 0..1 << rng.below(5) {
        // An empty input can only grow.
        let operation = if input.is_empty() { 0 } else { rng.below(9) };
        match operation {
            0 => {
                let block: Vec<u8> = (0..1 + rng.below(8)).map(|_| rng.next() as u8).collect();
                insert(rng, input, &block, max_len);
            }
            1 => {
                let block = block(rng, input).to_vec();
                insert(rng, input, &block, max_len);
            }
            2 if !other.is_empty() => {
                let block = block(rng, other);
                insert(rng, input, block, max_len);
            }
            2 | 3 => {
                let at = rng.below(input.len());
                input[at] = rng.next() as u8;
            }
            4 => {
                let at = rng.below(input.len());
                input[at] ^= 1 << rng.below(8);
            }
            5 => {
                let value = INTERESTING[rng.below(INTERESTING.len())];
                edit_number(rng, input, |_| value);
            }
            6 => {
                let delta = 1 + rng.below(35) as u32;
                let delta = if rng.below(2) == 0 {
                    delta
                } else {
                    delta.wrapping_neg()
                };
                edit_number(rng, input, |value| value.wrapping_add(delta));
            }
            7 => {
                let len = block(rng, input).len();
                let start = rng.below(input.len() - len + 1);
                input.drain(start..start + len);
            }
            _ => {
                let block = block(rng, input).to_vec();
                let start = rng.below(input.len() - block.len() + 1);
                input[start..start + block.len()].copy_from_slice(&block);
            }
        }
    }
}

/// A random block of `from`, which must not be empty.
fn block<'a>(rng: &mut Rng, from: &'a [u8]) -> &'a [u8] {
    let len = 1 + rng.below(from.len().min(MAX_BLOCK));
    let start = rng.below(from.len() - len + 1);
    &from[start..start + len]
}

/// Inserts as much of `block` as fits.
fn insert(rng: &mut Rng, input: &mut Vec<u8>, block: &[u8], max_len: usize) {
    let block = &block[..block.len().min(max_len - input.len())];
    let at = rng.below(input.len() + 1);
    input.splice(at..at, block.iter().copied());
}

/// Rewrites a 1, 2 or 4 byte number at a random place, in either byte order.
fn edit_number(rng: &mut Rng, input: &mut [u8], edit: impl Fn(u32) -> u32) {
    let width = [1, 2, 4][rng.below(3)].min(input.len());
    let width = if width == 3 { 2 } else { width };
    let at = rng.below(input.len() - width + 1);
    let field = &mut input[at..at + width];
    let little = rng.below(2) == 0;

    let mut value = 0;
    for i in 0..width {
        let byte = if little { width - 1 - i } else { i };
        value = value << 8 | u32::from(field[byte]);
    }
    value = edit(value);
    for i in 0..width {
        let byte = if little { i } else { width - 1 - i };
        field[byte] = (value >> (8 * i)) as u8;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn stays_within_the_limit_and_reaches_it() {
        let mut rng = Rng::new(1);
        for max_len in [1, 2, 3, 5, 40] {
            let mut longest = 0;
            for _ in 0..20_000 {
                let mut input = vec![7; rng.below(max_len + 1)];
                havoc(&mut rng, &mut input, b"another input", max_len);
                assert!(input.len() <= max_len);
                longest = longest.max(input.len());
            }
            assert_eq!(longest, max_len);
        }
    }

    #[test]
    fn numbers_are_edited_in_both_byte_orders() {
        let mut rng = Rng::new(1);
        let mut results = std::collections::BTreeSet::new();
        for _ in 0..1000 {
            let mut input = [0, 0xff];
            edit_number(&mut rng, &mut input, |value| value + 1);
            results.insert(input);
        }
        // Width 1 at either place, then width 2 big endian and little endian.
        assert_eq!(
            results.into_iter().collect::<Vec<_>>(),
            [[0, 0], [1, 0], [1, 0xff]]
        );
    }
}
