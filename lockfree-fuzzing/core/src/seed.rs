use std::{fmt, str::FromStr};

use anyhow::{Context, Result, bail};
use rand::{
    Rng,
    SeedableRng,
    TryRng,
    distr::Distribution,
    rngs::{SysRng, Xoshiro256PlusPlus},
};

#[derive(Debug, Clone, Copy)]
pub struct SeedDistr;

impl Distribution<Seed> for SeedDistr {
    fn sample<R>(&self, rng: &mut R) -> Seed
    where
        R: Rng + ?Sized,
    {
        let mut buf = [0; Seed::SIZE];
        loop {
            rng.fill_bytes(&mut buf);
            if buf.into_iter().all(|byte| byte != 0) {
                break Seed(buf);
            }
        }
    }
}

pub type SelectedRng = Xoshiro256PlusPlus;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Seed([u8; Self::SIZE]);

impl Seed {
    pub const SIZE: usize = 32;

    pub fn from_bytes(bytes: [u8; Self::SIZE]) -> Self {
        Self(bytes)
    }

    pub fn from_sys() -> Result<Self> {
        let mut buf = [0; Self::SIZE];
        loop {
            SysRng.try_fill_bytes(&mut buf).context("failed to fill bytes")?;
            if buf.into_iter().all(|byte| byte != 0) {
                break Ok(Seed(buf));
            }
        }
    }

    pub fn make_rng(&self) -> Xoshiro256PlusPlus {
        let mut rng = Xoshiro256PlusPlus::from_seed(self.0);
        SeedDistr.sample(&mut rng);
        rng
    }

    pub fn next(&self) -> Self {
        let mut rng = Xoshiro256PlusPlus::from_seed(self.0);
        SeedDistr.sample(&mut rng)
    }

    pub fn as_bytes(&mut self) -> &[u8; Self::SIZE] {
        &self.0
    }
}

impl FromStr for Seed {
    type Err = anyhow::Error;

    fn from_str(s: &str) -> Result<Self, Self::Err> {
        let s = s.trim();
        if s.is_empty() {
            bail!("Seed cannot be empty")
        }
        let mut chars = s.chars().rev();
        let mut bytes = [0_u8; Self::SIZE];
        let mut bytes_iter = bytes.iter_mut();
        while let Some(ch) = chars.next() {
            let byte = bytes_iter.next().context("too much digits")?;
            *byte = ch.to_digit(16).context("invalid digit")? as u8;
            if let Some(ch) = chars.next() {
                *byte |= (ch.to_digit(16).context("invalid digit")? as u8) << 4;
            }
        }
        Ok(Self(bytes))
    }
}

impl fmt::Display for Seed {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        for byte in self.0.into_iter().rev() {
            write!(f, "{byte:02x}")?;
        }
        Ok(())
    }
}

#[cfg(test)]
mod test {
    use crate::seed::Seed;

    #[test]
    fn display_parse_is_nop() {
        let seed = Seed::from_bytes([
            12, 23, 34, 45, 13, 24, 35, 46, 112, 123, 134, 145, 113, 124, 135,
            146, 212, 223, 234, 245, 213, 224, 235, 246, 52, 63, 74, 85, 53,
            54, 55, 56,
        ]);

        let parsed: Seed = seed.to_string().parse().unwrap();

        assert_eq!(seed, parsed);
    }
}
