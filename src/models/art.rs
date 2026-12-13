use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
pub enum PictureType {
    #[default]
    CoverFront,
    CoverBack,
    Other,
    Icon,
    OtherIcon,
    Leaflet,
    Media,
    LeadArtist,
    Artist,
    Conductor,
    Band,
    Composer,
    Lyricist,
    RecordingLocation,
    DuringRecording,
    DuringPerformance,
    ScreenCapture,
    BrightFish,
    Illustration,
    BandLogo,
    PublisherLogo,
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
            crate::models::art::PictureType::Other => lofty::picture::PictureType::Other,
            crate::models::art::PictureType::Icon => lofty::picture::PictureType::Icon,
            crate::models::art::PictureType::OtherIcon => lofty::picture::PictureType::OtherIcon,
            crate::models::art::PictureType::Leaflet => lofty::picture::PictureType::Leaflet,
            crate::models::art::PictureType::Media => lofty::picture::PictureType::Media,
            crate::models::art::PictureType::LeadArtist => lofty::picture::PictureType::LeadArtist,
            crate::models::art::PictureType::Conductor => lofty::picture::PictureType::Conductor,
            crate::models::art::PictureType::Composer => lofty::picture::PictureType::Composer,
            crate::models::art::PictureType::Lyricist => lofty::picture::PictureType::Lyricist,
            crate::models::art::PictureType::RecordingLocation => lofty::picture::PictureType::RecordingLocation,
            crate::models::art::PictureType::DuringRecording => lofty::picture::PictureType::DuringRecording,
            crate::models::art::PictureType::DuringPerformance => lofty::picture::PictureType::DuringPerformance,
            crate::models::art::PictureType::Illustration => lofty::picture::PictureType::Illustration,
            crate::models::art::PictureType::PublisherLogo => lofty::picture::PictureType::PublisherLogo,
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
            lofty::picture::PictureType::Other => crate::models::art::PictureType::Other,
            lofty::picture::PictureType::Icon => crate::models::art::PictureType::Icon,
            lofty::picture::PictureType::OtherIcon => crate::models::art::PictureType::OtherIcon,
            lofty::picture::PictureType::Leaflet => crate::models::art::PictureType::Leaflet,
            lofty::picture::PictureType::Media => crate::models::art::PictureType::Media,
            lofty::picture::PictureType::LeadArtist => crate::models::art::PictureType::LeadArtist,
            lofty::picture::PictureType::Conductor => crate::models::art::PictureType::Conductor,
            lofty::picture::PictureType::Composer => crate::models::art::PictureType::Composer,
            lofty::picture::PictureType::Lyricist => crate::models::art::PictureType::Lyricist,
            lofty::picture::PictureType::RecordingLocation => crate::models::art::PictureType::RecordingLocation,
            lofty::picture::PictureType::DuringRecording => crate::models::art::PictureType::DuringRecording,
            lofty::picture::PictureType::DuringPerformance => crate::models::art::PictureType::DuringPerformance,
            lofty::picture::PictureType::Illustration => crate::models::art::PictureType::Illustration,
            lofty::picture::PictureType::PublisherLogo => crate::models::art::PictureType::PublisherLogo,
            lofty::picture::PictureType::Undefined(_) => crate::models::art::PictureType::Other,
            _ => crate::models::art::PictureType::Other,
        }
    }
}
