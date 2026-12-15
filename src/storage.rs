use std::{
    fs::self, io::{self, Write}, path::{Path, PathBuf}, time::SystemTime,
};

use gtk::glib;
use uuid::Uuid;

use crate::{models::{album::Album}, sha};

fn albums_dir() -> PathBuf {
    glib::user_data_dir().join("albumcard").join("albums")
}

fn arts_dir() -> PathBuf {
    glib::user_data_dir().join("albumcard").join("arts")
}

fn ensure_album_dir() -> io::Result<PathBuf> {
    let dir = albums_dir();
    fs::create_dir_all(&dir)?;
    Ok(dir)
}

fn ensure_art_dir() -> io::Result<PathBuf> {
    let dir = arts_dir();
    fs::create_dir_all(&dir)?;
    Ok(dir)
}

/// Writes `album` to `{id}.json` in the albums directory, creating the
/// directory on first use. Overwrites any existing file for the same id.
pub fn save_album(album: &Album) -> io::Result<()> {
    let dir = ensure_album_dir()?;
    let json = album.to_json().map_err(io::Error::other)?;
    fs::write(dir.join(format!("{}.json", album.id)), json)
}

/// Reads and parses a single album by id.
pub fn load_album(id: Uuid) -> io::Result<Album> {
    let json = fs::read_to_string(albums_dir().join(format!("{id}.json")))?;
    let mut album = Album::from_json(&json).map_err(io::Error::other)?;
    album.migrate_legacy_art();
    Ok(album)
}

pub fn list_albums() -> Vec<(Uuid, String)> {
    let Ok(dir) = ensure_album_dir() else {
        return Vec::new();
    };
    let Ok(read_dir) = fs::read_dir(&dir) else {
        return Vec::new();
    };

    let mut entries: Vec<(SystemTime, Uuid, String)> = Vec::new();
    for entry in read_dir.flatten() {
        let path = entry.path();
        if path.extension().and_then(|e| e.to_str()) != Some("json") {
            continue;
        };
        let Ok(json) = fs::read_to_string(&path) else {
            continue;
        };
        let Ok(album) = Album::from_json(&json) else {
            continue;
        };
        let modified = entry
            .metadata()
            .and_then(|m| m.modified())
            .unwrap_or(SystemTime::UNIX_EPOCH);
        entries.push((modified, album.id, album.title));
    }

    entries.sort_by_key(|a| std::cmp::Reverse(a.0));
    entries.into_iter().map(|(_, id, title)| (id, title)).collect()
}

pub fn delete_album(id: Uuid) -> io::Result<()> {
    fs::remove_file(albums_dir().join(format!("{id}.json")))?;

    // TODO: In next version (v4) delete!!!
    if let Some(dir) = dirs::cache_dir().map(|d| d.join("albumcard").join("covers"))
        && let Ok(entries) = fs::read_dir(dir)
    {
        for entry in entries.flatten() {
            if entry.path().file_stem().and_then(|s| s.to_str()) == Some(&id.to_string()) {
                let _ = fs::remove_file(entry.path());
            }
        }
    }
    // TODO: till here

    Ok(())
}

/// Stores the image under its content hash and returns the hash.
pub fn store_image(path: PathBuf) -> Result<String, String> {
    store_bytes(&fs::read(&path).map_err(|e| e.to_string())?)
}

pub fn store_bytes(bytes: &[u8]) -> Result<String, String> {
    store_bytes_in(&ensure_art_dir().map_err(|e| e.to_string())?, bytes)
}

pub fn store_bytes_in(dir: &Path, bytes: &[u8]) -> Result<String, String> {
    let ext = image_ext(bytes).ok_or("Not a PNG, JPEG, WebP, GIF or BMP image")?;
    let hash = sha::Sha256::from_bytes(bytes);
    fs::create_dir_all(dir).map_err(|e| e.to_string())?;
    let target = dir.join(format!("{hash}.{ext}"));
    if target.exists() {
        return Ok(hash);
    }

    let tmp = dir.join(format!(".{hash}.{}.tmp", std::process::id()));
    let written = (|| -> io::Result<()> {
        let mut f = fs::File::create(&tmp)?;
        f.write_all(bytes)?;
        f.sync_all()?;
        fs::rename(&tmp, &target)
    })();
    if let Err(e) = written {
        let _ = fs::remove_file(&tmp);
        return Err(e.to_string());
    }
    Ok(hash)
}

/// Path of a stored image, if it exists. Doesn't create anything.
pub fn art_path(hash: &str) -> Option<PathBuf> {
    let dir = arts_dir();
    ["png", "jpg", "jpeg", "webp", "gif", "bmp"]
        .iter()
        .map(|e| dir.join(format!("{hash}.{e}")))
        .find(|p| p.exists())
}

pub fn image_ext(buf: &[u8]) -> Option<&'static str> {
    match buf {
        [0x89, b'P', b'N', b'G', ..] => Some("png"),
        [0xFF, 0xD8, ..] => Some("jpg"),
        [b'R', b'I', b'F', b'F', _, _, _, _, b'W', b'E', b'B', b'P', ..] => Some("webp"),
        [b'G', b'I', b'F', b'8', ..] => Some("gif"),
        [b'B', b'M', ..] => Some("bmp"),
        _ => None,
    }
}
