use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
pub enum PictureType {
    #[default]
    CoverFront,
    CoverBack,
    Artist,
    Band,
    ScreenCapture,
    BandLogo,
    BrightFish,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ArtEntry {
    pub kind: PictureType,
    pub hash: String,
}
