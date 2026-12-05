//! A small seeded random number generator (xorshift64*), so the pet needs no
//! crate for his whims and tests can replay them.

pub(super) struct Rng(u64);

impl Rng {
    pub(super) fn new(seed: u64) -> Rng {
        let mixed = seed.wrapping_mul(0x9E37_79B9_7F4A_7C15) ^ 0x2545_F491_4F6C_DD1D;
        let mut rng = Rng(if mixed == 0 {
            0x2545_F491_4F6C_DD1D
        } else {
            mixed
        });
        for _ in 0..8 {
            rng.next();
        }
        rng
    }

    fn next(&mut self) -> u64 {
        let mut x = self.0;
        x ^= x >> 12;
        x ^= x << 25;
        x ^= x >> 27;
        self.0 = x;
        x.wrapping_mul(0x2545_F491_4F6C_DD1D)
    }

    /// A number from 0 up to, but not including, 1.
    pub(super) fn unit(&mut self) -> f32 {
        (self.next() >> 40) as f32 / 16_777_216.0
    }

    pub(super) fn range(&mut self, low: f32, high: f32) -> f32 {
        low + (high - low) * self.unit()
    }

    pub(super) fn below(&mut self, count: usize) -> usize {
        (self.next() >> 33) as usize % count.max(1)
    }

    pub(super) fn chance(&mut self, probability: f32) -> bool {
        self.unit() < probability
    }

    /// -1 or 1.
    pub(super) fn side(&mut self) -> i8 {
        if self.next() >> 63 == 0 {
            -1
        } else {
            1
        }
    }

    pub(super) fn pick<T: Copy>(&mut self, items: &[T]) -> T {
        items[self.below(items.len())]
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn same_seed_same_numbers_and_all_in_range() {
        let (mut a, mut b, mut c) = (Rng::new(7), Rng::new(7), Rng::new(8));
        let mut differs = false;
        let mut sides = [0; 2];
        let mut total = 0.0;
        for _ in 0..2000 {
            let value = a.unit();
            assert_eq!(value, b.unit());
            differs |= value != c.unit();
            assert!((0.0..1.0).contains(&value));
            total += value;
            let ranged = a.range(-2.0, 3.0);
            b.range(-2.0, 3.0);
            assert!((-2.0..3.0).contains(&ranged));
            assert!(a.below(5) < 5);
            b.below(5);
            sides[usize::from(a.side() > 0)] += 1;
            b.side();
        }
        assert!(differs);
        assert!((0.4..0.6).contains(&(total / 2000.0)));
        assert!(sides[0] > 800 && sides[1] > 800);
        assert_eq!(Rng::new(0).pick(&[4]), 4);
    }
}
