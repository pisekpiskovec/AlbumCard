mod config;
mod dialogs;
mod i18n;
mod import;
mod models;
mod renaming;
mod sha;
mod storage;
mod tags;
mod tests;

use std::collections::HashMap;
use std::path::PathBuf;

use adw::prelude::*;
use chrono::Datelike;
use gettextrs::gettext;
use gtk::gdk::BUTTON_SECONDARY;
use gtk::{FileDialog, FileFilter};
use relm4::prelude::*;
use uuid::Uuid;

use crate::config::Config;
use crate::dialogs::album_edit::{AlbumEditDialog, AlbumEditOutput, AlbumEditPurpose};
use crate::dialogs::preferences::{PreferencesDialog, PreferencesOutput};
use crate::dialogs::track_edit::{TrackEditDialog, TrackEditOutput, TrackEditTarget};
use crate::models::album::AlbumEdit;
use crate::models::art::PictureType::CoverFront;
use crate::models::track::TrackEdit;
use crate::models::{
    album::{Album, AlbumItem, AlbumItemType, AlbumMode},
    track::Track,
};
use crate::renaming::{NameParts, PlannedRename};
use crate::storage::store_image;

#[derive(Debug)]
enum Direction {
    Up,
    Down,
}

enum Pending {
    Open(Uuid),
    New,
    Quit,
}

struct AppModel {
    album: Album,
    sidebar_albums: Vec<(Uuid, String)>,
    window: adw::Window,
    track_edit_dialog: Option<Controller<TrackEditDialog>>,
    album_edit_dialog: Option<Controller<AlbumEditDialog>>,
    preferences_dialog: Option<Controller<PreferencesDialog>>,
    toast_overlay: adw::ToastOverlay,
    saved_json: String,
    pending: Option<Pending>,
    config: config::Config,
}

#[derive(Debug)]
enum AppMsg {
    About,
    Preferences,
    AddItem(AlbumItemType),
    NewAlbumRequest,
    EditAlbumRequest,
    AlbumEditResult(AlbumEditOutput),
    EditTrackRequest(usize),
    TrackEditResult(TrackEditOutput),
    MoveItem(usize, Direction),
    DeleteItem(usize),
    DeleteAlbumRequest(Uuid),
    DeleteAlbumConfirmed(Uuid),
    SetVoidSize(usize, u32),
    OpenAlbum(Uuid),
    SaveAlbum,
    TrackFileChosen(PathBuf),
    LoadImageRequest,
    ClearAlbumArt,
    ImageFileChosen(PathBuf),
    UnsavedResponse(String),
    CloseRequest,
    PreferencesResult(PreferencesOutput),
    RenameRequest,
    RenameConfirmed,
    ExportAlbumArt,
    ExportAlbumArtPathChosen(PathBuf),
    FilesDropped(Vec<PathBuf>),
    ReorderItem(usize, usize),
}

struct AppWidgets {
    split_view: adw::OverlaySplitView,
    sidebar_list: gtk::ListBox,
    album_title_label: gtk::Label,
    album_artist_label: gtk::Label,
    album_meta_label: gtk::Label,
    tracklist_box: gtk::Box,
    art_frame: gtk::Frame,
    add_disk_action: gtk::gio::SimpleAction,
    add_track_action: gtk::gio::SimpleAction,
    add_void_action: gtk::gio::SimpleAction,
    save_button: gtk::Button,
    del_art_action: gtk::gio::SimpleAction,
    export_art_action: gtk::gio::SimpleAction,
    rename_button: gtk::Button,
}

impl SimpleComponent for AppModel {
    type Input = AppMsg;
    type Output = ();
    type Init = ();
    type Root = adw::Window;
    type Widgets = AppWidgets;

    fn init_root() -> Self::Root {
        adw::Window::builder()
            .title("AlbumCard")
            .default_width(900)
            .default_height(600)
            .build()
    }

    fn init(_init: Self::Init, root: Self::Root, sender: ComponentSender<Self>) -> ComponentParts<Self> {
        let (config, config_error) = match Config::load() {
            Ok(c) => (c, None),
            Err(e) => (Config::default(), Some(e)),
        };
        let album = Album::empty();
        let sidebar_albums = storage::list_albums();

        #[cfg(debug_assertions)]
        root.add_css_class("devel");

        {
            let sender = sender.clone();
            root.connect_close_request(move |_| {
                sender.input(AppMsg::CloseRequest);
                gtk::glib::Propagation::Stop
            });
        }

        let del_album_action = gtk::gio::SimpleAction::new("del-album", Some(&String::static_variant_type()));
        {
            let sender = sender.clone();
            del_album_action.connect_activate(move |_, param| {
                if let Some(id) = param
                    .and_then(|p| p.get::<String>())
                    .and_then(|s| Uuid::parse_str(&s).ok())
                {
                    sender.input(AppMsg::DeleteAlbumRequest(id));
                }
            });
        }
        relm4::main_application().add_action(&del_album_action);

        let split_view = adw::OverlaySplitView::new();

        // Sidebar pane
        let ham_menu = gtk::gio::Menu::new();

        ham_menu.append(Some(&gettext("Preferences")), Some("app.preferences"));

        let action_preferences = gtk::gio::SimpleAction::new("preferences", None);
        {
            let sender = sender.clone();
            action_preferences.connect_activate(move |_, _| {
                sender.input(AppMsg::Preferences);
            });
        }
        relm4::main_application().add_action(&action_preferences);
        relm4::main_application().set_accels_for_action("app.preferences", &["<Primary>comma"]);
        ham_menu.append(Some(&gettext("About AlbumCard")), Some("app.about"));
        let action_about = gtk::gio::SimpleAction::new("about", None);
        {
            let sender = sender.clone();
            action_about.connect_activate(move |_, _| {
                sender.input(AppMsg::About);
            });
        }
        relm4::main_application().add_action(&action_about);
        let hamburger = gtk::MenuButton::builder()
            .icon_name("open-menu-symbolic")
            .menu_model(&ham_menu)
            .primary(true)
            .tooltip_text(gettext("Main Menu"))
            .build();

        let sidebar_header = adw::HeaderBar::new();
        sidebar_header.pack_end(&hamburger);
        sidebar_header.set_title_widget(Some(&adw::WindowTitle::new("AlbumCard", "")));

        let new_album_content = adw::ButtonContent::builder()
            .icon_name("list-add-symbolic")
            .label(gettext("New Album"))
            .build();
        let new_album_button = gtk::Button::builder().child(&new_album_content).build();
        new_album_button.add_css_class("suggested-action");
        {
            let sender = sender.clone();
            new_album_button.connect_clicked(move |_| {
                sender.input(AppMsg::NewAlbumRequest);
            });
        }

        let sidebar_list = gtk::ListBox::builder()
            .selection_mode(gtk::SelectionMode::Single)
            .css_classes(["boxed-list"])
            .build();
        populate_sidebar(&sidebar_list, &sidebar_albums, album.id, sender.clone());

        let sidebar_content_box = gtk::Box::builder()
            .orientation(gtk::Orientation::Vertical)
            .spacing(8)
            .margin_top(8)
            .margin_bottom(8)
            .margin_start(8)
            .margin_end(8)
            .build();
        sidebar_content_box.append(&new_album_button);
        let sizebar_scroll = gtk::ScrolledWindow::builder()
            .vexpand(true)
            .child(&sidebar_list)
            .build();
        sidebar_content_box.append(&sizebar_scroll);

        let sidebar_toolbar = adw::ToolbarView::new();
        sidebar_toolbar.add_top_bar(&sidebar_header);
        sidebar_toolbar.set_content(Some(&sidebar_content_box));
        let sidebar_page = adw::NavigationPage::new(&sidebar_toolbar, &gettext("Albums"));

        // Content pane
        let content_header = adw::HeaderBar::new();

        let collapse_button = gtk::Button::from_icon_name("sidebar-show-symbolic");
        {
            let split_view = split_view.clone();
            collapse_button.connect_clicked(move |_| {
                split_view.set_collapsed(!split_view.is_collapsed());
            });
        }
        content_header.pack_start(&collapse_button);

        let undo_button = gtk::Button::from_icon_name("edit-undo-symbolic");
        undo_button.set_sensitive(false);
        let redo_button = gtk::Button::from_icon_name("edit-redo-symbolic");
        redo_button.set_sensitive(false);
        content_header.pack_start(&undo_button);
        content_header.pack_start(&redo_button);

        let add_menu = gtk::gio::Menu::new();

        let make_action = |name: &str, kind: AlbumItemType| {
            let action = gtk::gio::SimpleAction::new(name, None);
            let sender = sender.clone();
            action.connect_activate(move |_, _| sender.input(AppMsg::AddItem(kind)));
            relm4::main_application().add_action(&action);
            action
        };

        let add_disk_action = make_action("add-disk", AlbumItemType::Disk);
        let add_track_action = make_action("add-track", AlbumItemType::Track);
        let add_void_action = make_action("add-void", AlbumItemType::Void);

        add_menu.append(Some(&gettext("Disk")), Some("app.add-disk"));
        add_menu.append(Some(&gettext("Track")), Some("app.add-track"));
        add_menu.append(Some(&gettext("Void")), Some("app.add-void"));

        let allowed = album.allowed_item_types();
        add_disk_action.set_enabled(allowed.contains(&AlbumItemType::Disk));
        add_track_action.set_enabled(allowed.contains(&AlbumItemType::Track));
        add_void_action.set_enabled(allowed.contains(&AlbumItemType::Void));

        let add_button = adw::SplitButton::builder()
            .icon_name("list-add-symbolic")
            .menu_model(&add_menu)
            .tooltip_text(gettext("Add Item"))
            .build();
        {
            let sender = sender.clone();
            add_button.connect_clicked(move |_| {
                sender.input(AppMsg::AddItem(AlbumItemType::Track));
            });
        }
        content_header.pack_start(&add_button);

        let edit_album_button = gtk::Button::from_icon_name("document-edit-symbolic");
        {
            let sender = sender.clone();
            edit_album_button.connect_clicked(move |_| {
                sender.input(AppMsg::EditAlbumRequest);
            });
        }
        content_header.pack_start(&edit_album_button);

        let save_button = gtk::Button::from_icon_name("document-save-symbolic");
        {
            let sender = sender.clone();
            save_button.connect_clicked(move |_| {
                sender.input(AppMsg::SaveAlbum);
            });
        }
        content_header.pack_start(&save_button);

        let rename_button = gtk::Button::from_icon_name("edit-find-replace-symbolic");
        rename_button.set_sensitive(false);
        {
            let sender = sender.clone();
            rename_button.connect_clicked(move |_| {
                sender.input(AppMsg::RenameRequest);
            });
        }
        content_header.pack_start(&rename_button);

        let art_icon = gtk::Image::from_icon_name("folder-music-symbolic");
        art_icon.set_pixel_size(48);

        let art_menu = gtk::gio::Menu::new();
        {
            let action = gtk::gio::SimpleAction::new("add-art", None);
            let sender = sender.clone();
            action.connect_activate(move |_, _| sender.input(AppMsg::LoadImageRequest));
            relm4::main_application().add_action(&action);
        }
        let del_art_action = gtk::gio::SimpleAction::new("del-art", None);
        {
            let sender = sender.clone();
            del_art_action.connect_activate(move |_, _| sender.input(AppMsg::ClearAlbumArt));
            relm4::main_application().add_action(&del_art_action);
        }
        del_art_action.set_enabled(false);
        let export_art_action = gtk::gio::SimpleAction::new("export-art", None);
        {
            let sender = sender.clone();
            export_art_action.connect_activate(move |_, _| sender.input(AppMsg::ExportAlbumArt));
            relm4::main_application().add_action(&export_art_action);
        }
        export_art_action.set_enabled(false);
        art_menu.append(Some(&gettext("Load Album Art")), Some("app.add-art"));
        art_menu.append(Some(&gettext("Remove Album Art")), Some("app.del-art"));
        art_menu.append(Some(&gettext("Export Album Art")), Some("app.export-art"));

        let art_frame = gtk::Frame::builder()
            .width_request(96)
            .height_request(96)
            .child(&art_icon)
            .build();
        {
            let sender = sender.clone();
            let click = gtk::GestureClick::new();
            click.connect_released(move |_gesture, _n_press, _x, _y| {
                sender.input(AppMsg::LoadImageRequest);
            });
            art_frame.add_controller(click);
        }

        let art_popover = gtk::PopoverMenu::from_model(Some(&art_menu));
        art_popover.set_parent(&art_frame);
        art_popover.set_has_arrow(false);
        art_popover.set_halign(gtk::Align::Start);
        {
            let popover = art_popover.clone();
            let right_click = gtk::GestureClick::builder().button(BUTTON_SECONDARY).build();
            right_click.connect_pressed(move |_, _, x, y| {
                popover.set_pointing_to(Some(&gtk::gdk::Rectangle::new(x as i32, y as i32, 1, 1)));
                popover.popup();
            });
            art_frame.add_controller(right_click);
        }
        art_frame.connect_destroy(move |_| art_popover.unparent());

        let album_title_label = gtk::Label::builder()
            .halign(gtk::Align::Start)
            .css_classes(["title-1"])
            .ellipsize(gtk::pango::EllipsizeMode::Middle)
            .build();
        let album_artist_label = gtk::Label::builder().halign(gtk::Align::Start).build();
        let album_meta_label = gtk::Label::builder()
            .halign(gtk::Align::Start)
            .css_classes(["dim-label"])
            .build();

        let album_text_box = gtk::Box::new(gtk::Orientation::Vertical, 4);
        album_text_box.append(&album_title_label);
        album_text_box.append(&album_artist_label);
        album_text_box.append(&album_meta_label);

        let album_header_box = gtk::Box::new(gtk::Orientation::Horizontal, 16);
        album_header_box.append(&art_frame);
        album_header_box.append(&album_text_box);

        let tracklist_box = gtk::Box::new(gtk::Orientation::Vertical, 4);
        let tracklist_scroller = gtk::ScrolledWindow::builder()
            .vexpand(true)
            .child(&tracklist_box)
            .build();

        let content_box = gtk::Box::builder()
            .orientation(gtk::Orientation::Vertical)
            .spacing(12)
            .margin_top(64)
            .margin_bottom(64)
            .margin_start(64)
            .margin_end(64)
            .build();
        content_box.append(&album_header_box);
        content_box.append(&gtk::Separator::new(gtk::Orientation::Horizontal));
        content_box.append(&tracklist_scroller);

        let content_toolbar = adw::ToolbarView::new();
        content_toolbar.add_top_bar(&content_header);

        let toast_overlay = adw::ToastOverlay::new();
        toast_overlay.set_child(Some(&content_box));
        content_toolbar.set_content(Some(&toast_overlay));

        let content_page = adw::NavigationPage::new(&content_toolbar, "");

        split_view.set_sidebar(Some(&sidebar_page));
        split_view.set_content(Some(&content_page));
        let file_drop = gtk::DropTarget::new(gtk::gdk::FileList::static_type(), gtk::gdk::DragAction::COPY);
        {
            let sender = sender.clone();
            file_drop.connect_drop(move |_, value, _, _| {
                let Ok(list) = value.get::<gtk::gdk::FileList>() else { return false };
                let paths: Vec<PathBuf> = list.files().iter().filter_map(|f| f.path()).collect();
                if paths.is_empty() {
                    return false;
                }
                sender.input(AppMsg::FilesDropped(paths));
                true
            });
        }
        root.add_controller(file_drop);
        root.set_content(Some(&split_view));

        // Album filling
        album_title_label.set_label(&album.title);
        album_artist_label.set_label(&album.album_artist);
        album_meta_label.set_label(&format_album_meta(&album));
        populate_tracklist(&tracklist_box, &album, sender);

        let saved_json = album.to_json().expect("serialization should succeed");

        if let Some(e) = config_error {
            toast_overlay.add_toast(adw::Toast::new(&format!("Failed to load config: {e}")));
        }

        let model = AppModel {
            album,
            window: root.clone(),
            track_edit_dialog: None,
            album_edit_dialog: None,
            sidebar_albums,
            toast_overlay,
            saved_json,
            pending: None,
            config,
            preferences_dialog: None,
        };
        let widgets = AppWidgets {
            split_view,
            album_title_label,
            album_artist_label,
            album_meta_label,
            tracklist_box,
            sidebar_list,
            art_frame,
            add_disk_action,
            add_track_action,
            add_void_action,
            save_button,
            del_art_action,
            rename_button,
            export_art_action,
        };

        ComponentParts { model, widgets }
    }

    fn update(&mut self, message: Self::Input, sender: ComponentSender<Self>) {
        match message {
            AppMsg::AddItem(kind) => match kind {
                AlbumItemType::Disk => {
                    self.album.add_disk();
                }
                AlbumItemType::Track => {
                    let tracks = self
                        .album
                        .get_items()
                        .iter()
                        .filter(|i| matches!(i, AlbumItem::Track(_)))
                        .count();
                    if self.album.mode == AlbumMode::Single
                        && tracks >= self.config.max_count_of_tracks_in_single as usize
                    {
                        self.toast(&format!(
                            "Single cannot hold more than {} Track(s).",
                            self.config.max_count_of_tracks_in_single
                        ));
                        return;
                    }

                    // File dialog
                    let filter = FileFilter::new();
                    filter.add_mime_type("audio/mp3");
                    filter.set_name(Some("MP3"));
                    let dialog = FileDialog::builder()
                        .title(gettext("Open audio file"))
                        .default_filter(&filter)
                        .build();
                    if let Some(audio_dir) = dirs::audio_dir() {
                        dialog.set_initial_folder(Some(&gtk::gio::File::for_path(audio_dir)));
                    }
                    let sender = sender.clone();
                    dialog.open(Some(&self.window), None::<&gtk::gio::Cancellable>, move |dialog_result| {
                        if let Ok(file) = dialog_result
                            && let Some(path) = file.path()
                        {
                            sender.input(AppMsg::TrackFileChosen(path));
                        }
                    });
                }
                AlbumItemType::Void => {
                    self.album.add_void(self.config.default_void_size);
                }
            },
            AppMsg::NewAlbumRequest => self.leave(Pending::New, &sender),
            AppMsg::EditAlbumRequest => {
                let edit = AlbumEdit {
                    title: self.album.title.clone(),
                    album_artist: self.album.album_artist.clone(),
                    release_date: self
                        .album
                        .release_date
                        .map(|d| d.format("%Y-%m-%d").to_string())
                        .unwrap_or_default(),
                    genre: self.album.genre.clone(),
                    mode: self.album.mode,
                };
                let could_be_single = self.album.could_be_single(self.config.max_count_of_tracks_in_single);
                let dialog = AlbumEditDialog::builder()
                    .launch((AlbumEditPurpose::Edit, edit, could_be_single, self.config.max_count_of_tracks_in_single))
                    .forward(sender.input_sender(), AppMsg::AlbumEditResult);
                dialog.widget().present(Some(&self.window));
                self.album_edit_dialog = Some(dialog);
            }
            AppMsg::AlbumEditResult(AlbumEditOutput::Saved { purpose, edit }) => {
                match purpose {
                    AlbumEditPurpose::New => {
                        match Album::new(
                            edit.mode,
                            &edit.title,
                            &edit.album_artist,
                            &edit.release_date,
                            &edit.genre,
                            None,
                        ) {
                            Ok(new_album) => {
                                if let Err(e) = crate::storage::save_album(&new_album) {
                                    eprintln!("failed to save new album: {e}");
                                }
                                self.album = new_album;
                                self.saved_json = self.album.to_json().expect("serialization should succeed");
                                self.sidebar_albums = crate::storage::list_albums();
                            }
                            Err(e) => {
                                eprintln!("unexpected error creating album: {e}");
                            }
                        }
                    }
                    AlbumEditPurpose::Edit => {
                        if let Err(errors) = self.album.apply_edit(edit, self.config.max_count_of_tracks_in_single) {
                            eprintln!("unexpected validation failure applying album edit: {errors:?}");
                        }
                    }
                }
                if let Some(dialog) = self.album_edit_dialog.take() {
                    dialog.widget().close();
                }
            }
            AppMsg::AlbumEditResult(AlbumEditOutput::Cancelled) => {
                if let Some(dialog) = self.album_edit_dialog.take() {
                    dialog.widget().close();
                }
            }
            AppMsg::EditTrackRequest(index) => {
                let Some(AlbumItem::Track(track)) = self.album.get_items().get(index) else {
                    return;
                };
                let dialog = TrackEditDialog::builder()
                    .launch((TrackEditTarget::Existing(index), track.edit_snapshot()))
                    .forward(sender.input_sender(), AppMsg::TrackEditResult);
                dialog.widget().present(Some(&self.window));

                self.track_edit_dialog = Some(dialog);
            }
            AppMsg::TrackEditResult(TrackEditOutput::Saved { target, edit }) => {
                match target {
                    TrackEditTarget::Existing(index) => {
                        if let Some(AlbumItem::Track(t)) = self.album.get_item_mut(index) {
                            t.apply_edit(edit).ok();
                        }
                    }
                    TrackEditTarget::New(path) => {
                        let mut track = Track::new(path.clone());
                        if track.apply_edit(edit).is_ok() {
                            if self.album.add_track(track, self.config.max_count_of_tracks_in_single) {
                                self.import_embedded_art(&path);
                            } else {
                                self.toast(&format!(
                                    "Single cannot hold more than {} Track(s).",
                                    self.config.max_count_of_tracks_in_single
                                ));
                            }
                        }
                    }
                }
                if let Some(d) = self.track_edit_dialog.take() {
                    d.widget().close();
                }
            }
            AppMsg::TrackEditResult(TrackEditOutput::Cancelled) => {
                if let Some(dialog) = self.track_edit_dialog.take() {
                    dialog.widget().close();
                }
            }
            AppMsg::MoveItem(index, direction) => match direction {
                Direction::Up => {
                    self.album.move_item(index, index.saturating_sub(1));
                }
                Direction::Down => {
                    self.album.move_item(index, index.saturating_add(1));
                }
            },
            AppMsg::About => {
                let about = adw::AboutDialog::builder()
                    .application_name("AlbumCard")
                    .application_icon("io.github.pisekpiskovec.AlbumCard")
                    .developer_name("Písek Pískovec")
                    .version(format!("{}.{}", env!("CARGO_PKG_VERSION_MAJOR"), env!("CARGO_PKG_VERSION_MINOR")))
                    .developers(vec!["Písek Pískovec"])
                    .artists(vec!["Písek Pískovec"])
                    .translator_credits(gettext("translator-credits"))
                    .comments(format!("{}\nNext generation of audio taggers", config::CODENAME))
                    .website("https://github.com/PisekPiskovec/AlbumCard")
                    .issue_url("https://github.com/PisekPiskovec/AlbumCard/issues")
                    .license_type(gtk::License::Gpl30)
                    .build();

                let app = relm4::main_adw_application();
                if let Some(win) = app.active_window() {
                    about.present(Some(&win));
                }
            }
            AppMsg::DeleteItem(index) => {
                self.album.remove_item(index).expect("Index out of bounds? Why?");
            }
            AppMsg::SetVoidSize(index, size) => {
                if let Some(AlbumItem::Void { size: void_size }) = self.album.get_item_mut(index) {
                    *void_size = size.max(1);
                }
            }
            AppMsg::OpenAlbum(id) => {
                if id == self.album.id {
                    return;
                }
                self.leave(Pending::Open(id), &sender);
            }
            AppMsg::UnsavedResponse(response) => {
                let Some(target) = self.pending.take() else {
                    return;
                };
                let go = match response.as_str() {
                    "save" => self.save_everything(),
                    "discard" => {
                        match storage::load_album(self.album.id) {
                            Ok(saved) => {
                                self.album = saved;
                                self.saved_json = self.album.to_json().expect("serialization should succeed");
                            }
                            Err(e) => self.toast(&format!("Couldn't restore the saved album: {e}")),
                        }
                        true
                    }
                    _ => false,
                };
                if go {
                    self.proceed(target, &sender);
                }
            }
            AppMsg::SaveAlbum => {
                if !self.is_dirty() {
                    return;
                }
                if self.save_everything() {
                    self.toast(&gettext("Album saved successfully."));
                }
            }
            AppMsg::TrackFileChosen(path) => {
                let edit = match tags::read_track_edit(&path, &self.album.album_artist, &self.album.genre) {
                    Ok(edit) => edit,
                    Err(e) => {
                        self.toast(&format!("Couldn't read tags: {e}"));
                        TrackEdit {
                            file_path: path.clone(),
                            title: path
                                .file_stem()
                                .and_then(|s| s.to_str())
                                .unwrap_or_default()
                                .to_string(),
                            ..Default::default()
                        }
                    }
                };
                let dialog = TrackEditDialog::builder()
                    .launch((TrackEditTarget::New(path), edit))
                    .forward(sender.input_sender(), AppMsg::TrackEditResult);
                dialog.widget().present(Some(&self.window));
                self.track_edit_dialog = Some(dialog);
            }
            AppMsg::LoadImageRequest => {
                let filter = FileFilter::new();
                filter.add_mime_types(&["image/png", "image/jpeg", "image/webp"]);
                let dialog = FileDialog::builder()
                    .title(gettext("Open Image"))
                    .default_filter(&filter)
                    .build();
                if let Some(picture_dir) = dirs::picture_dir() {
                    dialog.set_initial_folder(Some(&gtk::gio::File::for_path(picture_dir)));
                }
                let sender = sender.clone();
                dialog.open(Some(&self.window), None::<&gtk::gio::Cancellable>, move |dialog_result| {
                    if let Ok(file) = dialog_result
                        && let Some(path) = file.path()
                    {
                        sender.input(AppMsg::ImageFileChosen(path));
                    }
                });
            }
            AppMsg::ImageFileChosen(art_path) => {
                match store_image(art_path) {
                    Ok(hash) => self.album.set_art(CoverFront, hash),
                    Err(e) => self.toast(&format!("Couldn't open image: {e}")),
                }
            }
            AppMsg::CloseRequest => {
                // self.config.save().ok();
                self.leave(Pending::Quit, &sender);
            }
            AppMsg::ClearAlbumArt => self.album.clear_art(CoverFront),
            AppMsg::DeleteAlbumRequest(id) => {
                let name = self
                    .sidebar_albums
                    .iter()
                    .find(|(i, _)| *i == id)
                    .map(|(_, t)| t.as_str())
                    .unwrap_or("This album");
                let dialog = adw::AlertDialog::builder()
                    .heading(gettext("Delete album?"))
                    .body(format!("\"{name}\" will be removed from AlbumCard. Your audio files are not touched. This can't be undone."))
                    .build();
                dialog.add_responses(&[("cancel", &gettext("Cancel")), ("delete", &gettext("Delete Album"))]);
                dialog.set_response_appearance("delete", adw::ResponseAppearance::Destructive);
                dialog.set_default_response(Some("cancel"));
                dialog.set_close_response("cancel");
                let sender = sender.clone();
                dialog.connect_response(Some("delete"), move |_, _| sender.input(AppMsg::DeleteAlbumConfirmed(id)));
                dialog.present(Some(&self.window));
            }
            AppMsg::DeleteAlbumConfirmed(id) => match storage::delete_album(id) {
                Ok(()) => {
                    if id == self.album.id {
                        self.album = Album::empty();
                        self.saved_json = self.album.to_json().expect("serialization should succeed.");
                    }
                    self.sidebar_albums = storage::list_albums();
                    self.toast(&gettext("Album deleted."));
                }
                Err(e) => self.toast(&format!("Couldn't delete the album: {e}")),
            },
            AppMsg::Preferences => {
                let dialog = PreferencesDialog::builder()
                    .launch(self.config.clone())
                    .forward(sender.input_sender(), AppMsg::PreferencesResult);
                dialog.widget().present(Some(&self.window));
                self.preferences_dialog = Some(dialog);
            }
            AppMsg::PreferencesResult(PreferencesOutput::Changed(c)) => {
                self.config = c;
                self.config.save().ok();
            }
            AppMsg::PreferencesResult(PreferencesOutput::Closed) => {
                self.preferences_dialog = None;
            }
            AppMsg::RenameRequest => {
                if self.is_dirty() {
                    self.toast(&gettext("Save the album before renaming its files."));
                    return;
                }
                match self.rename_plan() {
                    Err(errors) => self.toast(&Self::first_problem(&errors)),
                    Ok(plan) if plan.is_empty() => self.toast(&gettext("File names already match the pattern.")),
                    Ok(plan) => {
                        let name =
                            |p: &std::path::Path| p.file_name().and_then(|n| n.to_str()).unwrap_or("?").to_string();
                        let mut lines: Vec<String> = plan
                            .iter()
                            .take(8)
                            .map(|s| format!("{} → {}", name(&s.from), name(&s.to)))
                            .collect();
                        if plan.len() > 8 {
                            lines.push(format!("...and {} more", plan.len() - 8));
                        }
                        let dialog = adw::AlertDialog::builder()
                            .heading(gettext("Rename files?"))
                            .body(lines.join("\n"))
                            .build();
                        dialog.add_responses(&[("cancel", &gettext("Cancel")), ("rename", &gettext("Rename"))]);
                        dialog.set_response_appearance("rename", adw::ResponseAppearance::Suggested);
                        dialog.set_close_response("cancel");
                        let sender = sender.clone();
                        dialog.connect_response(Some("rename"), move |_, _| sender.input(AppMsg::RenameConfirmed));
                        dialog.present(Some(&self.window));
                    }
                }
            }
            AppMsg::RenameConfirmed => match self.rename_files() {
                Ok(0) => {}
                Ok(n) => {
                    match storage::save_album(&self.album) {
                        Ok(()) => self.saved_json = self.album.to_json().unwrap_or_default(),
                        Err(e) => self.toast(&format!("Files renamed, but the album couldn't be saved: {e}.")),
                    }
                    self.toast(&format!("Renamed {n} file(s)."));
                }
                Err(errors) => self.toast(&Self::first_problem(&errors)),
            },
            AppMsg::ExportAlbumArt => {
                let Some(art) = self.album.cover_file() else {
                    self.toast("The cover file is missing from the art store.");
                    return;
                };
                let dialog = FileDialog::builder().title(gettext("Save image file")).build();
                let ext = art.extension().and_then(|e| e.to_str()).unwrap_or("png");
                dialog.set_initial_name(Some(&format!("cover.{ext}")));
                if let Some(picture_dir) = dirs::picture_dir() {
                    dialog.set_initial_folder(Some(&gtk::gio::File::for_path(picture_dir)));
                }
                let sender = sender.clone();
                dialog.save(Some(&self.window), None::<&gtk::gio::Cancellable>, move |dialog_result| {
                    if let Ok(file) = dialog_result
                        && let Some(path) = file.path()
                    {
                        sender.input(AppMsg::ExportAlbumArtPathChosen(path));
                    }
                });
            }
            AppMsg::ExportAlbumArtPathChosen(mut destination) => {
                let Some(art) = self.album.cover_file() else {
                    self.toast("The cover file is missing from the art store.");
                    return;
                };
                if destination.extension().is_none()
                    && let Some(ext) = art.extension()
                {
                    destination.set_extension(ext);
                }
                match std::fs::copy(art, destination) {
                    Ok(_) => self.toast(&gettext("Album art exported.")),
                    Err(e) => self.toast(&format!("Couldn't export the art: {e}")),
                }
            }
            AppMsg::ReorderItem(from, to) => {
                self.album.move_item(from, to);
            }
            AppMsg::FilesDropped(paths) => {
                let plan = import::plan_drop(&paths);

                // One audio file, nothing else: same flow as the Add Track button.
                if plan.audio.len() == 1 && plan.cover.is_none() && paths.len() == 1 && !paths[0].is_dir() {
                    if self.album.is_full(self.config.max_count_of_tracks_in_single) {
                        self.toast(&format!(
                            "Single cannot hold more than {} Track(s).",
                            self.config.max_count_of_tracks_in_single
                        ));
                    } else {
                        sender.input(AppMsg::TrackFileChosen(plan.audio[0].clone()));
                    }
                    return;
                }

                // Cover first, so a folder's cover wins over art embedded in its tracks.
                if let Some(cover) = plan.cover && (plan.audio.is_empty() || self.album.cover_hash().is_none()) {
                    match store_image(cover) {
                        Ok(hash) => self.album.set_art(CoverFront, hash),
                        Err(e) => self.toast(&format!("Couldn't open image: {e}")),
                    }
                }

                let existing: std::collections::HashSet<PathBuf> = self
                    .album
                    .get_items()
                    .iter()
                    .filter_map(|i| match i {
                        AlbumItem::Track(t) => Some(t.file_path.clone()),
                        _ => None,
                    })
                    .collect();
                let max = self.config.max_count_of_tracks_in_single;
                let (mut added, mut duplicates, mut full, mut unreadable) = (0, 0, 0, 0);

                for path in plan.audio {
                    if existing.contains(&path) {
                        duplicates += 1;
                        continue;
                    }
                    let Ok(edit) = tags::read_track_edit(&path, &self.album.album_artist, &self.album.genre) else {
                        unreadable += 1;
                        continue;
                    };
                    let mut track = Track::new(path.clone());
                    if track.apply_edit(edit).is_err() {
                        unreadable += 1;
                        continue;
                    }
                    if self.album.add_track(track, max) {
                        added += 1;
                        self.import_embedded_art(&path);
                    } else {
                        full += 1;
                    }
                }

                let mut parts = Vec::new();
                if added > 0 { parts.push(format!("Added {added} track(s)")); }
                if duplicates > 0 { parts.push(format!("{duplicates} already in the album")); }
                if full > 0 { parts.push(format!("{full} don't fit")); }
                if unreadable > 0 { parts.push(format!("{unreadable} unreadable")); }
                if plan.ignored > 0 { parts.push(format!("{} unsupported file(s) ignored", plan.ignored)); }
                if !parts.is_empty() {
                    self.toast(&parts.join(", "));
                } else {
                    self.toast("Nothing to import: no supported files found.");
                }
            }
        }
    }

    fn update_view(&self, widgets: &mut Self::Widgets, sender: ComponentSender<Self>) {
        // Labels
        widgets.album_title_label.set_label(&self.album.title);
        widgets.album_artist_label.set_label(&self.album.album_artist);
        widgets.album_meta_label.set_label(&format_album_meta(&self.album));

        // Population
        populate_sidebar(&widgets.sidebar_list, &self.sidebar_albums, self.album.id, sender.clone());
        populate_tracklist(&widgets.tracklist_box, &self.album, sender.clone());

        // Album art
        let cover = self.album.cover_file();
        let art_icon = match &cover {
            Some(p) => { let i = gtk::Image::from_file(p); i.set_pixel_size(96); i },
            None => { let i = gtk::Image::from_icon_name("folder-music-symbolic"); i.set_pixel_size(48); i },
        };
        widgets.art_frame.set_child(Some(&art_icon));

        // Add menu
        let allowed = self.album.allowed_item_types();
        for (kind, action) in [
            (AlbumItemType::Disk, &widgets.add_disk_action),
            (AlbumItemType::Track, &widgets.add_track_action),
            (AlbumItemType::Void, &widgets.add_void_action),
        ] {
            action.set_enabled(allowed.contains(&kind));
        }

        let has_tracks = self.album.get_items().iter().any(|i| matches!(i, AlbumItem::Track(_)));
        let dirty = self.is_dirty();

        widgets.rename_button.set_sensitive(has_tracks && !dirty);
        widgets.rename_button.set_tooltip_text(Some(&if dirty {
            gettext("Save the album before renaming its files.")
        } else {
            gettext("Rename files to match the pattern")
        }));

        if dirty {
            widgets.save_button.add_css_class("suggested-action");
        } else {
            widgets.save_button.remove_css_class("suggested-action");
        }

        widgets.del_art_action.set_enabled(self.album.cover_hash().is_some());
        widgets.export_art_action.set_enabled(cover.is_some());

        let _ = &widgets.split_view;
    }
}

impl AppModel {
    fn is_dirty(&self) -> bool {
        self.album.to_json().map(|j| j != self.saved_json).unwrap_or(true)
    }

    fn toast(&self, msg: &str) {
        self.toast_overlay.add_toast(adw::Toast::new(msg));
    }

    fn save_everything(&mut self) -> bool {
        if let Err(p) = self.album.validate_for_save() {
            self.toast(&p[0]);
            return false;
        }
        if let Err(e) = storage::save_album(&self.album) {
            self.toast(&format!("Save failed: {e}"));
            return false;
        }

        let summary = tags::write_album_tags(
            &self.album,
            !(self.album.mode == AlbumMode::Single && self.config.skip_saving_track_position_in_single),
        );
        if let Some(art) = &summary.art_error {
            self.toast(&format!("Cover not embedded: {art}"));
        }
        if let Some(bad) = summary.failures().next() {
            let n = summary.failures().count();
            self.toast(&format!(
                "{} failed: {}{}",
                bad.path.display(),
                bad.result.as_ref().unwrap_err(),
                if n > 1 {
                    format!(" (+{} more)", n - 1)
                } else {
                    String::new()
                }
            ));
        }

        if self.config.rename_on_save && summary.failures().next().is_none() {
            match self.rename_files() {
                Ok(0) => {}
                Ok(_) => {
                    if let Err(e) = storage::save_album(&self.album) {
                        self.toast(&format!("Files renamed, but the album couldn't be saved: {e}."));
                        return false;
                    }
                }
                Err(errors) => self.toast(&format!("Renaming skipped: {}", Self::first_problem(&errors))),
            }
        }

        self.saved_json = self.album.to_json().unwrap_or_default();
        self.sidebar_albums = storage::list_albums();
        summary.failures().next().is_none()
    }

    fn proceed(&mut self, target: Pending, sender: &ComponentSender<Self>) {
        match target {
            Pending::Open(id) => match storage::load_album(id) {
                Ok(loaded) => {
                    self.album = loaded;
                    self.saved_json = self.album.to_json().expect("serialization should succeed");
                }
                Err(e) => eprintln!("failed to load album {id}: {e}"),
            },
            Pending::New => {
                let edit = AlbumEdit {
                    title: String::new(),
                    album_artist: String::new(),
                    release_date: String::new(),
                    genre: String::new(),
                    mode: AlbumMode::Ep,
                };
                let dialog = AlbumEditDialog::builder()
                    .launch((AlbumEditPurpose::New, edit, true, self.config.max_count_of_tracks_in_single))
                    .forward(sender.input_sender(), AppMsg::AlbumEditResult);
                dialog.widget().present(Some(&self.window));
                self.album_edit_dialog = Some(dialog);
            }
            Pending::Quit => relm4::main_application().quit(),
        }
    }

    /// Runs `target` now, or asks about unsaved changes first.
    fn leave(&mut self, target: Pending, sender: &ComponentSender<Self>) {
        if !self.is_dirty() {
            self.proceed(target, sender);
            return;
        }
        self.pending = Some(target);
        let dialog = adw::AlertDialog::builder()
            .heading(gettext("Unsaved changes"))
            .body(gettext("Save changes to this album before continuing?"))
            .build();
        dialog.add_responses(&[
            ("cancel", &gettext("Cancel")),
            ("discard", &gettext("Discard")),
            ("save", &gettext("Save")),
        ]);
        dialog.set_response_appearance("discard", adw::ResponseAppearance::Destructive);
        dialog.set_response_appearance("save", adw::ResponseAppearance::Suggested);
        dialog.set_default_response(Some("save"));
        dialog.set_close_response("cancel");
        let sender = sender.clone();
        dialog.connect_response(None, move |_, response| sender.input(AppMsg::UnsavedResponse(response.to_string())));
        dialog.present(Some(&self.window));
    }

    #[deprecated]
    fn art_from_track(&mut self, audio: &std::path::Path) {
        if self.album.cover_hash().is_some() { return; }
        let Some(dir) = dirs::cache_dir().map(|d| d.join("albumcard").join("covers")) else { return; };
        match tags::extract_cover(audio, &dir, &self.album.id.to_string()) {
            Ok(Some(tmp)) => {
                let stored = store_image(tmp.clone());
                let _ = std::fs::remove_file(&tmp);
                match stored {
                    Ok(h) => {
                        self.album.set_art(CoverFront, h);
                        self.toast(&gettext("Album art taken from the new track."));
                    },
                    Err(e) => self.toast(&format!("Couldn't store the cover: {e}")),
                }
            }
            Ok(None) => {}
            Err(e) => self.toast(&format!("Couldn't read the cover: {e}")),
        }
    }

    fn import_embedded_art(&mut self, audio: &std::path::Path) {
        let (pictures, skipped) = match tags::extract_pictures(audio) {
            Ok(r) => r,
            Err(e) => return self.toast(&format!("Couldn't read the pictures: {e}")),
        };
        let mut added = 0;
        let had: Vec<_> = self.album.art.iter().map(|e| e.kind).collect();
        for (kind, bytes) in pictures {
            // One per kind per import: tracks of one album usually share art,
            // and re-importing each track's copy would pile up near-duplicates.
            if had.contains(&kind) { continue; }
            if self.album.art_of(kind).next().is_some() { continue; }
            match storage::store_bytes(&bytes) {
                Ok(h) => { self.album.add_art(kind, h); added += 1; }
                Err(e) => { self.toast(&format!("Couldn't store a picture: {e}")); }
            }
        }
        if added > 0 { self.toast(&format!("Imported {added} picture(s) from the new track.")); }
        if skipped > 0 { self.toast(&format!("{skipped} picture(s) in an unsupported format will be removed on save.")); }
    }

    fn rename_plan(&self) -> Result<Vec<PlannedRename>, Vec<String>> {
        let pattern = match self.album.mode {
            AlbumMode::Single => &self.config.rename_pattern_single,
            AlbumMode::Ep => &self.config.rename_pattern_ep,
        };
        let album_artist = tags::split_values(&self.album.album_artist);
        let positions = self.album.item_positions();
        let mut items = Vec::new();
        let mut errors = Vec::new();

        for (item, position) in self.album.get_items().iter().zip(positions) {
            let AlbumItem::Track(track) = item else { continue };
            let parts = NameParts {
                artists: tags::split_values(track.effective_artist(&self.album)),
                album_artists: album_artist.clone(),
                title: track.title.clone(),
                album: self.album.title.clone(),
                year: track.release_date.or(self.album.release_date).map(|d| d.year()),
                track: position.and_then(|p| p.track),
                disk: position.and_then(|p| match p.disk {
                    models::track::DiscLabel::Numbered(n) => Some(n),
                    _ => None,
                }),
            };
            match renaming::render(pattern, &parts) {
                Some(stem) => items.push((track.file_path.clone(), stem)),
                None => errors.push(format!("\"{}\" would get an empty file name", track.title)),
            }
        }

        if !errors.is_empty() {
            return Err(errors);
        }
        renaming::plan(&items)
    }

    /// Renames on disk and updates the album's paths. Does not save the album.
    fn rename_files(&mut self) -> Result<usize, Vec<String>> {
        let plan = self.rename_plan()?;
        if plan.is_empty() {
            return Ok(0);
        }
        renaming::apply(&plan).map_err(|e| vec![e])?;
        let map: HashMap<_, _> = plan.iter().map(|p| (p.from.clone(), p.to.clone())).collect();
        self.album.remap_paths(&map);
        Ok(plan.len())
    }

    fn first_problem(errors: &[String]) -> String {
        match errors {
            [] => String::new(),
            [only] => only.clone(),
            [first, rest @ ..] => format!("{first} (+{} more)", rest.len()),
        }
    }
}

fn format_album_meta(album: &Album) -> String {
    let type_str = match album.mode {
        AlbumMode::Single => &gettext("Single"),
        AlbumMode::Ep => &gettext("EP"),
    };

    let mut parts = vec![type_str.to_string()];

    if matches!(album.mode, AlbumMode::Ep) {
        let track_count = album
            .get_items()
            .iter()
            .filter(|item| matches!(item, AlbumItem::Track(_)))
            .count();
        let disk_count = album
            .get_items()
            .iter()
            .filter(|item| matches!(item, AlbumItem::Disk))
            .count();
        parts.push(format!("{track_count}/{disk_count}"));
    }

    let date_str = album
        .release_date
        .map(|d| d.format("%b %e, %Y").to_string())
        .unwrap_or_else(|| gettext("Unknown date"));
    parts.push(date_str);

    parts.push(album.genre.clone());

    parts.join(" | ")
}

fn populate_sidebar(
    list: &gtk::ListBox,
    albums: &[(Uuid, String)],
    current_id: Uuid,
    sender: ComponentSender<AppModel>,
) {
    while let Some(child) = list.first_child() {
        list.remove(&child);
    }

    for (id, title) in albums {
        let id = *id;
        let sender = sender.clone();
        let row = adw::ActionRow::builder()
            .title(title)
            .use_markup(false)
            .activatable(true)
            .build();
        if id == current_id {
            list.select_row(Some(&row));
        }

        let album_menu = gtk::gio::Menu::new();
        let delete_item = gtk::gio::MenuItem::new(Some(&gettext("Delete Album")), None);
        delete_item.set_action_and_target_value(Some("app.del-album"), Some(&id.to_string().to_variant()));
        album_menu.append_item(&delete_item);

        row.connect_activated(move |_| {
            sender.input(AppMsg::OpenAlbum(id));
        });

        let album_popover = gtk::PopoverMenu::from_model(Some(&album_menu));
        album_popover.set_parent(&row);
        album_popover.set_has_arrow(false);
        album_popover.set_halign(gtk::Align::Start);
        {
            let popover = album_popover.clone();
            let right_click = gtk::GestureClick::builder().button(BUTTON_SECONDARY).build();
            right_click.connect_pressed(move |_, _, x, y| {
                popover.set_pointing_to(Some(&gtk::gdk::Rectangle::new(x as i32, y as i32, 1, 1)));
                popover.popup();
            });
            row.add_controller(right_click);
        }
        row.connect_destroy(move |_| album_popover.unparent());

        list.append(&row);
    }
}

fn clear_children(container: &gtk::Box) {
    while let Some(child) = container.first_child() {
        container.remove(&child);
    }
}

fn populate_tracklist(container: &gtk::Box, album: &Album, sender: ComponentSender<AppModel>) {
    clear_children(container);

    let positions = album.item_positions();
    for (idx, (item, position)) in album.get_items().iter().zip(positions).enumerate() {
        let row: gtk::Widget = match item {
            AlbumItem::Disk => {
                let row_box = gtk::Box::new(gtk::Orientation::Horizontal, 8);
                let draggable = gtk::Image::from_icon_name("list-drag-handle-symbolic");
                draggable.add_css_class("dim-label");
                draggable.set_cursor(Some(&gtk::gdk::Cursor::builder().name("grab").build()));
                let disk_label = match album.disk_number_at(idx) {
                    Some(n) => format!("Disc {n}"),
                    None => gettext("Disc"), // fallback that should not happen
                };
                let label = gtk::Label::builder()
                    .label(disk_label)
                    .halign(gtk::Align::Start)
                    .hexpand(true)
                    .css_classes(["heading"])
                    .build();
                let move_up_button = gtk::Button::from_icon_name("go-up-symbolic");
                move_up_button.set_visible(idx > 0);
                {
                    let sender = sender.clone();
                    move_up_button.connect_clicked(move |_| {
                        sender.input(AppMsg::MoveItem(idx, Direction::Up));
                    });
                }
                let move_down_button = gtk::Button::from_icon_name("go-down-symbolic");
                move_down_button.set_visible(idx < album.get_items().len() - 1);
                {
                    let sender = sender.clone();
                    move_down_button.connect_clicked(move |_| {
                        sender.input(AppMsg::MoveItem(idx, Direction::Down));
                    });
                }
                let delete_button = gtk::Button::from_icon_name("user-trash-symbolic");
                delete_button.add_css_class("destructive-action");
                {
                    let sender = sender.clone();
                    delete_button.connect_clicked(move |_| {
                        sender.input(AppMsg::DeleteItem(idx));
                    });
                }
                row_box.append(&draggable);
                row_box.append(&label);
                row_box.append(&move_up_button);
                row_box.append(&move_down_button);
                row_box.append(&delete_button);
                enable_reorder(&row_box, &draggable, idx, sender.clone());
                row_box.upcast()
            }
            AlbumItem::Track(track) => {
                let pos_str = position.map(|p| p.to_string()).unwrap_or_default();
                let row_box = gtk::Box::new(gtk::Orientation::Horizontal, 8);
                let draggable = gtk::Image::from_icon_name("list-drag-handle-symbolic");
                draggable.add_css_class("dim-label");
                draggable.set_cursor(Some(&gtk::gdk::Cursor::builder().name("grab").build()));
                let label = gtk::Label::builder()
                    .label(format!("{pos_str}. {}", track.title))
                    .hexpand(true)
                    .halign(gtk::Align::Start)
                    .ellipsize(gtk::pango::EllipsizeMode::Middle)
                    .build();
                let move_up_button = gtk::Button::from_icon_name("go-up-symbolic");
                move_up_button.set_visible(idx > 0);
                {
                    let sender = sender.clone();
                    move_up_button.connect_clicked(move |_| {
                        sender.input(AppMsg::MoveItem(idx, Direction::Up));
                    });
                }
                let move_down_button = gtk::Button::from_icon_name("go-down-symbolic");
                move_down_button.set_visible(idx < album.get_items().len() - 1);
                {
                    let sender = sender.clone();
                    move_down_button.connect_clicked(move |_| {
                        sender.input(AppMsg::MoveItem(idx, Direction::Down));
                    });
                }
                let edit_button = gtk::Button::from_icon_name("document-edit-symbolic");
                {
                    let sender = sender.clone();
                    edit_button.connect_clicked(move |_| {
                        sender.input(AppMsg::EditTrackRequest(idx));
                    });
                }
                let delete_button = gtk::Button::from_icon_name("user-trash-symbolic");
                delete_button.add_css_class("destructive-action");
                {
                    let sender = sender.clone();
                    delete_button.connect_clicked(move |_| {
                        sender.input(AppMsg::DeleteItem(idx));
                    });
                }
                row_box.append(&draggable);
                row_box.append(&label);
                row_box.append(&move_up_button);
                row_box.append(&move_down_button);
                row_box.append(&edit_button);
                row_box.append(&delete_button);
                enable_reorder(&row_box, &draggable, idx, sender.clone());
                row_box.upcast()
            }
            AlbumItem::Void { size } => {
                let row_box = gtk::Box::new(gtk::Orientation::Horizontal, 8);
                let draggable = gtk::Image::from_icon_name("list-drag-handle-symbolic");
                draggable.add_css_class("dim-label");
                draggable.set_cursor(Some(&gtk::gdk::Cursor::builder().name("grab").build()));
                let label = gtk::Label::builder()
                    .label(format!("Void ({size})"))
                    .halign(gtk::Align::Start)
                    .hexpand(true)
                    .css_classes(["dim-label"])
                    .build();
                let adjustment = gtk::Adjustment::new(*size as f64, 1.0, 999.0, 1.0, 10.0, 0.0);
                let size_spinner = gtk::SpinButton::new(Some(&adjustment), 1.0, 0);
                size_spinner.set_valign(gtk::Align::Center);
                {
                    let sender = sender.clone();
                    size_spinner.connect_value_changed(move |spin| {
                        sender.input(AppMsg::SetVoidSize(idx, spin.value() as u32));
                    });
                }
                let move_up_button = gtk::Button::from_icon_name("go-up-symbolic");
                move_up_button.set_visible(idx > 0);
                {
                    let sender = sender.clone();
                    move_up_button.connect_clicked(move |_| {
                        sender.input(AppMsg::MoveItem(idx, Direction::Up));
                    });
                }
                let move_down_button = gtk::Button::from_icon_name("go-down-symbolic");
                move_down_button.set_visible(idx < album.get_items().len() - 1);
                {
                    let sender = sender.clone();
                    move_down_button.connect_clicked(move |_| {
                        sender.input(AppMsg::MoveItem(idx, Direction::Down));
                    });
                }
                let delete_button = gtk::Button::from_icon_name("user-trash-symbolic");
                delete_button.add_css_class("destructive-action");
                {
                    let sender = sender.clone();
                    delete_button.connect_clicked(move |_| {
                        sender.input(AppMsg::DeleteItem(idx));
                    });
                }
                row_box.append(&draggable);
                row_box.append(&label);
                row_box.append(&move_up_button);
                row_box.append(&move_down_button);
                row_box.append(&size_spinner);
                row_box.append(&delete_button);
                enable_reorder(&row_box, &draggable, idx, sender.clone());
                row_box.upcast()
            }
        };
        container.append(&row);
    }
}

fn enable_reorder(row: &gtk::Box, handle: &impl IsA<gtk::Widget>, idx: usize, sender: ComponentSender<AppModel>) {
    let source = gtk::DragSource::builder().actions(gtk::gdk::DragAction::MOVE).build();
    source.connect_prepare(move |_, _, _| {
        Some(gtk::gdk::ContentProvider::for_value(&(idx as u32).to_value()))
    });
    let weak_row = row.downgrade();
    source.connect_drag_begin(move |source, _| {
        if let Some(row) = weak_row.upgrade() {
            source.set_icon(Some(&gtk::WidgetPaintable::new(Some(&row))), 0, 0);
        }
    });
    handle.add_controller(source);

    let target = gtk::DropTarget::new(u32::static_type(), gtk::gdk::DragAction::MOVE);
    target.connect_drop(move |_, value, _, _| {
        let Ok(from) = value.get::<u32>() else { return false };
        sender.input(AppMsg::ReorderItem(from as usize, idx));
        true
    });
    row.add_controller(target);
}

fn main() {
    i18n::init();
    let app = RelmApp::new("io.github.pisekpiskovec.AlbumCard");
    app.run::<AppModel>(());
}
