//! The functions of the target's program, from the symbols of its own file.

/// Address, size and name, by address; the program may be loaded anywhere, and then has its symbols from 0 on.
#[derive(Default)]
pub struct Names(Vec<(u64, u64, String)>);

impl Names {
    pub fn read(file: &[u8]) -> Option<Self> {
        let number = |at: usize, size: usize| {
            let bytes = file.get(at..at + size)?;
            let all = bytes.iter().rev();
            Some(all.fold(0, |all, byte| all << 8 | u64::from(*byte)) as usize)
        };
        // Elf64_Ehdr: e_shoff, e_shnum; Elf64_Shdr: sh_type, sh_offset, sh_size, sh_link (elf(5)).
        let (sections, many) = (number(0x28, 8)?, number(0x3c, 2)?);
        let table = (0..many)
            .map(|index| sections + index * 64)
            .find(|at| number(at + 4, 4) == Some(2))?; // SHT_SYMTAB
        let (from, size) = (number(table + 24, 8)?, number(table + 32, 8)?);
        let strings = number(sections + number(table + 40, 4)? * 64 + 24, 8)?;
        let mut names: Vec<_> = (from..from + size)
            .step_by(24)
            .filter(|at| file[at + 4] & 0xf == 2) // STT_FUNC
            .filter_map(|at| {
                let name = file.get(strings + number(at, 4)?..)?;
                let name = name.split(|byte| *byte == 0).next()?;
                let name = String::from_utf8_lossy(name).into_owned();
                Some((number(at + 8, 8)? as u64, number(at + 16, 8)? as u64, name))
            })
            .collect();
        names.sort();
        Some(Self(names))
    }

    /// The function at `at`, an address in the file, and how far in.
    pub fn of(&self, at: u64) -> Option<(&str, u64)> {
        let (start, size, name) =
            self.0[..self.0.partition_point(|(start, ..)| *start <= at)].last()?;
        // Some written in assembly have no size.
        (at - start < (*size).max(64)).then_some((name, at - start))
    }
}
