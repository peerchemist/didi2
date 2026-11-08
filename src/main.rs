mod audio;
mod library;
mod settings;

use slint::{ComponentHandle, ModelRc, VecModel};
use std::{
    cell::RefCell,
    path::PathBuf,
    rc::Rc,
    sync::{Arc, mpsc},
    time::{Duration, SystemTime},
};

slint::include_modules!();

struct App {
    settings: settings::Settings,
    folders: Vec<library::Folder>,
    tracks: Arc<Vec<library::Track>>,
    visible: Vec<usize>,
    queue: Arc<Vec<library::Track>>,
    order: Vec<usize>,
    queue_index: usize,
    filter: String,
    sort: String,
    descending: bool,
    generation: u64,
    browser: mpsc::Sender<(u64, library::Action)>,
    audio: mpsc::Sender<audio::Command>,
    playback_id: u64,
    loaded: bool,
    duration: f64,
    random: u64,
}

fn clock(seconds: f64) -> String {
    let seconds = seconds.max(0.0) as u64;
    format!("{}'{:02}", seconds / 60, seconds % 60)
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
    fn request(&mut self, ui: &AppWindow, action: library::Action) {
        self.generation += 1;
        ui.set_loading(true);
        ui.set_status("Reading folder…".into());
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
            .filter(|(_, t)| t.name.to_lowercase().contains(&self.filter))
            .map(|(i, _)| i)
            .collect();
        self.visible.sort_by(|&a, &b| {
            let order = library::compare(&self.tracks[a], &self.tracks[b], &self.sort);
            if self.descending {
                order.reverse()
            } else {
                order
            }
        });
        let rows: Vec<_> = self
            .visible
            .iter()
            .map(|&i| {
                let track = &self.tracks[i];
                let date = time::OffsetDateTime::from(track.modified);
                TrackRow {
                    name: track.name.as_str().into(),
                    size: format!("{:.1} MB", track.bytes as f64 / 1_000_000.0).into(),
                    kind: track.kind.as_str().into(),
                    modified: format!(
                        "{:04}-{:02}-{:02}",
                        date.year(),
                        u8::from(date.month()),
                        date.day()
                    )
                    .into(),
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

    fn summary(&self, ui: &AppWindow) {
        let bytes: u64 = self.visible.iter().map(|&i| self.tracks[i].bytes).sum();
        ui.set_status(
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
            .into(),
        );
    }

    fn accept_listing(&mut self, ui: &AppWindow, listing: library::Listing) {
        if listing.generation != self.generation {
            return;
        }
        ui.set_loading(false);
        if !listing.directory.as_os_str().is_empty() {
            self.settings.directory = listing.directory;
            ui.set_directory(self.settings.directory.to_string_lossy().as_ref().into());
        }
        self.folders = listing.folders;
        let folders: Vec<_> = self
            .folders
            .iter()
            .map(|folder| FolderRow {
                name: folder
                    .path
                    .file_name()
                    .unwrap_or(folder.path.as_os_str())
                    .to_string_lossy()
                    .as_ref()
                    .into(),
                depth: folder.depth as i32,
                expanded: folder.expanded,
                selected: folder.path == self.settings.directory,
            })
            .collect();
        ui.set_folders(ModelRc::new(VecModel::from(folders)));
        if !Arc::ptr_eq(&self.tracks, &listing.tracks) {
            self.visible.clear();
            self.tracks = listing.tracks;
        }
        self.rows(ui);
        if let Some(error) = listing.error {
            ui.set_status(error.into());
        }
    }

    fn start_selection(&mut self, ui: &AppWindow, index: i32) {
        if index < 0 || index as usize >= self.visible.len() {
            return;
        }
        self.queue = self.tracks.clone();
        self.order = self.visible.clone();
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
        self.rows(ui);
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
            self.loaded = false;
            self.settings.position = 0.0;
            ui.set_playing(false);
            ui.set_can_seek(false);
            self.rows(ui);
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
                self.rows(ui);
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
                    self.order
                        .sort_by(|&a, &b| library::compare(&self.queue[a], &self.queue[b], "name"));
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
                if let Some(parent) = self.settings.directory.parent() {
                    self.request(ui, library::Action::Navigate(parent.to_path_buf()));
                }
            }
            "home" => self.request(ui, library::Action::Navigate(settings::music_directory())),
            "refresh" => self.request(ui, library::Action::Refresh),
            _ => (),
        }
    }

    fn snapshot(&mut self, ui: &AppWindow, snapshot: audio::Snapshot) {
        if snapshot.id != self.playback_id || !self.loaded {
            return;
        }
        self.settings.position = snapshot.position;
        self.duration = snapshot.duration;
        ui.set_playing(snapshot.playing);
        ui.set_can_seek(snapshot.duration > 0.0);
        ui.set_elapsed(clock(snapshot.position).into());
        ui.set_duration(
            if snapshot.duration > 0.0 {
                clock(snapshot.duration)
            } else {
                "—".into()
            }
            .into(),
        );
        ui.set_progress(if snapshot.duration > 0.0 {
            (snapshot.position / snapshot.duration).clamp(0.0, 1.0) as f32
        } else {
            0.0
        });
        ui.set_audio_info(snapshot.info.into());
        if let Some(error) = snapshot.error {
            if snapshot.failed {
                self.loaded = false;
                self.rows(ui);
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
    let mut quit_after = None;
    let mut snapshot_path = None;
    let mut location = None;
    let mut args = std::env::args_os().skip(1);
    while let Some(arg) = args.next() {
        match arg.to_str() {
            Some("--help" | "-h") => {
                println!(
                    "Didi2 [FOLDER | AUDIO_FILE] [--no-session] [--quit-after SECONDS] [--snapshot FILE.ppm]\n\nA compact directory music player. Passing an audio file starts playback.\n--no-session ignores saved state and does not write settings.\n--snapshot captures the window after 2 seconds (PPM image)."
                );
                return Ok(());
            }
            Some("--no-session") => no_session = true,
            Some("--quit-after") => {
                quit_after = Some(
                    args.next()
                        .ok_or("missing seconds")?
                        .to_string_lossy()
                        .parse::<u64>()?,
                )
            }
            Some("--snapshot") => {
                snapshot_path = Some(PathBuf::from(args.next().ok_or("missing snapshot path")?))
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
    let mut autoplay = None;
    if location.is_none()
        && let Some(parent) = settings.track.as_ref().and_then(|p| p.parent())
        && parent.is_dir()
    {
        settings.directory = parent.to_path_buf();
    }
    if let Some(path) = location {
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
    slint::BackendSelector::new()
        .backend_name("winit".into())
        .renderer_name("software".into())
        .select()?;
    let ui = AppWindow::new()?;
    ui.global::<Palette>().set_dark(settings.dark);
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
        ui.set_elapsed(clock(settings.position).into());
    }
    let (browser, listings) = library::worker();
    let (audio, snapshots) = audio::worker();
    audio.send(audio::Command::Volume(settings.volume))?;
    let app = Rc::new(RefCell::new(App {
        settings,
        folders: vec![],
        tracks: Arc::new(vec![]),
        visible: vec![],
        queue: Arc::new(vec![]),
        order: vec![],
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
    }));
    macro_rules! bind {
        ($method:ident, |$state:ident, $window:ident $(, $arg:ident)*| $body:block) => {{
            let state = app.clone(); let weak = ui.as_weak();
            ui.$method(move |$($arg),*| { if let Some($window) = weak.upgrade() { let mut $state = state.borrow_mut(); $body } });
        }};
    }
    bind!(on_transport, |state, window, command| {
        state.transport(&window, command.as_str());
    });
    bind!(on_navigate, |state, window, path| {
        let value = path.as_str();
        let path = if value == "~" {
            dirs::home_dir().unwrap_or_default()
        } else if let Some(rest) = value.strip_prefix("~/") {
            dirs::home_dir().unwrap_or_default().join(rest)
        } else {
            let path = PathBuf::from(value);
            if path.is_absolute() {
                path
            } else {
                state.settings.directory.join(path)
            }
        };
        state.request(&window, library::Action::Navigate(path));
    });
    bind!(on_folder_selected, |state, window, index| {
        if let Some(folder) = state.folders.get(index as usize) {
            let path = folder.path.clone();
            state.request(&window, library::Action::Navigate(path));
        }
    });
    bind!(on_folder_toggled, |state, window, index| {
        if let Some(folder) = state.folders.get(index as usize) {
            let path = folder.path.clone();
            state.request(&window, library::Action::Toggle(path));
        }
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
        state.settings.dark = !state.settings.dark;
        window.global::<Palette>().set_dark(state.settings.dark);
    });
    let initial = app.borrow().settings.directory.clone();
    app.borrow_mut()
        .request(&ui, library::Action::Navigate(initial));
    let timer = slint::Timer::default();
    let weak = ui.as_weak();
    let timer_app = app.clone();
    let autoplay = RefCell::new(autoplay);
    timer.start(
        slint::TimerMode::Repeated,
        Duration::from_millis(100),
        move || {
            let Some(ui) = weak.upgrade() else {
                return;
            };
            let mut state = timer_app.borrow_mut();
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
        },
    );
    if let Some(seconds) = quit_after {
        slint::Timer::single_shot(Duration::from_secs(seconds), || {
            slint::quit_event_loop().ok();
        });
    }
    if let Some(path) = snapshot_path {
        let weak = ui.as_weak();
        slint::Timer::single_shot(Duration::from_secs(2), move || {
            let result = (|| -> Result<(), Box<dyn std::error::Error>> {
                use std::io::Write;
                let ui = weak.upgrade().ok_or("Window closed")?;
                let buffer = ui.window().take_snapshot()?;
                let mut file = std::io::BufWriter::new(std::fs::File::create(path)?);
                write!(file, "P6\n{} {}\n255\n", buffer.width(), buffer.height())?;
                for pixel in buffer.as_slice() {
                    file.write_all(&[pixel.r, pixel.g, pixel.b])?;
                }
                Ok(())
            })();
            if let Err(error) = result {
                eprintln!("Screenshot failed: {error}");
            }
        });
    }
    ui.run()?;
    if !no_session && let Err(error) = app.borrow().settings.save() {
        eprintln!("Could not save session: {error}");
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn queue_boundaries_and_repeat() {
        assert_eq!(next_index(0, 0, true, true), None);
        assert_eq!(next_index(1, 3, true, false), Some(2));
        assert_eq!(next_index(2, 3, true, false), None);
        assert_eq!(next_index(2, 3, true, true), Some(0));
        assert_eq!(next_index(0, 3, false, false), None);
        assert_eq!(next_index(0, 3, false, true), Some(2));
    }
}

#[cfg(test)]
mod interaction_tests {
    use super::*;
    use slint::Model;

    #[test]
    fn filtering_browsing_shuffle_stop_and_errors_keep_playback_consistent() {
        i_slint_backend_testing::init_no_event_loop();
        let ui = AppWindow::new().unwrap();
        let (browser, _requests) = mpsc::channel();
        let (audio, commands) = mpsc::channel();
        let tracks = Arc::new(
            (1..=5)
                .map(|n| library::Track {
                    path: PathBuf::from(format!("/music/{n}.wav")),
                    name: format!("{n}.wav"),
                    kind: "wav".into(),
                    bytes: 100,
                    modified: SystemTime::UNIX_EPOCH,
                })
                .collect(),
        );
        let mut app = App {
            settings: settings::Settings::default(),
            folders: vec![],
            tracks,
            visible: vec![],
            queue: Arc::new(vec![]),
            order: vec![],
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
            random: 42,
        };
        app.rows(&ui);
        assert_eq!(ui.get_tracks().row_count(), 5);
        ui.set_selected(2);
        app.transport(&ui, "play");
        let first_id = app.playback_id;
        assert!(
            matches!(commands.try_recv().unwrap(), audio::Command::Play { path, .. } if path == std::path::Path::new("/music/3.wav"))
        );
        app.filter = "5".into();
        app.rows(&ui);
        assert_eq!(ui.get_tracks().row_count(), 1);
        assert_eq!(app.order.len(), 5); // Filtering must not alter an active queue.
        app.tracks = Arc::new(vec![]); // Browsing away must not alter it either.
        app.visible.clear();
        app.rows(&ui);
        app.transport(&ui, "next");
        assert_eq!(app.settings.track, Some(PathBuf::from("/music/4.wav")));
        app.snapshot(
            &ui,
            audio::Snapshot {
                id: first_id,
                ended: true,
                ..Default::default()
            },
        );
        assert_eq!(app.settings.track, Some(PathBuf::from("/music/4.wav"))); // stale EOS ignored
        app.transport(&ui, "shuffle");
        assert_eq!(app.queue_index, 0);
        let mut shuffled = app.order.clone();
        shuffled.sort();
        assert_eq!(shuffled, vec![0, 1, 2, 3, 4]);
        for _ in 0..5 {
            app.advance(&ui, true, true);
        }
        assert!(!app.loaded); // Shuffle obeys repeat-off and terminates.
        app.start(&ui, 0.0);
        app.snapshot(
            &ui,
            audio::Snapshot {
                id: app.playback_id,
                failed: true,
                error: Some("No audio device".into()),
                ..Default::default()
            },
        );
        assert_eq!(ui.get_status(), "No audio device");
        assert!(!app.loaded);
        app.start(&ui, 0.0);
        app.transport(&ui, "stop");
        assert!(!app.loaded);
        assert!(!ui.get_playing());
        assert_eq!(app.settings.position, 0.0);
        assert!(!ui.get_can_seek());
    }
}
