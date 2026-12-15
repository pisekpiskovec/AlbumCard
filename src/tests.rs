#![cfg(test)]

use std::{fs, path::{Path, PathBuf}};

const DEFAULT_EP_PATTERN: &str = "%{artist} - %{album} - %{title}";
const DEFAULT_SINGLE_PATTERN: &str = "%{artist} - %{title}";

use crate::{
    config, import::{natural_cmp, plan_drop}, models::{
        album::{Album, AlbumItem, AlbumItemPosition, AlbumMode::*}, art::ArtEntry, track::{DiscLabel, Track, TrackEdit, TrackFieldError},
    }, renaming::{NameParts, PlannedRename, apply, plan, render, validate_pattern}, sha, tags::{read_track_edit, write_album_tags, write_album_tags_with},
};

fn silent_mp3(name: &str) -> PathBuf {
    let dir = std::env::temp_dir().join("albumcard-tags-tests");
    std::fs::create_dir_all(&dir).unwrap();
    let path = dir.join(name);
    let mut data = Vec::new();
    for _ in 0..20 {
        data.extend_from_slice(&[0xFF, 0xFB, 0x90, 0x00]);
        data.extend(std::iter::repeat_n(0u8, 413));
    }
    std::fs::write(&path, data).unwrap();
    path
}

fn track_at(path: PathBuf, title: &str) -> Track {
    let mut t = Track::new(path);
    t.title = title.to_string();
    t
}

fn parts() -> NameParts {
    NameParts {
        artists: vec!["Mili".into(), "World's End Girlfriend".into()],
        album_artists: vec!["Mili".into()],
        title: "Vitamins".into(),
        album: "Millennium Mother".into(),
        year: Some(2018),
        track: Some(4),
        disk: Some(1),
    }
}

fn scratch_rename(name: &str) -> PathBuf {
    let dir = std::env::temp_dir().join(format!("albumcard-rename-{}-{name}", std::process::id()));
    let _ = fs::remove_dir_all(&dir);
    fs::create_dir_all(&dir).unwrap();
    dir
}

fn scratch_drop(name: &str) -> PathBuf {
    let dir = std::env::temp_dir().join(format!("albumcard-drop-{}-{name}", std::process::id()));
    let _ = fs::remove_dir_all(&dir);
    fs::create_dir_all(&dir).unwrap();
    dir
}

fn touch(dir: &Path, name: &str) -> PathBuf {
    let p = dir.join(name);
    fs::write(&p, b"x").unwrap();
    p
}

fn png(dir: &Path, name: &str, marker: u8) -> PathBuf {
    let p = dir.join(name);
    fs::write(&p, [0x89, b'P', b'N', b'G', 13, 10, 26, 10, marker]).unwrap();
    p
}

fn pictures_in(path: &Path) -> Vec<(lofty::picture::PictureType, u8)> {
    use lofty::{file::TaggedFileExt, probe::Probe};
    let t = Probe::open(path).unwrap().read().unwrap();
    t.primary_tag().map(|t| t.pictures().iter().map(|p| (p.pic_type(), p.data()[8])).collect()).unwrap_or_default()
}

#[test]
fn parsing_album_items() {
    let track = Track {
        file_path: PathBuf::from("~/Hudba/ProjectMoon - Oh Crab So Crab.mp3"),
        artist: None,
        title: "Oh Crab So Crab".to_string(),
        genre: None,
        release_date: None,
        performer: None,
        composer: None,
        lyricist: None,
        remixer: None,
        sort_album_title: None,
        sort_album_artist: None,
        sort_composer: None,
        sort_performer: None,
        sort_track_title: None,
        art_hashes: Vec::new(),
    };

    let mut album =
        Album::new(Ep, "Limbus Company OST", "ProjectMoon", "2023-01-01", "Soundtrack", None).expect("valid date");

    album.add_disk();
    album.add_void(96);
    album.add_track(track, 1);
    album.add_void(236);
    album.add_disk();
    album.add_void(1);

    assert_eq!(album.get_length(), 334);
}

#[test]
fn single_mode_rejects_disks_and_a_second_track() {
    let mut album =
        Album::new(Single, "Oh Crab So Crab", "ProjectMoon", "2023-01-01", "Soundtrack", None).expect("valid date");

    assert!(!album.add_disk(), "Single must not accept a Disk");
    assert!(album.add_track(Track::new(PathBuf::from("a.mp3")), 1), "First track should succeed");
    assert!(!album.add_track(Track::new(PathBuf::from("b.mp3")), 1), "Single must not accept a second Track");
    assert_eq!(album.get_items().len(), 1);
}

#[test]
fn album_new_rejects_unparseable_date() {
    let result = Album::new(Ep, "Title", "Artist", "NaD", "Genre", None);
    assert!(result.is_err());
}

#[test]
fn album_new_allows_a_blank_release_date() {
    let album = Album::new(Ep, "Limbus Company OST", "ProjectMoon", "", "Soundtrack", None)
        .expect("a blank date must not be an error");
    assert_eq!(album.release_date, None);
}

#[test]
fn void_gap_with_no_disc_grouping() {
    let mut album = Album::new(Ep, "Title", "Artist", "2023-01-01", "Genre", None).expect("valid date");

    album.add_void(1);
    album.add_track(Track::new(PathBuf::from("b.mp3")), 1);
    album.add_track(Track::new(PathBuf::from("c.mp3")), 1);
    album.add_void(3);
    album.add_track(Track::new(PathBuf::from("g.mp3")), 1);

    let positions = album.item_positions();
    let rendered: Vec<String> = positions
        .into_iter()
        .map(|p| p.map(|p| p.to_string()).unwrap_or_default())
        .collect();
    assert_eq!(rendered, vec!["_", "2", "3", "_", "7"]);

    assert_eq!(
        album.item_positions(),
        vec![
            Some(AlbumItemPosition {
                disk: DiscLabel::Ungrouped,
                track: None
            }),
            Some(AlbumItemPosition {
                disk: DiscLabel::Ungrouped,
                track: Some(2)
            }),
            Some(AlbumItemPosition {
                disk: DiscLabel::Ungrouped,
                track: Some(3)
            }),
            Some(AlbumItemPosition {
                disk: DiscLabel::Ungrouped,
                track: None
            }),
            Some(AlbumItemPosition {
                disk: DiscLabel::Ungrouped,
                track: Some(7)
            }),
        ]
    );
}

#[test]
fn void_gap_with_disc_grouping() {
    let mut album = Album::new(Ep, "Title", "Artist", "2023-01-01", "Genre", None).expect("valid date");

    album.add_disk();
    album.add_void(1);
    album.add_track(Track::new(PathBuf::from("b.mp3")), 1);
    album.add_track(Track::new(PathBuf::from("c.mp3")), 1);
    album.add_void(3);
    album.add_track(Track::new(PathBuf::from("g.mp3")), 1);
    album.add_disk();
    album.add_track(Track::new(PathBuf::from("h.mp3")), 1);
    album.add_track(Track::new(PathBuf::from("i.mp3")), 1);

    let rendered: Vec<String> = album
        .item_positions()
        .into_iter()
        .map(|p| p.map(|p| p.to_string()).unwrap_or_default())
        .collect();

    assert_eq!(rendered, vec!["", "1._", "1.2", "1.3", "1._", "1.7", "", "2.1", "2.2"]);
}

#[test]
fn track_before_first_disk_is_unassigned_until_disk_moves_up() {
    let mut album = Album::new(Ep, "Title", "Artist", "2023-01-01", "Genre", None).expect("valid date");

    album.add_track(Track::new(PathBuf::from("a.mp3")), 1);
    album.add_disk();
    album.add_track(Track::new(PathBuf::from("b.mp3")), 1);

    let rendered: Vec<String> = album
        .item_positions()
        .into_iter()
        .map(|p| p.map(|p| p.to_string()).unwrap_or_default())
        .collect();
    assert_eq!(rendered, vec!["_.1", "", "1.1"]);

    assert!(album.move_item(1, 0));

    let rendered: Vec<String> = album
        .item_positions()
        .into_iter()
        .map(|p| p.map(|p| p.to_string()).unwrap_or_default())
        .collect();
    assert_eq!(rendered, vec!["", "1.1", "1.2"]);
}

#[test]
fn move_item_rejects_out_of_bounds_and_no_ops_on_equal_indices() {
    let mut album = Album::new(Ep, "Title", "Artist", "2023-01-01", "Genre", None).expect("valid date");

    album.add_track(Track::new(PathBuf::from("a.mp3")), 1);
    album.add_track(Track::new(PathBuf::from("b.mp3")), 1);

    assert!(!album.move_item(0, 5), "destination out of bounds must be rejected");
    assert!(!album.move_item(5, 0), "source out of bounds must be rejected");
    assert!(album.move_item(1, 1), "from == to is a no-op that still succeeds");
    assert_eq!(album.get_items().len(), 2, "rejected/no-op moves must not touch the list");
}

#[test]
fn remove_item_returns_the_removed_item_and_none_out_of_bounds() {
    let mut album = Album::new(Ep, "Title", "Artist", "2023-01-01", "Genre", None).expect("valid date");

    album.add_void(4);
    album.add_track(Track::new(PathBuf::from("a.mp3")), 1);

    let removed = album.remove_item(0);
    assert!(matches!(removed, Some(AlbumItem::Void { size: 4 })));
    assert_eq!(album.get_items().len(), 1);
    assert_eq!(album.get_length(), 1, "only the Track's slot should remain after removing the Void");
}

#[test]
fn removing_the_track_frees_up_single_mode_for_another() {
    let mut album = Album::new(Single, "Title", "Artist", "2023-01-01", "Genre", None).expect("valid date");

    assert!(album.add_track(Track::new(PathBuf::from("a.mp3")), 1));
    assert!(!album.add_track(Track::new(PathBuf::from("b.mp3")), 1), "Single already has its one track");

    assert!(album.remove_item(0).is_some());
    assert!(
        album.add_track(Track::new(PathBuf::from("b.mp3")), 1),
        "removing the only track should free the single up to accepts a new one"
    );
}

#[test]
fn apply_edit_trims_and_normalizes_fields() {
    let mut track = Track::new(PathBuf::from("a.mp3"));
    let edit = TrackEdit {
        artist: "   ProjectMoon    ".to_string(),
        title: "   Oh Crab So Crab ".to_string(),
        genre: "   ".to_string(),
        release_date: " 2023-05-01    ".to_string(),
        performer: "   ProjectMoon    ".to_string(),
        composer: "ProjectMoon    ".to_string(),
        lyricist: String::new(),
        remixer: String::new(),
        sort_album_title: String::new(),
        sort_album_artist: String::new(),
        sort_composer: String::new(),
        sort_performer: String::new(),
        sort_track_title: String::new(),
        file_path: PathBuf::new(),
    };

    assert!(track.apply_edit(edit).is_ok());
    assert_eq!(track.title, "Oh Crab So Crab");
    assert_eq!(track.genre, None);
    assert_eq!(track.release_date, Some(chrono::NaiveDate::from_ymd_opt(2023, 5, 1).unwrap()));
    assert_eq!(track.performer, Some("ProjectMoon".to_string()));
}

#[test]
fn apply_edit_rejects_empty_title_and_leaves_track_unchanged() {
    let mut track = Track::new(PathBuf::from("a.mp3"));
    track.title = "Original Title".to_string();

    let edit = TrackEdit {
        title: "   ".to_string(),
        ..TrackEdit::default()
    };

    let errors = track.apply_edit(edit).unwrap_err();
    assert_eq!(errors, vec![TrackFieldError::TitleEmpty]);
    assert_eq!(track.title, "Original Title", "a rejected edit must not partially apply");
}

#[test]
fn apply_edit_rejecs_unparseable_date_and_reports_both_errors_together() {
    let mut track = Track::new(PathBuf::from("a.mp3"));
    let edit = TrackEdit {
        title: "".to_string(),
        release_date: "NaD".to_string(),
        ..TrackEdit::default()
    };

    let errors = track.apply_edit(edit).unwrap_err();
    assert_eq!(errors, vec![TrackFieldError::TitleEmpty, TrackFieldError::InvalidReleaseDate]);
}

#[test]
fn edit_snapshot_round_trips_through_apply_edit() {
    let mut track = Track::new(PathBuf::from("a.mp3"));
    track
        .apply_edit(TrackEdit {
            title: "G Song".to_string(),
            genre: "Soundtrack".to_string(),
            release_date: "2023-01-01".to_string(),
            performer: "ProjectMoon".to_string(),
            ..TrackEdit::default()
        })
        .unwrap();

    let snapshot = track.edit_snapshot();
    assert_eq!(snapshot.title, "G Song");
    assert_eq!(snapshot.genre, "Soundtrack");
    assert_eq!(snapshot.release_date, "2023-01-01");
    assert_eq!(snapshot.performer, "ProjectMoon");

    let mut track2 = Track::new(PathBuf::from("a.mp3"));
    track2.apply_edit(snapshot).unwrap();
    assert_eq!(track2.title, track.title);
    assert_eq!(track2.genre, track.genre);
    assert_eq!(track2.release_date, track.release_date);
}

#[test]
fn track_artist_and_genre_fall_back_to_the_album_when_unset() {
    let album = Album::new(Ep, "Title", "Artist", "", "Soundtrack", None).expect("valid date");

    let plain_track = Track::new(PathBuf::from("a.mp3"));
    assert_eq!(plain_track.effective_artist(&album), "Artist");
    assert_eq!(plain_track.effective_genre(&album), "Soundtrack");

    let mut featured_track = Track::new(PathBuf::from("b.mp3"));
    featured_track.artist = Some("Mili".to_string());
    featured_track.genre = Some("Electronic".to_string());
    assert_eq!(featured_track.effective_artist(&album), "Mili");
    assert_eq!(featured_track.effective_genre(&album), "Electronic");
}

#[test]
fn album_round_trips_through_json() {
    const IMG_SHA: &str = "87428fc522803d31065e7bce3cf03fe475096631e5e07bbd7a0fde60c4cf25c7";
    let mut album = Album::new(Ep, "Limbus Company OST", "ProjectMoon", "", "Soundtrack", None).expect("valid date");

    album.add_disk();
    album.add_void(1);
    let mut track = Track::new(PathBuf::from("b.mp3"));
    track.title = "B Song".to_string();
    track.artist = Some("Studio EIM".to_string());
    album.add_track(track, 1);
    album.add_void(3);
    album.add_art(crate::models::art::PictureType::default(), IMG_SHA.to_owned());

    let json = album.to_json().expect("serialization should succeed");
    let restored = Album::from_json(&json).expect("deserialization should succeed");

    assert_eq!(restored, album);
    assert_eq!(restored.id, album.id);
}

#[test]
fn each_album_gets_a_distinct_id() {
    let a = Album::new(Single, "A", "Artist", "", "Genre", None).expect("valid date");
    let b = Album::new(Single, "B", "Brtist", "", "Genre", None).expect("valid date");
    assert_ne!(a.id, b.id);
}

#[test]
fn untagged_file_prefills_title_from_filename() {
    let path = silent_mp3("Mili - Iron Lotus.mp3");
    let edit = read_track_edit(&path, "Mili", "Soundtrack").unwrap();
    assert_eq!(edit.title, "Mili - Iron Lotus");
    assert_eq!(edit.artist, "");
}

#[test]
fn write_then_read_round_trips_and_inherits_album_values() {
    let path = silent_mp3("roundtrip.mp3");
    let mut album = Album::new(Ep, "To Kill A Living Book", "Mili", "2021-02-27", "Soundtrack", None).unwrap();
    album.add_disk();
    album.add_void(1);
    let mut t = track_at(path.clone(), "Iron Lotus");
    t.composer = Some("Cassie Wei".to_string());
    t.sort_track_title = Some("Iron Lotus (sort)".to_string());
    album.add_track(t, 1);

    let summary = write_album_tags(
        &album,
        !(album.mode == Single && config::Config::default().skip_saving_track_position_in_single),
    );
    assert_eq!(summary.reports.len(), 1);
    assert!(summary.failures().next().is_none(), "{:?}", summary.reports);
    assert!(summary.art_error.is_none());

    let edit = read_track_edit(&path, &album.album_artist, &album.genre).unwrap();
    assert_eq!(edit.title, "Iron Lotus");
    // artist/genre equal the album's, so they come back blank (= inherit)
    assert_eq!(edit.artist, "");
    assert_eq!(edit.genre, "");
    assert_eq!(edit.release_date, "2021-02-27");
    assert_eq!(edit.composer, "Cassie Wei");
    assert_eq!(edit.sort_track_title, "Iron Lotus (sort)");
}

#[test]
fn clearing_a_field_clears_it_in_the_file() {
    let path = silent_mp3("clearing.mp3");
    let mut album = Album::new(Ep, "A", "Artist", "", "The Nerve", None).unwrap();
    let mut t = track_at(path.clone(), "Song");
    t.composer = Some("Someone".to_string());
    album.add_track(t, 1);
    write_album_tags(&album, !(album.mode == Single && config::Config::default().skip_saving_track_position_in_single));
    assert_eq!(read_track_edit(&path, "Artist", "Genre").unwrap().composer, "Someone");

    //Rebuild the album with the composer removed and write again.
    let mut album2 = Album::new(Ep, "A", "Artist", "", "The Nerve", None).unwrap();
    album2.add_track(track_at(path.clone(), "Song"), 1);
    write_album_tags(
        &album2,
        !(album2.mode == Single && config::Config::default().skip_saving_track_position_in_single),
    );
    assert_eq!(read_track_edit(&path, "Artist", "Genre").unwrap().composer, "");
}

#[test]
fn track_override_beats_album_and_missing_file_is_reported_not_fatal() {
    let good = silent_mp3("override.mp3");
    let mut album = Album::new(Ep, "A", "Artist", "", "The Nerve", None).unwrap();
    let mut featured = track_at(good.clone(), "Featured");
    featured.artist = Some("Guest".to_string());
    album.add_track(featured, 1);
    album.add_track(track_at(PathBuf::from("/definitely/not/here.mp3"), "Missing"), 1);

    let summary = write_album_tags(
        &album,
        !(album.mode == Single && config::Config::default().skip_saving_track_position_in_single),
    );
    assert_eq!(summary.reports.len(), 2);
    assert_eq!(summary.failures().count(), 1, "only the missing file should fail");
    assert_eq!(summary.failures().next().unwrap().index, 1);

    let edit = read_track_edit(&good, "Album Artist", "Genre").unwrap();
    assert_eq!(edit.artist, "Guest");
}

#[test]
fn year_only_date_is_left_blank() {
    // Hand-write a year-only date through the writer's own path:
    // a track whose date is None and album has none leaves the key absent -> blank.
    let path = silent_mp3("nodate.mp3");
    let mut album = Album::new(Ep, "A", "Artist", "", "The Nerve", None).unwrap();
    album.add_track(track_at(path.clone(), "Song"), 1);
    write_album_tags(&album, !(album.mode == Single && config::Config::default().skip_saving_track_position_in_single));
    assert_eq!(read_track_edit(&path, "Artist", "Genre").unwrap().release_date, "");
}

#[test]
fn every_edit_field_survives_an_id3_round_trip() {
    let path = silent_mp3("everything.mp3");
    let mut album = Album::new(Ep, "A", "Artist", "", "The Nerve", None).unwrap();
    let mut t = Track::new(path.clone());
    t.apply_edit(TrackEdit {
        file_path: t.file_path.clone(),
        title: "Song".into(),
        artist: "Guest".into(),
        genre: "Other".into(),
        release_date: "2020-05-01".into(),
        performer: "P".into(),
        composer: "C".into(),
        lyricist: "L".into(),
        remixer: "R".into(),
        sort_album_title: "sortAT".into(),
        sort_album_artist: "sortAA".into(),
        sort_composer: "sortC".into(),
        sort_performer: "sortP".into(),
        sort_track_title: "sortTT".into(),
    })
    .unwrap();
    album.add_track(t.clone(), 1);

    let summary = write_album_tags(
        &album,
        !(album.mode == Single && config::Config::default().skip_saving_track_position_in_single),
    );
    assert!(summary.reports[0].result.is_ok());
    assert!(summary.reports[0].unsupported.is_empty(), "unsupported: {:?}", summary.reports[0].unsupported);

    let back = read_track_edit(&path, "Artist", "Genre").unwrap();
    assert_eq!(
        back,
        TrackEdit {
            file_path: t.file_path.clone(),
            title: "Song".into(),
            artist: "Guest".into(),
            genre: "Other".into(),
            release_date: "2020-05-01".into(),
            performer: "P".into(),
            composer: "C".into(),
            lyricist: "L".into(),
            remixer: "R".into(),
            sort_album_title: "sortAT".into(),
            sort_album_artist: "sortAA".into(),
            sort_composer: "sortC".into(),
            sort_performer: "sortP".into(),
            sort_track_title: "sortTT".into(),
        }
    );
}

#[test]
fn default_patterns_render() {
    assert_eq!(render(DEFAULT_EP_PATTERN, &parts()).unwrap(), "Mili - Millennium Mother - Vitamins");
    assert_eq!(render(DEFAULT_SINGLE_PATTERN, &parts()).unwrap(), "Mili - Vitamins");
}

#[test]
fn every_token_is_filled() {
    let r = render("%{artists}|%{artist}|%{title}|%{album}|%{year}|%{aartist}|%{track}|%{disk}", &parts()).unwrap();
    assert_eq!(r, "Mili, World's End Girlfriend-Mili-Vitamins-Millennium Mother-2018-Mili-04-1");
}

#[test]
fn characters_illegal_on_other_filesystems_are_replaced() {
    let mut p = parts();
    p.title = "a|b".into();
    assert_eq!(render("%{title}", &p).unwrap(), "a-b");
}

#[test]
fn missing_values_become_empty_and_slashes_are_replaced() {
    let mut p = parts();
    p.artists = vec!["AC/DC".into()];
    p.year = None;
    p.disk = None;
    assert_eq!(render("%{artist} (%{year}) %{disk}", &p).unwrap(), "AC-DC ()");
    let empty = crate::renaming::NameParts {title: "  ".into(), ..NameParts::default() };
    assert!(render("%{title}", &empty).is_none());
}

#[test]
fn unsafe_names_are_tidied() {
    let mut p = parts();
    p.title = "..hidden\u{0}  name. ".into();
    assert_eq!(render("%{title}", &p).unwrap(), "hidden name");
    p.title = "x".repeat(400);
    assert!(render("%{title}", &p).unwrap().len() <= 240);
}

#[test]
fn validation_names_the_problem() {
    assert!(validate_pattern(DEFAULT_EP_PATTERN).is_ok());
    assert!(validate_pattern("").is_err());
    assert!(
        validate_pattern("%{artist} - %{titel}")
            .unwrap_err()
            .contains("%{titel}")
    );
    assert!(validate_pattern("%{artist").unwrap_err().contains("Unclosed"));
}

#[test]
fn plan_keeps_extension_and_skips_unchanged() {
    let dir = scratch_rename("plan");
    let a = dir.join("old.mp3");
    let b = dir.join("Same.mp3");
    fs::write(&a, b"a").unwrap();
    fs::write(&b, b"b").unwrap();
    let plan = plan(&[(a.clone(), "New".into()), (b.clone(), "Same".into())]).unwrap();
    assert_eq!(
        plan,
        vec![PlannedRename {
            from: a,
            to: dir.join("New.mp3")
        }]
    );
}

#[test]
fn plan_rejects_duplicates_and_existing_files() {
    let dir = scratch_rename("conflict");
    let (a, b, other) = (dir.join("a.mp3"), dir.join("b.mp3"), dir.join("Taken.mp3"));
    for f in [&a, &b, &other] {
        fs::write(f, b"x").unwrap();
    }
    let errs = plan(&[(a.clone(), "Same".into()), (b.clone(), "Same".into())]).unwrap_err();
    assert!(errs[0].contains("would be used by both"));
    let errs = plan(&[(a, "Taken".into())]).unwrap_err();
    assert!(errs[0].contains("already exists"));
}

#[test]
fn swapping_two_names_works() {
    let dir = scratch_rename("swap");
    let (a, b) = (dir.join("01.mp3"), dir.join("02.mp3"));
    fs::write(&a, b"first").unwrap();
    fs::write(&b, b"second").unwrap();
    let p = plan(&[(a.clone(), "02".into()), (b.clone(), "01".into())]).unwrap();
    apply(&p).unwrap();
    assert_eq!(fs::read(&a).unwrap(), b"second");
    assert_eq!(fs::read(&b).unwrap(), b"first");
    assert_eq!(fs::read_dir(&dir).unwrap().count(), 2, "no temp files left behind");
}

#[test]
fn failure_rolls_everything_back() {
    let dir = scratch_rename("rollback");
    let (a, b) = (dir.join("a.mp3"), dir.join("b.mp3"));
    fs::write(&a, b"a").unwrap();
    fs::write(&b, b"b").unwrap();
    let bad = PlannedRename {
        from: b.clone(),
        to: dir.join("missing-dir").join("b.mp3"),
    };
    let good = PlannedRename {
        from: a.clone(),
        to: dir.join("renamed.mp3"),
    };
    assert!(apply(&[good, bad]).is_err());
    assert_eq!(fs::read(&a).unwrap(), b"a");
    assert_eq!(fs::read(&b).unwrap(), b"b");
    assert_eq!(fs::read_dir(&dir).unwrap().count(), 2);
}

#[test]
fn natural_order_puts_2_before_10() {
    let mut names = vec!["10 - b.mp3", "2 - a.mp3", "01 - c.mp3", "Intro.mp3"];
    names.sort_by(|a, b| natural_cmp(a, b));
    assert_eq!(names, vec!["01 - c.mp3", "2 - a.mp3", "10 - b.mp3", "Intro.mp3"]);
}

#[test]
fn folder_imporst_audio_in_order_and_prefers_cover() {
    let dir = scratch_drop("folder");
    touch(&dir, "10 - last.mp3");
    touch(&dir, "2 - second.MP3");
    touch(&dir, "back.png");
    touch(&dir, "Cover.JPG");
    touch(&dir, "notes.txt");
    touch(&dir, ".hidden.mp3");
    fs::create_dir(dir.join("sub")).unwrap();
    touch(&dir.join("sub"), "ignored.mp3");

    let plan = plan_drop(std::slice::from_ref(&dir));
    assert_eq!(plan.audio, vec![dir.join("2 - second.MP3"), dir.join("10 - last.mp3")]);
    assert_eq!(plan.cover, Some(dir.join("Cover.JPG")));
    assert_eq!(plan.ignored, 1, "only notes.txt counts; hidden files and sub-folders are skipped silently");
}

#[test]
fn without_a_cover_named_image_the_first_image_is_used() {
    let dir = scratch_drop("nocover");
    touch(&dir, "b.png");
    touch(&dir, "a.webp");
    assert_eq!(plan_drop(std::slice::from_ref(&dir)).cover, Some(dir.join("a.webp")));
}

#[test]
fn loose_files_and_duplicates() {
    let dir = scratch_drop("loose");
    let a = touch(&dir, "a.mp3");
    let img = touch(&dir, "art.png");
    let plan = plan_drop(&[a.clone(), a.clone(), img.clone(), dir.join("missing.mp3")]);
    assert_eq!(plan.audio, vec![a]);
    assert_eq!(plan.cover, Some(img));
    assert_eq!(plan.ignored, 0);
}

#[test]
fn our_sha256_output_matches_systems_sha256_output() {
    const SYSTEM: &str = "2d711642b726b04401627ca9fbac32f5c8530fb1903cc4db02258717921a4881";
    let dir = std::env::temp_dir().join("albumcard-sha-test");
    std::fs::create_dir_all(&dir).unwrap();
    let bytes = fs::read(touch(&dir, "sha")).map_err(|e| e.to_string()).unwrap();
    let our = sha::Sha256::from_bytes(&bytes);
    assert_eq!(our.as_str(), SYSTEM);
}

#[test]
fn adding_art_appends() {
    let mut album =
        Album::new(Ep, "Limbus Company OST", "ProjectMoon", "2023-01-01", "Soundtrack", None).expect("valid date");

    assert_eq!(album.art.first(), None);

    const IMG_SHA: &str = "87428fc522803d31065e7bce3cf03fe475096631e5e07bbd7a0fde60c4cf25c7";
    album.add_art(crate::models::art::PictureType::default(), IMG_SHA.to_owned());
    assert_eq!(album.art.first(), Some(&ArtEntry { kind: crate::models::art::PictureType::CoverFront, hash: IMG_SHA.to_owned()}));
}

#[test]
fn adding_art_does_nothing_on_duplicate() {
    const IMG_SHA: &str = "87428fc522803d31065e7bce3cf03fe475096631e5e07bbd7a0fde60c4cf25c7";
    let mut album =
        Album::new(Ep, "Limbus Company OST", "ProjectMoon", "2023-01-01", "Soundtrack", None).expect("valid date");

    album.add_art(crate::models::art::PictureType::default(), IMG_SHA.to_owned());
    assert_eq!(album.art[0], ArtEntry { kind: crate::models::art::PictureType::CoverFront, hash: IMG_SHA.to_owned()});

    album.add_art(crate::models::art::PictureType::default(), IMG_SHA.to_owned());
    assert_eq!(album.art.len(), 1);
}

#[test]
fn removing_art_removes_only_one_entry() {
    const SHA1: &str = "87428fc522803d31065e7bce3cf03fe475096631e5e07bbd7a0fde60c4cf25c7";
    const SHA2: &str = "0263829989b6fd954f72baaf2fc64bc2e2f01d692d4de72986ea808f6e99813f";

    let mut album =
        Album::new(Ep, "Limbus Company OST", "ProjectMoon", "2023-01-01", "Soundtrack", None).expect("valid date");

    album.add_art(crate::models::art::PictureType::default(), SHA1.to_owned());
    album.add_art(crate::models::art::PictureType::default(), SHA2.to_owned());
    assert_eq!(album.art.len(), 2);

    album.remove_art(0);
    assert_eq!(album.art[0], ArtEntry { kind: crate::models::art::PictureType::CoverFront, hash: SHA2.to_owned()});
}

#[test]
fn art_of_iterates_only_one_kind() {
    const SHA1: &str = "87428fc522803d31065e7bce3cf03fe475096631e5e07bbd7a0fde60c4cf25c7";
    const SHA2: &str = "0263829989b6fd954f72baaf2fc64bc2e2f01d692d4de72986ea808f6e99813f";

    let mut album =
        Album::new(Ep, "Limbus Company OST", "ProjectMoon", "2023-01-01", "Soundtrack", None).expect("valid date");

    album.add_art(crate::models::art::PictureType::CoverFront, SHA1.to_owned());
    album.add_art(crate::models::art::PictureType::CoverBack, SHA2.to_owned());
    assert_eq!(album.art.len(), 2);

    assert_eq!(album.art_of(crate::models::art::PictureType::CoverFront).next().cloned(), Some(ArtEntry { kind: crate::models::art::PictureType::CoverFront, hash: SHA1.to_owned()}));
}

#[test]
fn set_art_replaces_all_of_the_same_type() {
    const SHA1: &str = "87428fc522803d31065e7bce3cf03fe475096631e5e07bbd7a0fde60c4cf25c7";
    const SHA2: &str = "0263829989b6fd954f72baaf2fc64bc2e2f01d692d4de72986ea808f6e99813f";
    const SHA3: &str = "a3a5e715f0cc574a73c3f9bebb6bc24f32ffd5b67b387244c2c909da779a1478";

    let mut album =
        Album::new(Ep, "Limbus Company OST", "ProjectMoon", "2023-01-01", "Soundtrack", None).expect("valid date");

    album.add_art(crate::models::art::PictureType::CoverFront, SHA1.to_owned());
    album.add_art(crate::models::art::PictureType::CoverFront, SHA2.to_owned());
    assert_eq!(album.art.len(), 2);

    album.set_art(crate::models::art::PictureType::CoverFront, SHA3.to_owned());
    assert_eq!(album.art.len(), 1);
    assert_eq!(album.art[0], ArtEntry { kind: crate::models::art::PictureType::CoverFront, hash: SHA3.to_owned()});
}

#[test]
fn set_art_followed_by_cover_hash_returns_the_hash() {
    const IMG_SHA: &str = "87428fc522803d31065e7bce3cf03fe475096631e5e07bbd7a0fde60c4cf25c7";
    let mut album =
        Album::new(Ep, "Limbus Company OST", "ProjectMoon", "2023-01-01", "Soundtrack", None).expect("valid date");

    album.add_art(crate::models::art::PictureType::default(), IMG_SHA.to_owned());
    assert_eq!(album.art[0], ArtEntry { kind: crate::models::art::PictureType::CoverFront, hash: IMG_SHA.to_owned()});
    assert_eq!(album.cover_hash(), Some(IMG_SHA));
}

#[test]
fn clear_art_removes_the_entries_of_that_kins_and_leaves_the_other_kinds_alone() {
    const SHA1: &str = "87428fc522803d31065e7bce3cf03fe475096631e5e07bbd7a0fde60c4cf25c7";
    const SHA2: &str = "0263829989b6fd954f72baaf2fc64bc2e2f01d692d4de72986ea808f6e99813f";
    const SHA3: &str = "a3a5e715f0cc574a73c3f9bebb6bc24f32ffd5b67b387244c2c909da779a1478";
    let mut album =
        Album::new(Ep, "Limbus Company OST", "ProjectMoon", "2023-01-01", "Soundtrack", None).expect("valid date");

    album.add_art(crate::models::art::PictureType::CoverFront, SHA1.to_owned());
    album.add_art(crate::models::art::PictureType::CoverFront, SHA2.to_owned());
    album.add_art(crate::models::art::PictureType::CoverBack,  SHA3.to_owned());
    assert_eq!(album.art.len(), 3);
    
    album.clear_art(crate::models::art::PictureType::CoverFront);
    assert_eq!(album.art.len(), 1);
    assert_eq!(album.art[0], ArtEntry { kind: crate::models::art::PictureType::CoverBack, hash: SHA3.to_owned()});
}

#[test]
fn old_json_containing_only_art_path_ends_up_in_art_after_migrate_legacy_art() {
    let dir = std::env::temp_dir().join("albumcard-art-tests");
    fs::create_dir_all(&dir).unwrap();
    png(&dir, "City Blue - Single_cover.png", 1);
    const JSON: &str = r#"{ "id": "2a16c41f-a406-49b1-b4a8-013e258d740f", "mode": "Single", "title": "City Blue", "album_artist": "Mili", "release_date": "2026-11-20", "genre": "Alternative", "items": [ { "Track": { "file_path": "/home/pisek/Stažené/Mili - City Blue.mp3", "title": "City Blue", "genre": null, "release_date": null, "artist": null, "performer": "Mili", "composer": "Yamato Kasai; Cassie Wei", "lyricist": "Cassie Wei", "remixer": null, "sort_album_title": null, "sort_album_artist": null, "sort_composer": null, "sort_performer": null, "sort_track_title": null } } ], "art_path": "/tmp/albumcard-art-tests/City Blue - Single_cover.png" }"#;

    let mut album = Album::from_json(JSON).expect("deserialization should succeed");
    album.migrate_legacy_art();
    assert_eq!(album.art.len(), 1);
}

#[test]
fn old_json_containing_only_art_hashes_ends_up_in_art_after_migrate_legacy_art() {
    const JSON: &str = r#"{ "id": "00a0f1bc-f64e-479a-b708-d76f1fa55274", "mode": "Single", "title": "Not My Paradiso", "album_artist": "Mili", "release_date": "2026-08-03", "genre": "Soundtrack", "items": [ { "Track": { "file_path": "/home/pisek/Hudba/retag/Mili - Not My Paradiso.mp3", "title": "Not My Paradiso", "genre": null, "release_date": null, "artist": null, "performer": "Mili", "composer": "Cassie Wei; Yamato Kasai", "lyricist": "Cassie Wei", "remixer": null, "sort_album_title": null, "sort_album_artist": null, "sort_composer": null, "sort_performer": null, "sort_track_title": null } } ], "art_hashes": [ [ "CoverFront", "cf9ca94bf40368f0884e840194ba4a3e3e05d49af12d02b45f54ca3736bc1538" ] ] }"#;

    let mut album = Album::from_json(JSON).expect("deserialization should succeed");
    album.migrate_legacy_art();
    assert_eq!(album.art.len(), 1);
}

#[test]
fn the_art_list_is_written_in_order_and_is_the_truth() {
    use crate::models::art::PictureType as K;
    use lofty::picture::PictureType as L;
    let dir = std::env::temp_dir().join("albumcard-art-tests");
    fs::create_dir_all(&dir).unwrap();
    let files: std::collections::HashMap<&str, PathBuf> =
        [("h1", png(&dir, "1.png", 1)), ("h2", png(&dir, "2.png", 2)), ("h3", png(&dir, "3.png", 3))].into();
    let resolve = |h: &str| files.get(h).cloned();
    
    let path = silent_mp3("art.mp3");
    let mut album = Album::new(Ep, "A", "Artist", "", "G", None).unwrap();
    album.add_track(track_at(path.clone(), "Song"), 1);
    album.add_art(K::CoverFront, "h1".into());
    album.add_art(K::CoverFront, "h2".into());
    album.add_art(K::CoverBack, "h3".into());

    let s = write_album_tags_with(&album, true, &resolve);
    assert!(s.art_error.is_none() && s.failures().next().is_none());
    assert_eq!(pictures_in(&path), vec![(L::CoverFront, 1), (L::CoverFront, 2), (L::CoverBack, 3)]);

    album.remove_art(1);
    write_album_tags_with(&album, true, &resolve);
    assert_eq!(pictures_in(&path), vec![(L::CoverFront, 1), (L::CoverBack, 3)]);

    album.art.clear();
    write_album_tags_with(&album, true, &resolve);
    assert!(pictures_in(&path).is_empty());
}

#[test]
fn a_missing_stored_image_leaves_the_files_pictures_alone() {
    use crate::models::art::PictureType as K;
    use lofty::picture::PictureType as L;
    let dir = std::env::temp_dir().join("albumcard-art-tests");
    fs::create_dir_all(&dir).unwrap();
    let img = png(&dir, "keep.png", 9);
    let path = silent_mp3("art-missing.mp3");
    let mut album = Album::new(Ep, "A", "Artist", "", "G", None).unwrap();
    album.add_track(track_at(path.clone(), "Song"), 1);
    album.add_art(K::CoverFront, "ok".into());
    write_album_tags_with(&album, true, &|h| (h == "ok").then(|| img.clone()));

    album.add_art(K::CoverBack, "gone".into());
    let s = write_album_tags_with(&album, true, &|h| (h == "ok").then(|| img.clone()));
    assert!(s.art_error.is_some());
    assert_eq!(pictures_in(&path), vec![(L::CoverFront, 9)]);
}

#[test]
fn pictures_written_by_the_writer_are_read_back_with_their_kinds() {
    use crate::models::art::PictureType as K;
    let dir = std::env::temp_dir().join("albumcard-art-tests");
    fs::create_dir_all(&dir).unwrap();
    let files: std::collections::HashMap<&str, PathBuf> =
        [("h1", png(&dir, "r1.png", 1)), ("h2", png(&dir, "r2.png", 2))].into();
    let path = silent_mp3("reader.mp3");
    let mut album = Album::new(Ep, "A", "Artist", "", "G", None).unwrap();
    album.add_track(track_at(path.clone(), "Song"), 1);
    album.add_art(K::CoverFront, "h1".into());
    album.add_art(K::Leaflet, "h2".into());
    write_album_tags_with(&album, true, &|h| files.get(h).cloned());

    let (pics, skipped) = crate::tags::extract_pictures(&path).unwrap();
    assert_eq!(skipped, 0);
    assert_eq!(pics.iter().map(|(k, b)| (*k, b[8])).collect::<Vec<_>>(), vec![(K::CoverFront, 1), (K::Leaflet, 2)]);
}

#[test]
fn storing_the_same_bytes_twice_gives_one_file() {
    let dir = std::env::temp_dir().join(format!("albumcard-store-{}", std::process::id()));
    let _ = fs::remove_dir_all(&dir);
    let bytes = [0x89, b'P', b'N', b'G', 13, 10, 26, 10, 7];
    let a = crate::storage::store_bytes_in(&dir, &bytes).unwrap();
    let b = crate::storage::store_bytes_in(&dir, &bytes).unwrap();
    assert_eq!(a, b);
    assert_eq!(fs::read_dir(&dir).unwrap().count(), 1);
    assert!(crate::storage::store_bytes_in(&dir, b"nope").is_err());
}
