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

impl crate::models::art::PictureType {
    /// Convert internal `albumcard` picture type into lofty's.
    pub fn lofty_type(self) -> lofty::picture::PictureType {
        match self {
            crate::models::art::PictureType::CoverFront => lofty::picture::PictureType::CoverFront,
            crate::models::art::PictureType::CoverBack => lofty::picture::PictureType::CoverBack,
            crate::models::art::PictureType::Artist => lofty::picture::PictureType::Artist,
            crate::models::art::PictureType::Band => lofty::picture::PictureType::Band,
            crate::models::art::PictureType::ScreenCapture => lofty::picture::PictureType::ScreenCapture,
            crate::models::art::PictureType::BandLogo => lofty::picture::PictureType::BandLogo,
            crate::models::art::PictureType::BrightFish => lofty::picture::PictureType::BrightFish,
        }
    }
    
    /// Convert lofty's picture type into internal `albumcard`.
    pub fn albumcard_type(l: lofty::picture::PictureType) -> crate::models::art::PictureType {
        match l {
            lofty::picture::PictureType::CoverFront => crate::models::art::PictureType::CoverFront,
            lofty::picture::PictureType::CoverBack => crate::models::art::PictureType::CoverBack,
            lofty::picture::PictureType::Artist => crate::models::art::PictureType::Artist,
            lofty::picture::PictureType::Band => crate::models::art::PictureType::Band,
            lofty::picture::PictureType::ScreenCapture => crate::models::art::PictureType::ScreenCapture,
            lofty::picture::PictureType::BandLogo => crate::models::art::PictureType::BandLogo,
            lofty::picture::PictureType::BrightFish => crate::models::art::PictureType::BrightFish,
            _ => crate::models::art::PictureType::default(),
        }
    }
}
