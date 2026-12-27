use std::fmt;

/// Where the time of the inputs went: microseconds of each phase, of every input.
pub struct Phases {
    names: &'static [&'static str],
    all: Vec<Vec<u32>>,
    /// How many of them `recent` told.
    told: usize,
}

fn median(values: &[u32]) -> u32 {
    let mut values = values.to_vec();
    values.sort_unstable();
    values.get(values.len() / 2).copied().unwrap_or(0)
}

impl Phases {
    pub(crate) fn new(names: &'static [&'static str]) -> Self {
        Self {
            names,
            all: vec![Vec::new(); names.len()],
            told: 0,
        }
    }

    pub(crate) fn add(&mut self, micros: &[u64]) {
        assert_eq!(micros.len(), self.names.len(), "one for each phase");
        for (all, micros) in self.all.iter_mut().zip(micros) {
            all.push(u32::try_from(*micros).unwrap_or(u32::MAX));
        }
    }

    /// The medians of the inputs since it was last asked, for the stats line.
    pub fn recent(&mut self) -> String {
        let from = std::mem::replace(&mut self.told, self.all[0].len());
        self.names
            .iter()
            .zip(&self.all)
            .map(|(name, all)| format!(" {name}={}", median(&all[from..])))
            .collect()
    }
}

/// A line for each phase, over all inputs.
impl fmt::Display for Phases {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(
            f,
            "{:>9} {:>9} {:>9} {:>9} {:>9}",
            "us", "mean", "median", "p99", "most"
        )?;
        for (name, all) in self.names.iter().zip(&self.all) {
            let mut all = all.clone();
            all.sort_unstable();
            let at = |part: usize| {
                all.get(all.len() * part / 100)
                    .or(all.last())
                    .copied()
                    .unwrap_or(0)
            };
            let mean = all.iter().map(|one| u64::from(*one)).sum::<u64>() / all.len().max(1) as u64;
            write!(
                f,
                "\n{name:>9} {mean:>9} {:>9} {:>9} {:>9}",
                at(50),
                at(99),
                at(100)
            )?;
        }
        Ok(())
    }
}
