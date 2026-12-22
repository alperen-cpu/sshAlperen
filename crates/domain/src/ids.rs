//! Cihazlar arasında çakışmayan kayıt numaraları (ADR 0027).
//!
//! Kayıtlı hostların ve parçacıkların numaraları eskiden sıralıydı (1, 2,
//! 3…); iki cihazda aynı numara farklı kayıtlar olurdu. Yeni numaralar cihaza
//! özgü rastgele tohumdan türetilir. Tohumu uygulama verir (bu crate saf
//! kalır); tohum 0 ise (testler) eski sıralı davranış sürer.

/// Numara üreteci: tohum ve kaçıncı numara olduğu. Dosyaya yazılmaz.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct IdSource {
    seed: u64,
    counter: u64,
}

/// Numara aralığı: `[low, high)`. `low` altındakiler eski (sıralı) numaralardır.
#[derive(Debug, Clone, Copy)]
pub struct IdRange {
    pub low: u64,
    pub high: u64,
}

/// Kayıtlı hostlar: TOML tamsayısına (i64) ve JSON sayısına (2⁵³) sığar.
pub const HOST_IDS: IdRange = IdRange {
    low: 1 << 32,
    high: 1 << 53,
};

/// Parçacıklar (`u32`): eylem parametresi olarak taşınır.
pub const SNIPPET_IDS: IdRange = IdRange {
    low: 1 << 24,
    high: 1 << 31,
};

impl IdRange {
    /// Eşitleme öncesinden kalan sıralı numara mı?
    pub fn is_legacy(&self, id: u64) -> bool {
        id < self.low
    }
}

impl IdSource {
    pub fn new(seed: u64) -> Self {
        Self { seed, counter: 0 }
    }

    pub fn is_seeded(&self) -> bool {
        self.seed != 0
    }

    /// `used` içinde olmayan yeni numara. Tohum yoksa en büyük kullanılan + 1
    /// (silinen numaralar yeniden kullanılmaz).
    pub fn next(&mut self, range: IdRange, used: &[u64]) -> u64 {
        if !self.is_seeded() {
            return used.iter().max().copied().unwrap_or(0) + 1;
        }
        let taken = |id: u64| used.contains(&id);
        loop {
            self.counter += 1;
            let raw = splitmix64(self.seed ^ self.counter.wrapping_mul(0x9E37_79B9_7F4A_7C15));
            let id = range.low + raw % (range.high - range.low);
            if !taken(id) {
                return id;
            }
        }
    }
}

/// SplitMix64: küçük, iyi dağılan karıştırma işlevi (şifreleme için değil).
fn splitmix64(mut x: u64) -> u64 {
    x = x.wrapping_add(0x9E37_79B9_7F4A_7C15);
    x = (x ^ (x >> 30)).wrapping_mul(0xBF58_476D_1CE4_E5B9);
    x = (x ^ (x >> 27)).wrapping_mul(0x94D0_49BB_1331_11EB);
    x ^ (x >> 31)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn unseeded_is_sequential() {
        let mut ids = IdSource::default();
        assert_eq!(ids.next(HOST_IDS, &[1, 2, 4]), 5);
        assert_eq!(ids.next(HOST_IDS, &[]), 1);
    }

    #[test]
    fn seeded_ids_are_in_range_unique_and_differ_by_seed() {
        let mut a = IdSource::new(7);
        let mut b = IdSource::new(8);
        let mut seen = Vec::new();
        for _ in 0..1000 {
            let id = a.next(HOST_IDS, &seen);
            assert!(!HOST_IDS.is_legacy(id) && id < HOST_IDS.high);
            seen.push(id);
        }
        let other = b.next(HOST_IDS, &[]);
        assert!(!seen.contains(&other));
        let s = IdSource::new(7).next(SNIPPET_IDS, &[]);
        assert!((SNIPPET_IDS.low..SNIPPET_IDS.high).contains(&s));
    }

    #[test]
    fn skips_taken() {
        let mut ids = IdSource::new(1);
        let first = ids.next(HOST_IDS, &[]);
        let mut again = IdSource::new(1);
        let second = again.next(HOST_IDS, &[first]);
        assert_ne!(first, second);
    }
}
