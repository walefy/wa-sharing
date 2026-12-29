use anyhow::{Result, bail};

#[derive(Clone, Copy, Debug, serde::Deserialize)]
pub struct Quality {
    pub height: u32,
    pub fps: u32,
}

impl Quality {
    pub const MAX: Self = Self {
        height: 1080,
        fps: 60,
    };

    pub fn validate(self) -> Result<Self> {
        let supported = matches!(self.height, 720 | 1080) && matches!(self.fps, 30 | 60);
        if !supported {
            bail!("Qualidade não suportada.");
        }
        Ok(self)
    }

    pub(crate) fn width(self) -> u32 {
        self.height * 16 / 9
    }

    pub(crate) fn kbps(self) -> u32 {
        match (self.height, self.fps) {
            (1080, 60) => 10_000,
            (1080, _) => 6_500,
            (_, 60) => 6_000,
            _ => 4_000,
        }
    }

    pub(crate) fn keyframe_interval(self) -> u32 {
        self.fps * 2
    }
}
