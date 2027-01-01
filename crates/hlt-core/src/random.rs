//! Host-provided random words. Replay requires a stable sequence of words.
use crate::Fault;

pub trait Random {
    /// The machine reports any error from this method as Fault::Random.
    fn word(&mut self) -> Result<u64, Fault>;
}
pub struct System;
impl Random for System {
    fn word(&mut self) -> Result<u64, Fault> {
        getrandom::u64().map_err(|_| Fault::Random)
    }
}
/// Reproducible experimental source. The inner value is the current state.
#[derive(Clone, Copy)]
pub struct SplitMix64(pub u64);
impl Random for SplitMix64 {
    fn word(&mut self) -> Result<u64, Fault> {
        self.0 = self.0.wrapping_add(0x9e3779b97f4a7c15);
        let mut z = self.0;
        z = (z ^ (z >> 30)).wrapping_mul(0xbf58476d1ce4e5b9);
        z = (z ^ (z >> 27)).wrapping_mul(0x94d049bb133111eb);
        Ok(z ^ (z >> 31))
    }
}

pub(super) fn choose(n: usize, rng: &mut dyn Random) -> Result<usize, Fault> {
    let n = n as u64;
    let threshold = n.wrapping_neg() % n;
    // Fail rather than bias the draw or hang on a broken custom source.
    for _ in 0..128 {
        let x = rng.word().map_err(|_| Fault::Random)?;
        if x >= threshold {
            return Ok((x % n) as usize);
        }
    }
    Err(Fault::Random)
}

/// Put a uniform subset in the prefix, preserving the caller's frontier order.
pub fn select_winners(take: &mut [usize], wins: usize, rng: &mut dyn Random) -> Result<(), Fault> {
    let count = take.len();
    assert!(wins <= count);
    if wins < count {
        for i in 0..wins {
            let j = i + choose(count - i, rng)?;
            take.swap(i, j);
        }
    }
    Ok(())
}
