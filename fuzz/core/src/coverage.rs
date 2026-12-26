/// Every edge and hit-count bucket seen so far in a campaign.
#[derive(Default)]
pub struct Coverage {
    /// One byte per edge, one bit per hit-count bucket.
    seen: Vec<u8>,
    edges: usize,
}

/// The hit-count buckets: 1, 2, 3, 4-7, 8-15, 16-31, 32-127, 128-255.
fn bucket(hits: u8) -> u8 {
    match hits {
        0 => 0,
        1 => 1,
        2 => 2,
        3 => 4,
        4..=7 => 8,
        8..=15 => 16,
        16..=31 => 32,
        32..=127 => 64,
        128..=255 => 128,
    }
}

impl Coverage {
    /// Edges hit at least once.
    pub fn edges(&self) -> usize {
        self.edges
    }

    /// Adds one run's map. Returns `None` if it shows nothing new, otherwise
    /// how many edges were never hit before (zero if only a hit count is new).
    ///
    /// Panics if the map's size changes: it is fixed when the machine is marked.
    pub fn merge(&mut self, map: &[u8]) -> Option<usize> {
        if self.seen.is_empty() {
            self.seen.resize(map.len(), 0);
        }
        assert_eq!(self.seen.len(), map.len(), "coverage map size changed");

        let mut new = None;
        // Nearly all of the map is zero, so skip it a block at a time.
        for (map, seen) in map.chunks(64).zip(self.seen.chunks_mut(64)) {
            if map.iter().fold(0, |all, hits| all | hits) == 0 {
                continue;
            }
            for (hits, seen) in map.iter().zip(seen) {
                let bit = bucket(*hits);
                if bit & !*seen != 0 {
                    *new.get_or_insert(0) += usize::from(*seen == 0);
                    *seen |= bit;
                }
            }
        }
        self.edges += new.unwrap_or(0);
        new
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn new_edges_and_new_buckets_are_new_once() {
        let mut coverage = Coverage::default();
        // 67 is not a multiple of the block size: the tail counts too.
        let mut map = [0; 67];
        assert_eq!(coverage.merge(&map), None);

        map[3] = 1;
        map[66] = 1;
        assert_eq!(coverage.merge(&map), Some(2));
        assert_eq!(coverage.merge(&map), None);

        map[3] = 4;
        assert_eq!(coverage.merge(&map), Some(0), "a new bucket, no new edge");
        map[3] = 7;
        assert_eq!(coverage.merge(&map), None, "the same bucket as 4");
        assert_eq!(coverage.edges(), 2);
    }

    #[test]
    fn every_hit_count_has_one_bucket() {
        let mut bits: Vec<u8> = (1..=255).map(bucket).collect();
        assert!(bits.iter().all(|bit| bit.count_ones() == 1));
        bits.dedup();
        assert_eq!(bits, [1, 2, 4, 8, 16, 32, 64, 128]);
    }

    #[test]
    #[should_panic(expected = "coverage map size changed")]
    fn a_map_of_another_size_is_refused() {
        let mut coverage = Coverage::default();
        coverage.merge(&[0; 64]);
        coverage.merge(&[0; 65]);
    }
}
