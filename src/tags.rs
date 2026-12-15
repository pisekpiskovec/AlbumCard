use std::{
    fs::File,
    path::{Path, PathBuf},
};

pub type TagError = Box<dyn std::error::Error + Send + Sync>;

// Lets get proper error message out of lofty
fn err<E: std::error::Error>(e: E) -> TagError {
    let mut msg = e.to_string();
    let mut source = e.source();
    while let Some(s) = source {
        msg.push_str(": ");
        msg.push_str(&s.to_string());
        source = s.source();
    }
    msg.into()
}

use chrono::NaiveDate;
use lofty::{
    config::{ParseOptions, WriteOptions},
    file::{AudioFile, FileType, TaggedFileExt},
    flac::FlacFile,
    mp4::{Atom, AtomData, AtomIdent, Mp4File},
    mpeg::MpegFile,
    ogg::{OpusFile, VorbisFile},
    picture::{Picture, PictureType},
    probe::Probe,
    tag::{Accessor, ItemKey, Tag},
};

use crate::models::{
    album::{Album, AlbumItem, AlbumItemPosition},
    track::TrackEdit,
    art::PictureType as Kind
};

fn parse_opts() -> ParseOptions {
    ParseOptions::new().max_junk_bytes(1 << 20)
}

fn write_opts() -> WriteOptions {
    WriteOptions::new().parse_options(parse_opts())
}

fn custom_name(key: ItemKey) -> Option<&'static str> {
    match key {
        ItemKey::Performer => Some("PERFORMER"),
        ItemKey::ComposerSortOrder => Some("COMPOSERSORT"),
        _ => None,
    }
}

const MP4_MEAN: &str = "com.apple.iTunes";

fn mp4_ident(name: &str) -> AtomIdent<'static> {
    AtomIdent::Freeform {
        mean: MP4_MEAN.into(),
        name: name.to_string().into(),
    }
}

/// Reads a custom field. `None` if absent or the format has no such storage.
fn read_custom(path: &Path, name: &str) -> Option<String> {
    let mut file = File::open(path).ok()?;
    let opts = parse_opts();
    let ft = FileType::from_path(path)?;
    match ft {
        FileType::Flac => {
            let f = FlacFile::read_from(&mut file, opts).ok()?;
            f.vorbis_comments()?.get(name).map(str::to_string)
        }
        FileType::Mpeg => {
            let f = MpegFile::read_from(&mut file, opts).ok()?;
            f.id3v2()?.get_user_text(name).map(str::to_string)
        }
        FileType::Mp4 => {
            let f = Mp4File::read_from(&mut file, opts).ok()?;
            let atom = f.ilst()?.get(&mp4_ident(name))?;
            atom.data().find_map(|d| match d {
                lofty::mp4::AtomData::UTF8(s) | lofty::mp4::AtomData::UTF16(s) => Some(s.clone()),
                _ => None,
            })
        }
        FileType::Opus => {
            let f = OpusFile::read_from(&mut file, opts).ok()?;
            f.vorbis_comments().get(name).map(str::to_string)
        }
        FileType::Vorbis => {
            let f = VorbisFile::read_from(&mut file, opts).ok()?;
            f.vorbis_comments().get(name).map(str::to_string)
        }
        _ => None,
    }
}

/// Reads the tags of `path` into a `TrackEdit`, ready to prefill the edit dialog.
/// Never invents data: a missing title falls back to the filename
/// (so the track passes validation), everything else stays blank.
pub fn read_track_edit(path: &Path, album_artist: &str, album_genre: &str) -> Result<TrackEdit, TagError> {
    let tagged = Probe::open(path)
        .map_err(err)?
        .options(parse_opts())
        .read()
        .map_err(err)?;
    let fallback_title = path
        .file_stem()
        .and_then(|s| s.to_str())
        .unwrap_or_default()
        .to_string();

    let Some(tag) = tagged.primary_tag().or_else(|| tagged.first_tag()) else {
        return Ok(TrackEdit {
            file_path: path.to_path_buf(),
            title: fallback_title,
            ..TrackEdit::default()
        });
    };

    let text = |key: ItemKey| {
        tag.get_string(key)
            .map(str::to_string)
            .or_else(|| custom_name(key).and_then(|n| read_custom(path, n)))
            .unwrap_or_default()
            .trim()
            .to_string()
    };

    let inherit = |value: String, album_value: &str| {
        if value == album_value.trim() {
            String::new()
        } else {
            value
        }
    };

    let multi = |key: ItemKey| {
        let v = all_values(tag, key);
        if v.is_empty() {
            custom_name(key)
                .and_then(|n| read_custom(path, n))
                .map(|s| split_values(&s).join(";"))
                .unwrap_or_default()
        } else {
            v
        }
    };

    let title = tag
        .title()
        .map(|t| t.trim().to_string())
        .filter(|t| !t.is_empty())
        .unwrap_or(fallback_title);

    let release_date = text(ItemKey::RecordingDate);
    let release_date = release_date
        .get(..10)
        .filter(|d| NaiveDate::parse_from_str(d, "%Y-%m-%d").is_ok())
        .unwrap_or_default()
        .to_string();

    Ok(TrackEdit {
        file_path: path.to_path_buf(),
        title,
        artist: inherit(all_values(tag, ItemKey::TrackArtist), &split_values(album_artist).join(";")),
        genre: inherit(all_values(tag, ItemKey::Genre), &split_values(album_genre).join(";")),
        release_date,
        performer: multi(ItemKey::Performer),
        composer: multi(ItemKey::Composer),
        lyricist: multi(ItemKey::Lyricist),
        remixer: multi(ItemKey::Remixer),
        sort_album_title: text(ItemKey::AlbumTitleSortOrder),
        sort_album_artist: text(ItemKey::AlbumArtistSortOrder),
        sort_composer: text(ItemKey::ComposerSortOrder),
        sort_performer: text(ItemKey::TrackArtistSortOrder),
        sort_track_title: text(ItemKey::TrackTitleSortOrder),
    })
}

/// Outcome of writing one track's file.
#[derive(Debug)]
pub struct WriteReport {
    /// Index into `album.get_items()`.
    pub index: usize,
    pub path: PathBuf,
    pub result: Result<(), TagError>,
    /// Fields this file's tag format has no way to store at all
    /// (not even as a custom field), so they were left out.
    ///
    /// Empty for the common formats.
    pub unsupported: Vec<&'static str>,
}

#[derive(Debug, Default)]
pub struct WriteSummary {
    pub reports: Vec<WriteReport>,
    /// Set when the album has cover art configured but the image could not be read;
    /// the tags were still written, just without the picture.
    pub art_error: Option<String>,
}

impl WriteSummary {
    pub fn failures(&self) -> impl Iterator<Item = &WriteReport> {
        self.reports.iter().filter(|r| r.result.is_err())
    }
}

/// Sets (`Some`) or removes (`None`) a custom field in the file.
/// Returns `Ok(false)` if this format has no place to store it.
fn write_custom(path: &Path, name: &str, value: Option<&str>) -> Result<bool, TagError> {
    let mut file = File::options().read(true).write(true).open(path)?;
    let parse_options = parse_opts();
    let ft = FileType::from_path(path);
    match ft {
        Some(FileType::Mpeg) => {
            let mut f = MpegFile::read_from(&mut file, parse_options).map_err(err)?;
            let Some(tag) = f.id3v2_mut() else {
                return Ok(value.is_none());
            };
            tag.remove_user_text(name);
            if let Some(v) = value {
                tag.insert_user_text(name.to_string(), v.to_string());
            }
            f.save_to_path(path, write_opts()).map_err(err)?;
        }
        Some(FileType::Mp4) => {
            let mut f = Mp4File::read_from(&mut file, parse_options).map_err(err)?;
            let Some(ilst) = f.ilst_mut() else {
                return Ok(value.is_none());
            };
            let ident = mp4_ident(name);
            drop(ilst.remove(&ident));
            if let Some(v) = value {
                ilst.replace_atom(Atom::new(ident, AtomData::UTF8(v.to_string())));
            }
            f.save_to_path(path, write_opts()).map_err(err)?;
        }
        Some(FileType::Flac) => {
            let mut f = FlacFile::read_from(&mut file, parse_options).map_err(err)?;
            let Some(vc) = f.vorbis_comments_mut() else {
                return Ok(value.is_none());
            };
            drop(vc.remove(name));
            if let Some(v) = value {
                vc.push(name.to_string(), v.to_string());
            }
            f.save_to_path(path, write_opts()).map_err(err)?;
        }
        Some(FileType::Vorbis) => {
            let mut f = VorbisFile::read_from(&mut file, parse_options).map_err(err)?;
            let vc = f.vorbis_comments_mut();
            drop(vc.remove(name));
            if let Some(v) = value {
                vc.push(name.to_string(), v.to_string());
            }
            f.save_to_path(path, write_opts()).map_err(err)?;
        }
        Some(FileType::Opus) => {
            let mut f = OpusFile::read_from(&mut file, parse_options).map_err(err)?;
            let vc = f.vorbis_comments_mut();
            drop(vc.remove(name));
            if let Some(v) = value {
                vc.push(name.to_string(), v.to_string());
            }
            f.save_to_path(path, write_opts()).map_err(err)?;
        }
        _ => return Ok(value.is_none()),
    }
    Ok(true)
}

/// Sets `key` to `value`, or removes it when `value` is `None` - so clearing a field
/// also clears it in the file instead of leaving stale data.
/// Returns `false` only if a value could not be stored in this format at all.
fn put(tag: &mut Tag, key: ItemKey, value: Option<&str>) -> bool {
    tag.remove_key(key);
    match value {
        None => true,
        Some(v) => tag.insert_text(key, v.to_string()),
    }
}

fn write_track_inner(
    album: &Album,
    track: &crate::models::track::Track,
    position: Option<AlbumItemPosition>,
    pictures: Option<&[Picture]>,
    unsupported: &mut Vec<&'static str>,
    write_position: bool,
) -> Result<(), TagError> {
    let path = &track.file_path;
    let mut tagged = Probe::open(path)
        .map_err(err)?
        .options(parse_opts())
        .read()
        .map_err(err)?;

    if tagged.primary_tag().is_none() {
        let tag_type = tagged.primary_tag_type();
        tagged.insert_tag(Tag::new(tag_type));
    }

    let is_mpeg = tagged.file_type() == FileType::Mpeg;

    let tag = tagged
        .primary_tag_mut()
        .expect("a tag was inserted just above if none existed");

    let non_empty = |s: String| Some(s).filter(|s| !s.is_empty());

    tag.set_title(track.title.clone());
    put(tag, ItemKey::TrackArtist, non_empty(connect_values(track.effective_artist(album))).as_deref());
    tag.set_album(album.title.clone());
    put(tag, ItemKey::Genre, non_empty(connect_values(track.effective_genre(album))).as_deref());
    put(tag, ItemKey::AlbumArtist, non_empty(connect_values(&album.album_artist)).as_deref());

    if let Some(position) = position {
        if let Some(n) = position.track
            && write_position
        {
            tag.set_track(n);
        }
        match position.disk {
            // No disc grouping (or before the first Disk): don't claim a disc.
            crate::models::track::DiscLabel::Ungrouped | crate::models::track::DiscLabel::Unassigned => {
                tag.remove_disk()
            }
            crate::models::track::DiscLabel::Numbered(n) => tag.set_disk(n),
        }
    }

    // A track's own date wins; otherwise the album's, if it has one.
    let date = track
        .release_date
        .or(album.release_date)
        .map(|d| d.format("%Y-%m-%d").to_string());
    let year = track
        .release_date
        .or(album.release_date)
        .map(|d| d.format("%Y").to_string());
    let performer = joined(&track.performer);
    let composer = joined(&track.composer);
    let lyricist = joined(&track.lyricist);
    let remixer = joined(&track.remixer);
    let fields: [(&'static str, ItemKey, Option<&str>); 10] = [
        ("release date", ItemKey::RecordingDate, date.as_deref()),
        ("performer", ItemKey::Performer, performer.as_deref()),
        ("composer", ItemKey::Composer, composer.as_deref()),
        ("lyricist", ItemKey::Lyricist, lyricist.as_deref()),
        ("remixer", ItemKey::Remixer, remixer.as_deref()),
        ("sort album title", ItemKey::AlbumTitleSortOrder, track.sort_album_title.as_deref()),
        ("sort album artist", ItemKey::AlbumArtistSortOrder, track.sort_album_artist.as_deref()),
        ("sort composer", ItemKey::ComposerSortOrder, track.sort_composer.as_deref()),
        ("sort performer", ItemKey::TrackArtistSortOrder, track.sort_performer.as_deref()),
        ("sort track title", ItemKey::TrackTitleSortOrder, track.sort_track_title.as_deref()),
    ];
    let mut custom: Vec<(&'static str, &'static str, Option<String>)> = Vec::new();
    for (name, key, value) in fields {
        let stored = put(tag, key, value);
        match custom_name(key) {
            Some(cn) if !stored || value.is_none() => {
                custom.push((name, cn, value.map(str::to_string)));
            }
            None if !stored => unsupported.push(name),
            None | Some(_) => {}
        }
    }

    // Year is best-effors: formats with a separate year frame (e.g. ID3v2.3) get it,
    // ID3v2.4 has none and the recording date already carries the year.
    let _ = put(tag, ItemKey::Year, year.as_deref());
    
    if is_mpeg {
        if let Some(pictures) = pictures {
            while !tag.pictures().is_empty() {
                tag.remove_picture(0);
            }
            for p in pictures {
                tag.push_picture(p.clone());
            }
        }
    } else if !album.art.is_empty() {
        unsupported.push("album art");
    }

    tagged.save_to_path(path, write_opts()).map_err(err)?;

    for (label, cn, value) in custom {
        if value.is_none() && read_custom(path, cn).is_none() {
            continue;
        }
        if !write_custom(path, cn, value.as_deref())? {
            unsupported.push(label);
        }
    }
    Ok(())
}

fn write_track(
    album: &Album,
    track: &crate::models::track::Track,
    position: Option<AlbumItemPosition>,
    pictures: Option<&[Picture]>,
    write_position: bool,
) -> (Result<(), TagError>, Vec<&'static str>) {
    let mut unsupported = Vec::new();
    let result = write_track_inner(album, track, position, pictures, &mut unsupported, write_position);
    (result, unsupported)
}

/// File extension for an embedded picture: from its MIME type,
/// or sniffed from the first bytes when the tag didn't say.
#[deprecated]
fn picture_extension(picture: &Picture) -> Option<&'static str> {
    match picture.mime_type() {
        Some(lofty::picture::MimeType::Png) => return Some("png"),
        Some(lofty::picture::MimeType::Jpeg) => return Some("jpg"),
        Some(lofty::picture::MimeType::Gif) => return Some("gif"),
        Some(lofty::picture::MimeType::Bmp) => return Some("bmp"),
        _ => {}
    }

    let data = picture.data();
    if data.starts_with(&[0x89, b'P', b'N', b'G']) {
        Some("png")
    } else if data.starts_with(&[0xFF, 0xD8, 0xFF]) {
        Some("jpg")
    } else if data.starts_with(b"GIF8") {
        Some("gif")
    } else if data.starts_with(b"BMP") {
        Some("bmp")
    } else {
        None
    }
}

/// Saves the front cover embedded in `audio` (or, failing that, the first picture)
/// as `<dest_dir>/<stem>.<ext>` and returns the new path.
/// `Ok(None)` means the file simply has no usable picture.
#[deprecated]
pub fn extract_cover(audio: &Path, dest_dir: &Path, stem: &str) -> Result<Option<PathBuf>, TagError> {
    let tagged = Probe::open(audio)
        .map_err(err)?
        .options(parse_opts())
        .read()
        .map_err(err)?;

    let mut best: Option<&Picture> = None;
    for tag in tagged.tags() {
        for picture in tag.pictures() {
            if picture_extension(picture).is_none() {
                continue;
            }
            if picture.pic_type() == PictureType::CoverFront {
                best = Some(picture);
                break;
            }
            best = best.or(Some(picture));
        }
        if best.is_some_and(|p| p.pic_type() == PictureType::CoverFront) {
            break;
        }
    }

    let Some(picture) = best else {
        return Ok(None);
    };
    let extension = picture_extension(picture).expect("filtered above");

    std::fs::create_dir_all(dest_dir)?;
    let dest = dest_dir.join(format!("{stem}.{extension}"));
    std::fs::write(&dest, picture.data())?;
    Ok(Some(dest))
}

/// Writes the album's metadata to every Track's file. Disk and Voids have no
/// file and are skipped; one failing file never stops the others.
///
/// Track numbers come from `item_positions()`, so Voids leave real gaps in the numbering.
/// No totals are written (track/disc totals are ambiguous with gaps).
pub fn write_album_tags(album: &Album, save_position: bool) -> WriteSummary {
    write_album_tags_with(album, save_position, &crate::storage::art_path)
}

pub fn write_album_tags_with(
    album: &Album,
    save_position: bool,
    resolve: &dyn Fn(&str) -> Option<PathBuf>,
) -> WriteSummary {
    let mut summary = WriteSummary::default();
    let pictures = match load_pictures(album, resolve) {
        Ok(p) => Some(p),
        Err(e) => { summary.art_error = Some(e); None }
    };

    let positions = album.item_positions();
    for (index, (item, position)) in album.get_items().iter().zip(positions).enumerate() {
        let AlbumItem::Track(track) = item else {
            continue;
        };
        let (result, unsupported) = write_track(album, track, position, pictures.as_deref(), save_position);
        summary.reports.push(WriteReport {
            index,
            path: track.file_path.clone(),
            result,
            unsupported,
        });
    }

    summary
}

pub fn split_values(value: &str) -> Vec<String> {
    value
        .split([';', '|', '\0'])
        .map(str::trim)
        .filter(|p| !p.is_empty())
        .map(str::to_string)
        .collect()
}

fn connect_values(value: &str) -> String {
    split_values(value).join("\0")
}

fn all_values(tag: &Tag, key: ItemKey) -> String {
    tag.get_strings(key)
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .collect::<Vec<_>>()
        .join(";")
}

fn joined(v: &Option<String>) -> Option<String> {
    v.as_deref().map(connect_values).filter(|s| !s.is_empty())
}

fn load_pictures(album: &Album, resolve: &dyn Fn(&str) -> Option<PathBuf>) -> Result<Vec<Picture>, String> {
    album.art.iter().map(|e| {
        let path = resolve(&e.hash)
            .ok_or_else(|| format!("stored image {} is missing", &e.hash[..8.min(e.hash.len())]))?;
        let mut pic = Picture::from_reader(&mut File::open(&path).map_err(|e| e.to_string())?)
            .map_err(|e| e.to_string())?;
        pic.set_pic_type(Kind::lofty_type(e.kind));
        Ok(pic)
    }).collect()
}

/// Every picture embedded in `audio`, in file order. Pictures whose bytes
/// aren't a supported image are skipped and counted.
pub fn extract_pictures(audio: &Path) -> Result<(Vec<(Kind, Vec<u8>)>, usize), TagError> {
    let tagged = Probe::open(audio).map_err(err)?.options(parse_opts()).read().map_err(err)?;
    let Some(tag) = tagged.primary_tag().or_else(|| tagged.first_tag()) else {
        return Ok((Vec::new(), 0));
    };
    let (mut out, mut skipped) = (Vec::new(), 0);
    for p in tag.pictures() {
        if crate::storage::image_ext(p.data()).is_some() {
            out.push((Kind::albumcard_type(p.pic_type()), p.data().to_vec()));
        } else {
            skipped += 1;
        }
    }
    Ok((out, skipped))
}
