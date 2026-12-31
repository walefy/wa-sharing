use anyhow::{Result, bail};
use std::ops::RangeInclusive;

const SUPPORTED_KBPS: RangeInclusive<u32> = 4_000..=50_000;

#[derive(Clone, Copy, Debug, serde::Deserialize)]
pub struct Quality {
    pub height: u32,
    pub fps: u32,
    pub kbps: u32,
}

impl Quality {
    pub const STANDARD: Self = Self {
        height: 1080,
        fps: 60,
        kbps: 10_000,
    };

    pub fn validate(self) -> Result<Self> {
        let supported = matches!(self.height, 720 | 1080)
            && matches!(self.fps, 30 | 60)
            && SUPPORTED_KBPS.contains(&self.kbps);
        if !supported {
            bail!("Qualidade não suportada.");
        }
        Ok(self)
    }

    pub(crate) fn width(self) -> u32 {
        self.height * 16 / 9
    }

    pub(crate) fn keyframe_interval(self) -> u32 {
        self.fps * 2
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn accepts_only_the_offered_rates() {
        let at = |kbps| {
            Quality {
                kbps,
                ..Quality::STANDARD
            }
            .validate()
            .is_ok()
        };
        assert!(at(4_000) && at(10_000) && at(50_000));
        assert!(!at(0) && !at(60_000));
    }
}
