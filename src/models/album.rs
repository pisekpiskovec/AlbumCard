use crate::{models::{art::{ArtEntry, PictureType}, track::{DiscLabel, Track}}, storage::self};
use chrono::NaiveDate;
use serde::{Deserialize, Serialize};
use std::path::PathBuf;
use uuid::Uuid;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
pub enum AlbumMode {
    Single,
    #[default]
    Ep,
}

#[derive(Debug, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(default)]
pub struct Album {
    pub id: Uuid,
    pub(crate) mode: AlbumMode,
    pub(crate) title: String,
    pub(crate) album_artist: String,
    pub(crate) release_date: Option<NaiveDate>,
    pub(crate) genre: String,
    items: Vec<AlbumItem>,
    #[serde(default, skip_serializing)]
    #[deprecated]
    art_path: Option<PathBuf>,
    #[deprecated]
    #[serde(default, skip_serializing)]
    pub art_hashes: Vec<(PictureType, String)>,
    pub art: Vec<ArtEntry>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub enum AlbumItem {
    Disk,
    Track(Track),
    Void { size: u32 },
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum AlbumItemType {
    Disk,
    Track,
    Void,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct AlbumItemPosition {
    pub disk: DiscLabel,
    pub track: Option<u32>,
}

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct AlbumEdit {
    pub title: String,
    pub album_artist: String,
    pub release_date: String,
    pub genre: String,
    pub mode: AlbumMode,
}


impl std::fmt::Display for AlbumItemPosition {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self.disk {
            DiscLabel::Ungrouped => {}
            DiscLabel::Unassigned => write!(f, "_.")?,
            DiscLabel::Numbered(n) => write!(f, "{n}.")?,
        }
        match self.track {
            Some(n) => write!(f, "{n}"),
            None => write!(f, "_"),
        }
    }
}

impl Album {
    pub fn new(
        mode: AlbumMode,
        title: &str,
        artist: &str,
        date: &str,
        genre: &str,
        art: Option<PathBuf>,
    ) -> Result<Self, chrono::ParseError> {
        let release_date = match date.trim() {
            "" => None,
            s => Some(NaiveDate::parse_from_str(s, "%Y-%m-%d")?),
        };

        let mut hash: String = String::new();
        if let Some(art_path) = art.clone() {
            hash = storage::store_image(art_path).unwrap_or_default();
        }
        
        Ok(Self {
            id: Uuid::new_v4(),
            mode,
            title: title.to_string(),
            album_artist: artist.to_string(),
            release_date,
            genre: genre.to_string(),
            items: Vec::new(),
            art_path: None,
            art_hashes: if hash.is_empty() { Vec::new() } else { [(PictureType::CoverFront, hash.clone())].to_vec() },
            art: if hash.is_empty() { Vec::new() } else { vec![ArtEntry {kind: PictureType::CoverFront, hash}] },
        })
    }

    /// Creates a new empty `Album`.
    pub fn empty() -> Self {
        Self {
            id: Uuid::new_v4(),
            mode: AlbumMode::default(),
            title: String::new(),
            album_artist: String::new(),
            release_date: None,
            genre: String::new(),
            items: Vec::new(),
            art_path: None,
            art_hashes: Vec::new(),
            art: Vec::new(),
        }
    }

    /// Item kinds this album's mode currently permits
    pub fn allowed_item_types(&self) -> Vec<AlbumItemType> {
        match self.mode {
            AlbumMode::Single => vec![AlbumItemType::Track],
            AlbumMode::Ep => vec![AlbumItemType::Disk, AlbumItemType::Track, AlbumItemType::Void],
        }
    }

    /// Returns `false` if `disk` isn't allowed by the current mode.
    pub fn add_disk(&mut self) -> bool {
        if !self.allowed_item_types().contains(&AlbumItemType::Disk) {
            return false;
        }
        self.items.push(AlbumItem::Disk);
        true
    }

    /// Returns `false` if `track` isn't allowed by the current mode.
    pub fn add_track(&mut self, track: Track, max_in_single: u32) -> bool {
        if !self.allowed_item_types().contains(&AlbumItemType::Track) {
            return false;
        }
        if self.is_full(max_in_single) {
            return false;
        }
        self.items.push(AlbumItem::Track(track));
        true
    }

    /// Returns `false` if `void` isn't allowed by the current mode.
    pub fn add_void(&mut self, size: u32) -> bool {
        if !self.allowed_item_types().contains(&AlbumItemType::Void) {
            return false;
        }
        self.items.push(AlbumItem::Void { size });
        true
    }

    pub fn is_full(&self, max_in_single: u32) -> bool {
        let tracks = self.items.iter().filter(|i| matches!(i, AlbumItem::Track(_))).count();
        self.mode == AlbumMode::Single && tracks >= max_in_single as usize
    }

    /// Total number of track-number slots consumed by Tracks and Voids.
    /// Disks don't count.
    #[deprecated]
    pub fn get_length(&self) -> u32 {
        let mut track_cnt: u32 = 0;
        for item in self.items.iter() {
            match item {
                AlbumItem::Disk => continue,
                AlbumItem::Track(_track) => track_cnt += 1,
                AlbumItem::Void { size } => track_cnt += size,
            }
        }

        track_cnt
    }

    pub fn get_items(&self) -> &[AlbumItem] {
        &self.items
    }

    /// Per-item display position, parallel to `get_items()`. `None` for Disk
    /// headers (they render as a section label, not a numbered row).
    pub fn item_positions(&self) -> Vec<Option<AlbumItemPosition>> {
        let has_disks = self.items.iter().any(|i| matches!(i, AlbumItem::Disk));
        let disc_label = |disk_no: u32| {
            if !has_disks {
                DiscLabel::Ungrouped
            } else if disk_no == 0 {
                DiscLabel::Unassigned
            } else {
                DiscLabel::Numbered(disk_no)
            }
        };

        let mut disk_no: u32 = 0;
        let mut track_no: u32 = 0;
        self.items
            .iter()
            .map(|item| match item {
                AlbumItem::Disk => {
                    disk_no += 1;
                    track_no = 0;
                    None
                }
                AlbumItem::Track(_) => {
                    track_no += 1;
                    Some(AlbumItemPosition {
                        disk: disc_label(disk_no),
                        track: Some(track_no),
                    })
                }
                AlbumItem::Void { size } => {
                    let position = AlbumItemPosition {
                        disk: disc_label(disk_no),
                        track: None,
                    };
                    track_no += size;
                    Some(position)
                }
            })
            .collect()
    }

    /// Removes and returns the item at `index`,
    /// or `None` if `index` is out of bounds.
    pub fn remove_item(&mut self, index: usize) -> Option<AlbumItem> {
        if index >= self.items.len() {
            return None;
        }
        Some(self.items.remove(index))
    }

    /// Moves the item at `from` so that it ends up at index `to` in the resulting
    /// list.
    /// Returns `false` and does nothing if either index is out of bounds;
    /// a `from == to` move is a no-op that still returns `true`.
    pub fn move_item(&mut self, from: usize, to: usize) -> bool {
        if from >= self.items.len() || to >= self.items.len() {
            return false;
        }
        if from == to {
            return true;
        }
        let item = self.items.remove(from);
        self.items.insert(to, item);
        true
    }

    pub fn remap_paths(&mut self, map: &std::collections::HashMap<PathBuf, PathBuf>) {
        for item in &mut self.items {
            if let AlbumItem::Track(track) = item
                && let Some(new) = map.get(&track.file_path)
            {
                track.file_path = new.clone();
            }
        }
    }

    /// Mutable access to the item at `index`
    pub fn get_item_mut(&mut self, index: usize) -> Option<&mut AlbumItem> {
        self.items.get_mut(index)
    }

    pub fn disk_number_at(&self, index: usize) -> Option<u32> {
        if !matches!(self.items.get(index), Some(AlbumItem::Disk)) {
            return None;
        }
        let count = self.items[..=index]
            .iter()
            .filter(|item| matches!(item, AlbumItem::Disk))
            .count();
        Some(count as u32)
    }

    pub fn could_be_single(&self, max_in_single: u32) -> bool {
        let track_count = self.items.iter().filter(|i| matches!(i, AlbumItem::Track(_))).count();
        let has_disk = self.items.iter().any(|i| matches!(i, AlbumItem::Disk));
        let has_void = self.items.iter().any(|i| matches!(i, AlbumItem::Void { .. }));
        track_count <= (max_in_single as usize) && !has_disk && !has_void
    }

    pub fn apply_edit(&mut self, edit: AlbumEdit, max_in_single: u32) -> Result<(), Vec<String>> {
        let mut errors = Vec::new();
        let title = edit.title.trim().to_string();
        if title.is_empty() {
            errors.push("Title cannot be empty".to_string());
        }

        let release_date = match edit.release_date.trim() {
            "" => None,
            s => match NaiveDate::parse_from_str(s, "%Y-%m-%d") {
                Ok(d) => Some(d),
                Err(_) => {
                    errors.push("Release date must be in YYYY-MM-DD format".to_string());
                    None
                }
            },
        };

        if matches!(edit.mode, AlbumMode::Single) && !self.could_be_single(max_in_single) {
            errors.push(format!(
                "Switching to Single requires removing all Disks/Voids and reducing to at most {max_in_single} Track(s) first"
                ),
            );
        }

        if !errors.is_empty() {
            return Err(errors);
        }

        self.title = title;
        self.album_artist = edit.album_artist.trim().to_string();
        self.release_date = release_date;
        self.genre = edit.genre.trim().to_string();
        self.mode = edit.mode;

        Ok(())
    }

    pub fn to_json(&self) -> serde_json::Result<String> {
        serde_json::to_string_pretty(self)
    }

    pub fn from_json(json: &str) -> serde_json::Result<Self> {
        serde_json::from_str(json)
    }

    pub fn validate_for_save(&self) -> Result<(), Vec<String>> {
        let mut errors = Vec::new();

        if self.title.trim().is_empty() {
            errors.push("Title cannot be empty.".to_string());
        }

        let positions = self.item_positions();
        let mut track_count = 0;
        for (item, position) in self.items.iter().zip(positions) {
            if let AlbumItem::Track(track) = item {
                track_count += 1;
                let label = position.map(|p| p.to_string()).unwrap_or_default();
                if track.file_path.as_os_str().is_empty() {
                    errors.push(format!("Track {label} has no file."));
                } else if !track.file_path.exists() {
                    errors.push(format!("Track {label} does not exist."));
                }
                if track.title.trim().is_empty() {
                    errors.push(format!("Track {label} has no title."));
                }
            }
        }
        if track_count == 0 {
            errors.push("The album has no tracks".to_string());
        }

        if errors.is_empty() { Ok(()) } else { Err(errors) }
    }

    pub fn set_art(&mut self, kind: PictureType, hash: String) {
        self.art.retain(|e| e.kind != kind);
        self.art.push(ArtEntry {kind, hash});
    }

    pub fn clear_art(&mut self, kind: PictureType) {
        self.art.retain(|e| e.kind != kind);
    }

    pub fn cover_hash(&self) -> Option<&str> {
        self.art_of(PictureType::CoverFront).next().map(|e| e.hash.as_str())
    }

    /// Called once, from `load_album`. No-op when there's nothing to migrate.
    #[allow(deprecated)]
    pub fn migrate_legacy_art(&mut self) {
        for (kind, hash) in std::mem::take(&mut self.art_hashes) {
            self.add_art(kind, hash);
        }
        if let Some(p) = self.art_path.take() && self.cover_hash().is_none() && let Ok(h) = storage::store_image(p) {
            self.set_art(PictureType::CoverFront, h);
        }
    }

    pub fn cover_file(&self) -> Option<PathBuf> {
        self.cover_hash().and_then(storage::art_path)
    }

    /// Appends or does nothing if the same `(kind, hash)` is already there.
    pub fn add_art(&mut self, kind: PictureType, hash: String) {
        let entry = ArtEntry { kind, hash };
        if !self.art.contains(&entry) {
            self.art.push(entry);
        }
    }

    /// Removes one entry.
    pub fn remove_art(&mut self, index: usize) -> Option<ArtEntry> {
        if index >= self.art.len() {
            return None;
        }
        Some(self.art.remove(index))
    }

    /// Iterates the entres of one kind.
    pub fn art_of(&self, kind: PictureType) -> impl Iterator<Item = &ArtEntry> {
        self.art.iter().filter(move |e| e.kind == kind)
    }
}
