#![cfg_attr(all(windows, not(debug_assertions)), windows_subsystem = "windows")]

mod appearance;
mod audio;
mod library;
mod media;
mod playlist;
mod settings;

use library::{Action, Location};
use slint::{ComponentHandle, Model, ModelRc, VecModel};
use std::{
    cell::RefCell,
    fs,
    path::Path,
    path::PathBuf,
    rc::Rc,
    sync::{Arc, mpsc},
    time::SystemTime,
};

slint::include_modules!();

struct App {
    settings: settings::Settings,
    location: Location,
    folders: Vec<library::Folder>,
    tracks: Arc<Vec<library::Track>>,
    visible: Vec<usize>,
    queue: Arc<Vec<library::Track>>,
    order: Vec<usize>,
    unshuffled_order: Vec<usize>,
    queue_index: usize,
    filter: String,
    sort: String,
    descending: bool,
    generation: u64,
    browser: mpsc::Sender<(u64, Action)>,
    audio: mpsc::Sender<audio::Command>,
    playback_id: u64,
    loaded: bool,
    duration: f64,
    random: u64,
    folder_query: String,
    pending_playlist_edit: Option<(PlaylistAction, PathBuf)>,
}

fn clock(seconds: f64) -> String {
    let seconds = seconds.max(0.0) as u64;
    format!("{}'{:02}", seconds / 60, seconds % 60)
}

fn resolve_path(value: &str, relative_to: &Path) -> PathBuf {
    if value == "~" {
        dirs::home_dir().unwrap_or_default()
    } else if let Some(rest) = value.strip_prefix("~/") {
        dirs::home_dir().unwrap_or_default().join(rest)
    } else {
        let path = PathBuf::from(value);
        if path.is_absolute() {
            path
        } else {
            relative_to.join(path)
        }
    }
}

fn directory_suggestions(value: &str, relative_to: &Path) -> Vec<PathSuggestion> {
    if value.is_empty() || value == "Playlists" || value.starts_with("Playlists / ") {
        return Vec::new();
    }
    let candidate = resolve_path(value, relative_to);
    let list_children = value.ends_with(['/', '\\']);
    let (parent, prefix) = if list_children {
        (candidate.as_path(), "")
    } else {
        (
            candidate.parent().unwrap_or(relative_to),
            candidate
                .file_name()
                .and_then(|name| name.to_str())
                .unwrap_or(""),
        )
    };
    let prefix_lower = prefix.to_lowercase();
    let show_hidden = prefix.starts_with('.');
    let Ok(entries) = fs::read_dir(parent) else {
        return Vec::new();
    };
    let mut matches: Vec<_> = entries
        .filter_map(Result::ok)
        .filter(|entry| entry.path().is_dir())
        .filter_map(|entry| {
            let name = entry.file_name().to_string_lossy().into_owned();
            ((!name.starts_with('.') || show_hidden)
                && name.to_lowercase().starts_with(&prefix_lower))
            .then(|| (name, entry.path()))
        })
        .collect();
    matches.sort_by(|a, b| natord::compare_ignore_case(&a.0, &b.0));
    matches
        .into_iter()
        .take(7)
        .map(|(name, path)| PathSuggestion {
            name: name.into(),
            path: path.to_string_lossy().as_ref().into(),
        })
        .collect()
}

fn next_index(current: usize, length: usize, forward: bool, repeat: bool) -> Option<usize> {
    if length == 0 {
        return None;
    }
    if forward {
        if current + 1 < length {
            Some(current + 1)
        } else {
            repeat.then_some(0)
        }
    } else if current > 0 {
        Some(current - 1)
    } else {
        repeat.then_some(length - 1)
    }
}

impl App {
    fn type_in_folders(&mut self, key: &str) -> i32 {
        match key {
            "clear" => {
                self.folder_query.clear();
                return -1;
            }
            "backspace" => {
                self.folder_query.pop();
            }
            text if !text.is_empty() && text.chars().all(|character| !character.is_control()) => {
                self.folder_query.push_str(text);
            }
            _ => return -2,
        }
        let query = self.folder_query.to_lowercase();
        self.folders
            .iter()
            .position(|folder| folder.name.to_lowercase().starts_with(&query))
            .map_or(-1, |index| index as i32)
    }

    fn request(&mut self, ui: &AppWindow, action: Action) {
        self.generation += 1;
        ui.set_loading(true);
        ui.set_status("Reading view…".into());
        if self.browser.send((self.generation, action)).is_err() {
            ui.set_loading(false);
            ui.set_status("Directory reader is unavailable".into());
        }
    }

    fn rows(&mut self, ui: &AppWindow) {
        let selected_path = self
            .visible
            .get(ui.get_selected() as usize)
            .and_then(|&i| self.tracks.get(i))
            .map(|t| t.path.clone());
        self.visible = self
            .tracks
            .iter()
            .enumerate()
            .filter(|(_, t)| {
                self.filter.is_empty() || library::contains_fold(&t.name, &self.filter)
            })
            .map(|(i, _)| i)
            .collect();
        if !self.sort.is_empty() {
            self.visible.sort_by(|&a, &b| {
                let order = library::compare(&self.tracks[a], &self.tracks[b], &self.sort);
                if self.descending {
                    order.reverse()
                } else {
                    order
                }
            });
        }
        let rows: Vec<_> = self
            .visible
            .iter()
            .map(|&i| {
                let track = &self.tracks[i];
                TrackRow {
                    name: track.name.clone(),
                    size: track.size_label.clone(),
                    kind: track.kind.clone(),
                    modified: track.modified_label.clone(),
                    playing: self.loaded && self.settings.track.as_ref() == Some(&track.path),
                }
            })
            .collect();
        ui.set_tracks(ModelRc::new(VecModel::from(rows)));
        let selected = selected_path
            .as_ref()
            .or(self.settings.track.as_ref())
            .and_then(|path| {
                self.visible
                    .iter()
                    .position(|&i| &self.tracks[i].path == path)
            });
        ui.set_selected(
            selected.map_or(if self.visible.is_empty() { -1 } else { 0 }, |i| i as i32),
        );
        self.summary(ui);
    }

    fn playing_rows(&self, ui: &AppWindow) {
        let rows = ui.get_tracks();
        for (row, &index) in self.visible.iter().enumerate() {
            let playing =
                self.loaded && self.settings.track.as_ref() == Some(&self.tracks[index].path);
            if let Some(mut data) = rows.row_data(row)
                && data.playing != playing
            {
                data.playing = playing;
                rows.set_row_data(row, data);
            }
        }
    }

    fn summary_text(&self) -> String {
        let bytes: u64 = self.visible.iter().map(|&i| self.tracks[i].bytes).sum();
        format!(
            "{} files · {:.1} MB{}",
            self.visible.len(),
            bytes as f64 / 1_000_000.0,
            if self.filter.is_empty() {
                String::new()
            } else {
                format!(" · filtered from {}", self.tracks.len())
            }
        )
    }

    fn summary(&self, ui: &AppWindow) {
        ui.set_status(self.summary_text().into());
    }

    fn accept_listing(&mut self, ui: &AppWindow, listing: library::Listing) {
        if listing.generation != self.generation {
            return;
        }
        ui.set_loading(false);
        if listing.location != self.location {
            self.sort = if matches!(&listing.location, Location::Playlist(_)) {
                ""
            } else {
                "name"
            }
            .into();
            self.descending = false;
            self.visible.clear();
            ui.set_selected(-1);
        }
        self.location = listing.location;
        self.settings.playlist = None;
        let address = match &self.location {
            Location::Directory(path) => {
                self.settings.directory = path.clone();
                path.to_string_lossy().into_owned()
            }
            Location::Playlists => "Playlists".into(),
            Location::Playlist(path) => {
                self.settings.playlist = Some(path.clone());
                format!("Playlists / {}", listing.name)
            }
        };
        ui.set_directory(address.into());
        ui.set_current_playlist_name(listing.name.into());
        ui.set_viewing_playlist(self.settings.playlist.is_some());
        ui.set_show_modified(matches!(&self.location, Location::Directory(_)));
        ui.set_empty_message(match &self.location {
            Location::Playlists => "Select a playlist on the left.\nTo create one, right-click a track in a music folder.",
            Location::Playlist(_) => "This playlist has no files in this view.",
            _ => "No audio files in this view.\nChoose a music folder on the left,\nor enter its path above.",
        }.into());
        self.folders = listing.folders;
        let folders: Vec<_> = self
            .folders
            .iter()
            .map(|folder| FolderRow {
                name: folder.name.clone(),
                depth: folder.depth as i32,
                expanded: folder.expanded,
                selected: folder.location == self.location,
                expandable: !matches!(&folder.location, Location::Playlist(_)),
            })
            .collect();
        ui.set_folders(ModelRc::new(VecModel::from(folders)));
        ui.set_folder_cursor(-1);
        let playlists: Vec<_> = listing
            .playlists
            .iter()
            .map(|saved| PlaylistEntry {
                name: saved.name.as_str().into(),
                path: saved.path.to_string_lossy().as_ref().into(),
            })
            .collect();
        ui.set_playlists(ModelRc::new(VecModel::from(playlists)));
        if !Arc::ptr_eq(&self.tracks, &listing.tracks) {
            self.visible.clear();
            self.tracks = listing.tracks;
            self.rows(ui);
        } else {
            self.summary(ui);
        }
        if let Some(error) = listing.error {
            ui.set_status(error.into());
        } else if listing.rescanned {
            ui.set_status(format!("Re-read from disk · {}", self.summary_text()).into());
        }
    }

    fn track_at(&self, index: i32) -> Option<&library::Track> {
        self.visible.get(index as usize).map(|&i| &self.tracks[i])
    }

    fn add_to_playlist(&mut self, ui: &AppWindow, index: i32, playlist_path: &str) {
        let Some(track) = self.track_at(index) else {
            return;
        };
        let track = track.path.clone();
        self.edit_playlist(ui, Path::new(playlist_path), |saved| {
            if saved.files.contains(&track) {
                return Err(format!("Already in {}", saved.name));
            }
            saved.files.push(track);
            Ok(format!("Added to {}", saved.name))
        });
    }

    fn remove_from_playlist(&mut self, ui: &AppWindow, index: i32) {
        let Location::Playlist(path) = &self.location else {
            return;
        };
        let Some(&file_index) = self.visible.get(index as usize) else {
            return;
        };
        let path = path.clone();
        let track = self.tracks[file_index].path.clone();
        self.edit_playlist(ui, &path, |saved| {
            if saved.files.get(file_index) != Some(&track) {
                return Err("Playlist changed on disk. Refresh and try again.".into());
            }
            saved.files.remove(file_index);
            Ok(format!("Removed from {}", saved.name))
        });
    }

    fn edit_playlist(
        &mut self,
        ui: &AppWindow,
        path: &Path,
        edit: impl FnOnce(&mut playlist::Playlist) -> Result<String, String>,
    ) {
        let Some(directory) = settings::config_directory() else {
            ui.set_status("Configuration directory is unavailable".into());
            return;
        };
        let mut saved = match playlist::read(path) {
            Ok(saved) => saved,
            Err(error) => {
                ui.set_status(format!("Cannot read playlist: {error}").into());
                return;
            }
        };
        let status = match edit(&mut saved) {
            Ok(status) => status,
            Err(status) => {
                ui.set_status(status.into());
                return;
            }
        };
        match playlist::save(&directory.join("playlists"), Some(path), saved) {
            Ok(_) if matches!(&self.location, Location::Playlist(current) if current == path) => {
                self.request(ui, Action::Refresh);
            }
            Ok(_) => ui.set_status(status.into()),
            Err(error) => ui.set_status(format!("Cannot update playlist: {error}").into()),
        }
    }

    fn request_playlist_edit(&mut self, ui: &AppWindow, action: PlaylistAction, index: i32) {
        if ui.get_loading() {
            return;
        }
        let target = match action {
            PlaylistAction::Create => self.track_at(index).map(|track| (&track.path, &track.name)),
            PlaylistAction::Rename | PlaylistAction::Delete => self
                .folders
                .get(index as usize)
                .and_then(|folder| match &folder.location {
                    Location::Playlist(path) => Some((path, &folder.name)),
                    _ => None,
                }),
        };
        let Some((path, target_name)) = target else {
            return;
        };
        let target_name = target_name.clone();
        self.pending_playlist_edit = Some((action, path.clone()));
        ui.invoke_show_playlist_dialog(action, target_name);
    }

    fn confirm_playlist_edit(&mut self, ui: &AppWindow, name: &str) {
        let Some((action, path)) = &self.pending_playlist_edit else {
            return;
        };
        let Some(directory) = settings::config_directory() else {
            ui.set_playlist_error("Configuration directory is unavailable".into());
            return;
        };
        let directory = directory.join("playlists");
        let viewing_target =
            matches!(&self.location, Location::Playlist(current) if current == path);
        let result = match action {
            PlaylistAction::Create => playlist::save(
                &directory,
                None,
                playlist::Playlist {
                    name: name.to_owned(),
                    files: vec![path.clone()],
                },
            ),
            PlaylistAction::Rename => playlist::rename(&directory, path, name),
            PlaylistAction::Delete => playlist::delete(&directory, path),
        };
        if let Err(error) = result {
            ui.set_playlist_error(error.to_string().into());
            return;
        }
        let next = match action {
            PlaylistAction::Rename if viewing_target => Action::Refresh,
            PlaylistAction::Delete if viewing_target => Action::Navigate(Location::Playlists),
            _ => Action::ReloadPlaylists,
        };
        self.pending_playlist_edit = None;
        ui.set_playlist_dialog_visible(false);
        self.request(ui, next);
    }

    fn start_selection(&mut self, ui: &AppWindow, index: i32) {
        if index < 0 || index as usize >= self.visible.len() {
            return;
        }
        self.queue = self.tracks.clone();
        self.order = self.visible.clone();
        self.unshuffled_order = self.order.clone();
        self.queue_index = index as usize;
        let path = &self.queue[self.order[self.queue_index]].path;
        let resume = if self.settings.track.as_ref() == Some(path) {
            self.settings.position
        } else {
            0.0
        };
        if self.settings.shuffle {
            self.shuffle_queue();
        }
        self.start(ui, resume);
    }

    fn shuffle_queue(&mut self) {
        if self.order.is_empty() {
            return;
        }
        self.order.swap(0, self.queue_index);
        self.queue_index = 0;
        // Shuffle the rest once, so every file plays once before Repeat takes effect.
        for i in (2..self.order.len()).rev() {
            self.random ^= self.random << 13;
            self.random ^= self.random >> 7;
            self.random ^= self.random << 17;
            let j = 1 + self.random as usize % i;
            self.order.swap(i, j);
        }
    }

    fn start(&mut self, ui: &AppWindow, position: f64) {
        let Some(&index) = self.order.get(self.queue_index) else {
            return;
        };
        let track = &self.queue[index];
        self.playback_id += 1;
        self.settings.track = Some(track.path.clone());
        self.settings.position = position;
        self.loaded = true;
        self.duration = 0.0;
        ui.set_track_title(
            track
                .path
                .file_stem()
                .unwrap_or_default()
                .to_string_lossy()
                .as_ref()
                .into(),
        );
        ui.set_track_detail(
            track
                .path
                .parent()
                .unwrap_or(&track.path)
                .to_string_lossy()
                .as_ref()
                .into(),
        );
        ui.set_track_detail_navigable(true);
        ui.set_counter(format!("[{} / {}]", self.queue_index + 1, self.order.len()).into());
        ui.set_elapsed(clock(position).into());
        ui.set_duration("—".into());
        ui.set_progress(0.0);
        ui.set_can_seek(false);
        ui.set_playing(false);
        self.audio
            .send(audio::Command::Play {
                id: self.playback_id,
                path: track.path.clone(),
                position,
            })
            .ok();
        self.playing_rows(ui);
        ui.set_status("Opening audio…".into());
    }

    fn advance(&mut self, ui: &AppWindow, forward: bool, automatic: bool) {
        let next = next_index(
            self.queue_index,
            self.order.len(),
            forward,
            self.settings.repeat,
        );
        if let Some(next) = next {
            self.queue_index = next;
            self.start(ui, 0.0);
        } else if automatic {
            self.transport(ui, "stop");
        }
    }

    fn transport(&mut self, ui: &AppWindow, command: &str) {
        match command {
            "play" => {
                if self.loaded {
                    self.audio.send(audio::Command::Toggle).ok();
                } else {
                    self.start_selection(ui, ui.get_selected());
                }
            }
            "stop" => {
                self.playback_id += 1;
                self.loaded = false;
                self.settings.position = 0.0;
                self.audio.send(audio::Command::Stop(self.playback_id)).ok();
                ui.set_playing(false);
                ui.set_can_seek(false);
                ui.set_progress(0.0);
                ui.set_elapsed(clock(0.0).into());
                self.playing_rows(ui);
                self.summary(ui);
            }
            "next" => {
                if self.order.is_empty() {
                    self.start_selection(ui, ui.get_selected());
                } else {
                    self.advance(ui, true, false);
                }
            }
            "previous" => {
                if self.settings.position > 3.0 && self.loaded {
                    self.audio.send(audio::Command::Seek(0.0)).ok();
                } else {
                    self.advance(ui, false, false);
                }
            }
            "forward" | "backward" => {
                if self.loaded {
                    let delta = if command == "forward" { 5.0 } else { -5.0 };
                    self.audio
                        .send(audio::Command::Seek(
                            (self.settings.position + delta).clamp(0.0, self.duration.max(0.0)),
                        ))
                        .ok();
                }
            }
            "shuffle" => {
                self.settings.shuffle = !self.settings.shuffle;
                ui.set_shuffle(self.settings.shuffle);
                if self.settings.shuffle {
                    self.shuffle_queue();
                } else if let Some(&current) = self.order.get(self.queue_index) {
                    self.order.clone_from(&self.unshuffled_order);
                    self.queue_index = self.order.iter().position(|&i| i == current).unwrap_or(0);
                }
                if !self.order.is_empty() {
                    ui.set_counter(
                        format!("[{} / {}]", self.queue_index + 1, self.order.len()).into(),
                    );
                }
            }
            "repeat" => {
                self.settings.repeat = !self.settings.repeat;
                ui.set_repeat(self.settings.repeat);
            }
            "up" => {
                let parent = match &self.location {
                    Location::Directory(path) => path
                        .parent()
                        .map(|parent| Location::Directory(parent.to_path_buf())),
                    Location::Playlist(_) => Some(Location::Playlists),
                    Location::Playlists => None,
                };
                if let Some(parent) = parent {
                    self.request(ui, Action::Navigate(parent));
                }
            }
            "home" => self.request(
                ui,
                Action::Navigate(Location::Directory(settings::music_directory())),
            ),
            "refresh" => self.request(ui, Action::Refresh),
            _ => (),
        }
    }

    fn media_command(&mut self, ui: &AppWindow, command: media::Command) {
        match command {
            media::Command::Play => {
                if self.loaded {
                    self.audio.send(audio::Command::SetPlaying(true)).ok();
                } else if self.order.is_empty() {
                    self.start_selection(ui, ui.get_selected());
                } else {
                    self.start(ui, self.settings.position);
                }
            }
            media::Command::Pause => {
                if self.loaded {
                    self.audio.send(audio::Command::SetPlaying(false)).ok();
                }
            }
            media::Command::Toggle => {
                if self.loaded {
                    self.transport(ui, "play");
                } else {
                    self.media_command(ui, media::Command::Play);
                }
            }
            media::Command::Next => self.transport(ui, "next"),
            media::Command::Previous => self.transport(ui, "previous"),
            media::Command::Stop => self.transport(ui, "stop"),
            media::Command::SeekBy(offset) => {
                self.seek_to(self.settings.position + offset);
            }
            media::Command::SetPosition(position) => self.seek_to(position),
            media::Command::SetVolume(volume) => {
                if volume.is_finite() {
                    self.settings.volume = volume.clamp(0.0, 1.0) as f32;
                    ui.set_volume(self.settings.volume);
                    self.audio
                        .send(audio::Command::Volume(self.settings.volume))
                        .ok();
                }
            }
            media::Command::SetShuffle(shuffle) => {
                if shuffle != self.settings.shuffle {
                    self.transport(ui, "shuffle");
                }
            }
            media::Command::Raise => {
                ui.window().set_minimized(false);
                ui.show().ok();
            }
            media::Command::Quit => {
                slint::quit_event_loop().ok();
            }
        }
    }

    fn seek_to(&mut self, position: f64) {
        if self.loaded && self.duration > 0.0 && position.is_finite() {
            let position = position.clamp(0.0, self.duration);
            self.settings.position = position;
            self.audio.send(audio::Command::Seek(position)).ok();
        }
    }

    fn snapshot(&mut self, ui: &AppWindow, snapshot: audio::Snapshot) {
        if snapshot.id != self.playback_id || !self.loaded {
            return;
        }
        // Set UI properties only when the value actually changed: the audio worker
        // publishes ten snapshots per second, and every set allocates and dirties
        // the scene, causing a software-renderer repaint.
        let elapsed = clock(snapshot.position);
        if &*ui.get_elapsed() != elapsed.as_str() {
            ui.set_elapsed(elapsed.into());
        }
        if self.duration != snapshot.duration {
            ui.set_duration(
                if snapshot.duration > 0.0 {
                    clock(snapshot.duration)
                } else {
                    "—".into()
                }
                .into(),
            );
        }
        self.settings.position = snapshot.position;
        self.duration = snapshot.duration;
        if ui.get_playing() != snapshot.playing {
            ui.set_playing(snapshot.playing);
        }
        let can_seek = snapshot.duration > 0.0;
        if ui.get_can_seek() != can_seek {
            ui.set_can_seek(can_seek);
        }
        // The macOS software backend presents a fresh full-window buffer per redraw.
        // Four progress updates per second keep the seek bar smooth without repainting
        // on every audio snapshot. Transport and end-of-track handling still use each snapshot.
        let display_position = (snapshot.position * 4.0).floor() / 4.0;
        let progress = if snapshot.duration > 0.0 {
            (display_position / snapshot.duration).clamp(0.0, 1.0) as f32
        } else {
            0.0
        };
        if ui.get_progress() != progress {
            ui.set_progress(progress);
        }
        if &*ui.get_audio_info() != snapshot.info.as_str() {
            ui.set_audio_info(snapshot.info.into());
        }
        if let Some(error) = snapshot.error {
            if snapshot.failed {
                self.loaded = false;
                self.playing_rows(ui);
                ui.set_can_seek(false);
            }
            ui.set_status(error.into());
        } else if snapshot.ended {
            self.advance(ui, true, true);
        } else if ui.get_status() == "Opening audio…" {
            self.summary(ui);
        }
    }
}

fn main() -> Result<(), Box<dyn std::error::Error>> {
    let mut no_session = false;
    let mut requested_style = None;
    let mut requested_colors = None;
    let mut location = None;
    for arg in std::env::args_os().skip(1) {
        match arg.to_str() {
            Some("--help" | "-h") => {
                println!(
                    "Didi2 [FOLDER | AUDIO_FILE] [--no-session] [--style=STYLE] [--color-scheme=SCHEME]\n\nA compact directory music player. Passing an audio file starts playback.\n--no-session ignores saved state and does not write settings.\nStyles: auto, macos, adwaita, breeze, classic.\nColor schemes: system, light, dark."
                );
                return Ok(());
            }
            Some("--no-session") => no_session = true,
            Some(value) if value.starts_with("--style=") => {
                requested_style = value.strip_prefix("--style=").map(str::to_owned);
            }
            Some(value) if value.starts_with("--color-scheme=") => {
                requested_colors = value.strip_prefix("--color-scheme=").map(str::to_owned);
            }
            Some(value) if value.starts_with('-') => {
                return Err(format!("Unknown option: {value}").into());
            }
            _ => {
                if location.replace(PathBuf::from(arg)).is_some() {
                    return Err("Only one folder or audio file can be opened".into());
                }
            }
        }
    }
    let mut settings = if no_session {
        settings::Settings::default()
    } else {
        settings::Settings::load()
    };
    let desktop_style = appearance::detect(requested_style.as_deref())?;
    if let Some(requested) = requested_colors.as_deref() {
        settings.dark = appearance::color_scheme(requested)?;
    }
    let mut autoplay = None;
    if location.is_none()
        && settings.playlist.is_none()
        && let Some(parent) = settings.track.as_ref().and_then(|p| p.parent())
        && parent.is_dir()
    {
        settings.directory = parent.to_path_buf();
    }
    if let Some(path) = location {
        settings.playlist = None;
        let path = std::fs::canonicalize(path)?;
        if path.is_file() {
            if !library::supported(&path) {
                return Err("Unsupported audio file extension".into());
            }
            settings.directory = path.parent().unwrap().to_path_buf();
            autoplay = Some(path);
            settings.position = 0.0;
        } else {
            settings.directory = path;
        }
    }
    if !settings.directory.is_dir() {
        settings.directory = settings::music_directory();
    }
    let window_theme = appearance::window_theme(settings.dark);
    let backend = i_slint_backend_winit::Backend::builder()
        .with_window_attributes_hook(move |attributes| attributes.with_theme(window_theme))
        .with_renderer_name("software")
        .build()?;
    slint::platform::set_platform(Box::new(backend))?;
    slint::set_xdg_app_id("didi2")?;
    let ui = AppWindow::new()?;
    if let Some([width, height]) = settings.window_size {
        ui.window().set_size(slint::LogicalSize::new(width, height));
    }
    ui.window().set_maximized(settings.window_maximized);
    ui.set_app_version(env!("CARGO_PKG_VERSION").into());
    ui.global::<Palette>().set_desktop(desktop_style);
    if let Some(dark) = settings.dark {
        ui.global::<Palette>().set_follow_system(false);
        ui.global::<Palette>().set_manual_dark(dark);
    }
    ui.set_volume(settings.volume);
    ui.set_shuffle(settings.shuffle);
    ui.set_repeat(settings.repeat);
    ui.set_directory(settings.directory.to_string_lossy().as_ref().into());
    if let Some(path) = &settings.track {
        ui.set_track_title(
            path.file_stem()
                .unwrap_or_default()
                .to_string_lossy()
                .as_ref()
                .into(),
        );
        ui.set_track_detail("Last session · press Play to resume".into());
        ui.set_track_detail_navigable(false);
        ui.set_elapsed(clock(settings.position).into());
    }
    let initial = settings
        .playlist
        .as_ref()
        .filter(|path| path.is_file())
        .map(|path| Location::Playlist(path.clone()))
        .unwrap_or_else(|| Location::Directory(settings.directory.clone()));
    let weak = ui.as_weak();
    let notify = move || {
        let _ = weak.upgrade_in_event_loop(|ui| ui.invoke_process_events());
    };
    let (browser, listings) = library::worker(
        settings::config_directory().map(|directory| directory.join("playlists")),
        notify.clone(),
    );
    let (audio, snapshots, audio_thread) = audio::worker(notify.clone());
    audio.send(audio::Command::Volume(settings.volume))?;
    let app = Rc::new(RefCell::new(App {
        settings,
        location: Location::Directory(PathBuf::new()),
        folders: vec![],
        tracks: Arc::new(vec![]),
        visible: vec![],
        queue: Arc::new(vec![]),
        order: vec![],
        unshuffled_order: vec![],
        queue_index: 0,
        filter: String::new(),
        sort: "name".into(),
        descending: false,
        generation: 0,
        browser,
        audio,
        playback_id: 0,
        loaded: false,
        duration: 0.0,
        random: SystemTime::now()
            .duration_since(SystemTime::UNIX_EPOCH)?
            .as_nanos() as u64
            | 1,
        folder_query: String::new(),
        pending_playlist_edit: None,
    }));
    macro_rules! bind {
        ($method:ident, |$state:ident, $window:ident $(, $arg:ident)*| $body:block) => {{
            let state = app.clone(); let weak = ui.as_weak();
            ui.$method(move |$($arg),*| { if let Some($window) = weak.upgrade() {
                let mut $state = state.borrow_mut();
                $body
                drop($state);
                $window.invoke_process_events();
            } });
        }};
    }
    bind!(on_transport, |state, window, command| {
        state.transport(&window, command.as_str());
    });
    bind!(on_navigate, |state, window, path| {
        let value = path.as_str();
        let location = if value == "Playlists" {
            Location::Playlists
        } else if matches!(&state.location, Location::Playlist(_))
            && value == format!("Playlists / {}", window.get_current_playlist_name())
        {
            state.location.clone()
        } else {
            let path = resolve_path(value, &state.settings.directory);
            Location::Directory(path)
        };
        state.request(&window, Action::Navigate(location));
    });
    {
        let state = app.clone();
        let weak = ui.as_weak();
        ui.on_complete_path(move |path| {
            let Some(window) = weak.upgrade() else {
                return;
            };
            let state = state.borrow();
            let suggestions = directory_suggestions(path.as_str(), &state.settings.directory);
            window.set_path_suggestions(ModelRc::new(VecModel::from(suggestions)));
        });
    }
    {
        let state = app.clone();
        ui.on_folder_type(move |key| state.borrow_mut().type_in_folders(key.as_str()));
    }
    bind!(on_folder_selected, |state, window, index| {
        if let Some(folder) = state.folders.get(index as usize) {
            let location = folder.location.clone();
            state.request(&window, Action::Navigate(location));
        }
    });
    bind!(on_folder_toggled, |state, window, index| {
        if let Some(folder) = state.folders.get(index as usize) {
            let location = folder.location.clone();
            state.request(&window, Action::Toggle(location));
        }
    });
    bind!(
        on_playlist_edit_requested,
        |state, window, action, index| {
            state.request_playlist_edit(&window, action, index);
        }
    );
    bind!(on_playlist_edit_confirmed, |state, window, name| {
        state.confirm_playlist_edit(&window, name.as_str());
    });
    bind!(on_playlist_edit_canceled, |state, window| {
        state.pending_playlist_edit = None;
        window.set_playlist_dialog_visible(false);
    });
    bind!(on_add_to_playlist, |state, window, index, path| {
        state.add_to_playlist(&window, index, path.as_str());
    });
    bind!(on_remove_from_playlist, |state, window, index| {
        state.remove_from_playlist(&window, index);
    });
    bind!(on_track_activated, |state, window, index| {
        state.start_selection(&window, index);
    });
    bind!(on_filter_changed, |state, window, query| {
        state.filter = query.to_lowercase();
        state.rows(&window);
    });
    bind!(on_sort_by, |state, window, column| {
        if state.sort == column.as_str() {
            state.descending = !state.descending;
        } else {
            state.sort = column.to_string();
            state.descending = false;
        }
        state.rows(&window);
    });
    bind!(on_seek, |state, window, fraction| {
        state.settings.position = state.duration * fraction as f64;
        if state.loaded {
            state
                .audio
                .send(audio::Command::Seek(state.duration * fraction as f64))
                .ok();
        }
        let _ = &window;
    });
    bind!(on_volume_changed, |state, window, volume| {
        state.settings.volume = volume;
        window.set_volume(volume);
        state.audio.send(audio::Command::Volume(volume)).ok();
    });
    bind!(on_theme_changed, |state, window| {
        let palette = window.global::<Palette>();
        let dark = !palette.get_dark();
        state.settings.dark = Some(dark);
        palette.set_follow_system(false);
        palette.set_manual_dark(dark);
        appearance::sync_window(window.window(), Some(dark));
    });
    // Build the physical tree as well when restoring a playlist view.
    if matches!(&initial, Location::Playlist(_)) {
        let directory = app.borrow().settings.directory.clone();
        app.borrow_mut()
            .request(&ui, Action::Navigate(Location::Directory(directory)));
    }
    app.borrow_mut().request(&ui, Action::Navigate(initial));
    let weak = ui.as_weak();
    let event_app = app.clone();
    let autoplay = RefCell::new(autoplay);
    let system_controls = RefCell::new(None);
    ui.on_process_events(move || {
        let Some(ui) = weak.upgrade() else {
            return;
        };
        // The native media API needs the window's running event loop on macOS.
        let mut controls = system_controls.borrow_mut();
        let controls = controls.get_or_insert_with(|| media::Controls::new(notify.clone()));
        let mut state = event_app.borrow_mut();
        for _ in 0..32 {
            let Some(command) = controls.next_command() else {
                break;
            };
            state.media_command(&ui, command);
        }
        while let Ok(listing) = listings.try_recv() {
            state.accept_listing(&ui, listing);
            if !ui.get_loading()
                && let Some(path) = autoplay.borrow_mut().take()
                && let Some(index) = state
                    .visible
                    .iter()
                    .position(|&i| state.tracks[i].path == path)
            {
                state.start_selection(&ui, index as i32);
            }
        }
        while let Ok(snapshot) = snapshots.try_recv() {
            state.snapshot(&ui, snapshot);
        }
        controls.publish(media::State {
            track: state.settings.track.as_deref(),
            playback: if !state.loaded {
                media::Playback::Stopped
            } else if ui.get_playing() {
                media::Playback::Playing
            } else {
                media::Playback::Paused
            },
            position: state.settings.position,
            duration: state.duration,
            volume: state.settings.volume as f64,
            shuffle: state.settings.shuffle,
        });
    });
    let run_result = ui.run();
    app.borrow().audio.send(audio::Command::Shutdown).ok();
    audio_thread.join().ok();
    run_result?;
    if !no_session {
        let window = ui.window();
        let mut state = app.borrow_mut();
        state.settings.window_maximized = window.is_maximized();
        if !window.is_maximized() && !window.is_fullscreen() {
            let size = window.size().to_logical(window.scale_factor());
            state.settings.window_size = Some([size.width, size.height]);
        }
        if let Err(error) = state.settings.save() {
            eprintln!("Could not save session: {error}");
        }
    }
    Ok(())
}
