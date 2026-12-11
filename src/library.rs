use crate::playlist;
use ::notify::{EventKind, RecommendedWatcher, RecursiveMode, Watcher};
use slint::SharedString;
use std::{
    cmp::Ordering,
    fs, io,
    path::{Path, PathBuf},
    sync::{Arc, mpsc},
    thread,
    time::{Duration, Instant, SystemTime},
};

#[derive(Clone, Debug)]
pub struct Track {
    pub path: PathBuf,
    // SharedString is refcounted: the UI row model clones these without copying,
    // and the labels are formatted once at read time instead of per rebuild.
    pub name: SharedString,
    pub kind: SharedString,
    pub size_label: SharedString,
    pub modified_label: SharedString,
    pub bytes: u64,
    pub modified: Option<SystemTime>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Location {
    Directory(PathBuf),
    Playlists,
    Playlist(PathBuf),
}

#[derive(Clone, Debug)]
pub struct Folder {
    pub location: Location,
    pub name: SharedString,
    pub depth: usize,
    pub expanded: bool,
}

pub enum Action {
    Navigate(Location),
    Toggle(Location),
    Refresh,
    ReloadPlaylists,
    /// Re-read the current view from disk without resetting the folder tree.
    Rescan,
}

pub struct Listing {
    pub generation: u64,
    pub location: Location,
    pub name: String,
    pub folders: Vec<Folder>,
    pub tracks: Arc<Vec<Track>>,
    pub playlists: Vec<playlist::Saved>,
    pub error: Option<String>,
    /// True when the listing came from an automatic filesystem-event rescan.
    pub rescanned: bool,
}

pub fn supported(path: &Path) -> bool {
    path.extension().and_then(|s| s.to_str()).is_some_and(|s| {
        matches!(
            s.to_ascii_lowercase().as_str(),
            "mp3" | "flac" | "ogg" | "oga" | "wav" | "m4a" | "mp4" | "aac"
        )
    })
}

pub fn read_tracks(path: &Path) -> io::Result<Vec<Track>> {
    let mut tracks = Vec::new();
    for entry in fs::read_dir(path)? {
        let entry = entry?;
        let path = entry.path();
        if !supported(&path) {
            continue;
        }
        let metadata = match entry.metadata() {
            Ok(m) if m.is_file() => m,
            _ => continue,
        };
        let modified = metadata.modified().ok();
        tracks.push(track(path, Some(metadata), modified));
    }
    tracks.sort_by(|a, b| compare(a, b, "name"));
    Ok(tracks)
}

fn track(path: PathBuf, metadata: Option<fs::Metadata>, modified: Option<SystemTime>) -> Track {
    let available = metadata.is_some();
    let bytes = metadata.as_ref().map_or(0, fs::Metadata::len);
    let size_label = if available {
        format!("{:.1} MB", bytes as f64 / 1_000_000.0)
    } else {
        "Missing".to_string()
    };
    let modified_label = modified
        .map(|modified| {
            let date = time::OffsetDateTime::from(modified);
            format!(
                "{:04}-{:02}-{:02}",
                date.year(),
                u8::from(date.month()),
                date.day()
            )
        })
        .unwrap_or_default();
    let name = name(&path);
    Track {
        name: name.into(),
        kind: path
            .extension()
            .unwrap_or_default()
            .to_string_lossy()
            .to_ascii_lowercase()
            .into(),
        size_label: size_label.into(),
        modified_label: modified_label.into(),
        bytes,
        modified,
        path,
    }
}

fn folder(path: PathBuf, depth: usize) -> Folder {
    Folder {
        name: name(&path).into(),
        location: Location::Directory(path),
        depth,
        expanded: false,
    }
}

fn name(path: &Path) -> String {
    path.file_name()
        .unwrap_or(path.as_os_str())
        .to_string_lossy()
        .into_owned()
}

/// Case-insensitive substring test without allocating a lowercased copy of
/// `haystack`; `needle` must already be lowercase.
pub fn contains_fold(haystack: &str, needle: &str) -> bool {
    if needle.is_empty() {
        return true;
    }
    let mut start = haystack.chars().flat_map(char::to_lowercase);
    loop {
        let mut candidate = start.clone();
        if needle.chars().all(|n| candidate.next() == Some(n)) {
            return true;
        }
        if start.next().is_none() {
            return false;
        }
    }
}

pub fn compare(a: &Track, b: &Track, column: &str) -> Ordering {
    let by_name =
        || natord::compare_ignore_case(&a.name, &b.name).then_with(|| a.path.cmp(&b.path));
    match column {
        "size" => a.bytes.cmp(&b.bytes).then_with(by_name),
        "type" => a.kind.cmp(&b.kind).then_with(by_name),
        "modified" => a.modified.cmp(&b.modified).then_with(by_name),
        _ => by_name(),
    }
}

fn children(path: &Path, depth: usize) -> io::Result<Vec<Folder>> {
    let mut folders = Vec::new();
    for entry in fs::read_dir(path)? {
        let entry = entry?;
        // Do not descend through symlinks: an expanded tree must not loop.
        if entry.file_type()?.is_dir() && !entry.file_name().to_string_lossy().starts_with('.') {
            folders.push(folder(entry.path(), depth));
        }
    }
    folders.sort_by(|a, b| natord::compare_ignore_case(&a.name, &b.name));
    Ok(folders)
}

struct Browser {
    location: Location,
    name: String,
    folders: Vec<Folder>,
    tracks: Arc<Vec<Track>>,
    playlist_directory: Option<PathBuf>,
    playlists: Vec<playlist::Saved>,
    playlists_expanded: bool,
}

impl Browser {
    fn new(playlist_directory: Option<PathBuf>) -> Self {
        Self {
            location: Location::Playlists,
            name: "Playlists".into(),
            folders: Vec::new(),
            tracks: Arc::new(Vec::new()),
            playlist_directory,
            playlists: Vec::new(),
            playlists_expanded: true,
        }
    }

    fn reload_playlists(&mut self) -> io::Result<()> {
        if let Some(directory) = &self.playlist_directory {
            self.playlists = playlist::list(directory)?;
        }
        Ok(())
    }

    fn tree(&self) -> Vec<Folder> {
        let mut tree = vec![Folder {
            location: Location::Playlists,
            name: "Playlists".into(),
            depth: 0,
            expanded: self.playlists_expanded,
        }];
        if self.playlists_expanded {
            tree.extend(self.playlists.iter().map(|playlist| Folder {
                location: Location::Playlist(playlist.path.clone()),
                name: playlist.name.as_str().into(),
                depth: 1,
                expanded: false,
            }));
        }
        tree.extend_from_slice(&self.folders);
        tree
    }

    fn expand(&mut self, index: usize) -> io::Result<()> {
        if self.folders[index].expanded {
            return Ok(());
        }
        let node = &self.folders[index];
        let Location::Directory(path) = &node.location else {
            return Ok(());
        };
        let children = children(path, node.depth + 1)?;
        self.folders[index].expanded = true;
        self.folders.splice(index + 1..index + 1, children);
        Ok(())
    }

    fn navigate_directory(&mut self, path: PathBuf) -> io::Result<()> {
        let path = fs::canonicalize(path)?;
        let tracks = Arc::new(read_tracks(&path)?);
        if !self.folders.first().is_some_and(|folder| {
            matches!(&folder.location,
            Location::Directory(root) if path.starts_with(root))
        }) {
            // Re-root at the music directory so the sidebar shows it by default;
            // paths outside it (e.g. network mounts) become the root instead.
            let music = crate::settings::music_directory();
            let root = if path.starts_with(&music) {
                music
            } else {
                path.clone()
            };
            self.folders = vec![folder(root, 0)];
        }
        // Expand only the branch leading to the selected directory.
        let mut index = 0;
        while index < self.folders.len() {
            if matches!(&self.folders[index].location, Location::Directory(folder) if path.starts_with(folder))
            {
                self.expand(index)?;
            }
            index += 1;
        }
        self.name = name(&path);
        self.location = Location::Directory(path);
        self.tracks = tracks;
        Ok(())
    }

    fn rescan(&mut self) -> io::Result<()> {
        let Location::Directory(path) = self.location.clone() else {
            return self.navigate(self.location.clone());
        };
        let path = fs::canonicalize(&path)?;
        self.tracks = Arc::new(read_tracks(&path)?);
        self.location = Location::Directory(path.clone());
        // Refresh this directory's subfolder list in the sidebar without
        // collapsing branches the user expanded.
        if let Some(index) = self
            .folders
            .iter()
            .position(|f| f.location == self.location)
            && self.folders[index].expanded
        {
            let depth = self.folders[index].depth;
            let end = (index + 1..self.folders.len())
                .find(|&i| self.folders[i].depth <= depth)
                .unwrap_or(self.folders.len());
            let expanded: Vec<Location> = self.folders[index + 1..end]
                .iter()
                .filter(|f| f.expanded)
                .map(|f| f.location.clone())
                .collect();
            if let Ok(fresh) = children(&path, depth + 1) {
                self.folders.splice(index + 1..end, fresh);
                for location in expanded {
                    if let Some(i) = self.folders.iter().position(|f| f.location == location) {
                        let _ = self.expand(i);
                    }
                }
            }
        }
        Ok(())
    }

    fn navigate(&mut self, location: Location) -> io::Result<()> {
        match location {
            Location::Directory(path) => self.navigate_directory(path),
            Location::Playlists => {
                self.reload_playlists()?;
                self.playlists_expanded = true;
                self.location = Location::Playlists;
                self.name = "Playlists".into();
                self.tracks = Arc::new(Vec::new());
                Ok(())
            }
            Location::Playlist(path) => {
                self.reload_playlists()?;
                let playlist = playlist::read(&path)?;
                let tracks = playlist
                    .files
                    .into_iter()
                    .map(|path| {
                        let metadata = fs::metadata(&path)
                            .ok()
                            .filter(|metadata| metadata.is_file());
                        track(path, metadata, None)
                    })
                    .collect();
                self.name = playlist.name;
                self.location = Location::Playlist(path);
                self.tracks = Arc::new(tracks);
                self.playlists_expanded = true;
                Ok(())
            }
        }
    }

    fn apply(&mut self, action: Action) -> io::Result<()> {
        match action {
            Action::Navigate(location) => self.navigate(location),
            Action::Refresh => {
                self.reload_playlists()?;
                if !matches!(&self.location, Location::Directory(_)) {
                    return self.navigate(self.location.clone());
                }
                // Refresh resets expansion so renamed/deleted subdirectories cannot linger.
                let old = std::mem::take(&mut self.folders);
                match self.navigate(self.location.clone()) {
                    Ok(()) => Ok(()),
                    Err(e) => {
                        self.folders = old;
                        Err(e)
                    }
                }
            }
            Action::ReloadPlaylists => self.reload_playlists(),
            Action::Rescan => self.rescan(),
            Action::Toggle(Location::Playlists) => {
                self.reload_playlists()?;
                self.playlists_expanded = !self.playlists_expanded;
                Ok(())
            }
            Action::Toggle(Location::Playlist(_)) => Ok(()),
            Action::Toggle(location) => {
                let Some(index) = self.folders.iter().position(|f| f.location == location) else {
                    return Ok(());
                };
                if self.folders[index].expanded {
                    let depth = self.folders[index].depth;
                    let end = (index + 1..self.folders.len())
                        .find(|&i| self.folders[i].depth <= depth)
                        .unwrap_or(self.folders.len());
                    self.folders.drain(index + 1..end);
                    self.folders[index].expanded = false;
                    Ok(())
                } else {
                    self.expand(index)
                }
            }
        }
    }
}

/// Quiet period after the last filesystem event before the view is re-read,
/// so one file operation (which produces several events) triggers one rescan.
const RESCAN_DEBOUNCE: Duration = Duration::from_millis(400);

pub fn worker(
    playlist_directory: Option<PathBuf>,
    notify: impl Fn() + Send + 'static,
) -> (mpsc::Sender<(u64, Action)>, mpsc::Receiver<Listing>) {
    let (tx, rx) = mpsc::channel();
    let (result_tx, result_rx) = mpsc::sync_channel(1);
    thread::Builder::new()
        .name("directory-reader".into())
        .spawn(move || {
            let mut browser = Browser::new(playlist_directory);
            let mut initial_error = browser.reload_playlists().err();
            // Kernel-backed change notification for the directory on screen:
            // inotify on Linux, kqueue/FSEvents on macOS, ReadDirectoryChangesW on Windows.
            let (fs_tx, fs_rx) = mpsc::channel::<()>();
            let mut watcher =
                ::notify::recommended_watcher(move |event: ::notify::Result<::notify::Event>| {
                    if let Ok(event) = event
                        && !matches!(event.kind, EventKind::Access(_))
                    {
                        let _ = fs_tx.send(());
                    }
                })
                .ok();
            let mut watched: Option<PathBuf> = None;
            let mut generation = 0;
            let mut changed_at: Option<Instant> = None;
            loop {
                // Poll with a short timeout so filesystem events are noticed and
                // the debounce window can elapse even when no action arrives.
                match rx.recv_timeout(Duration::from_millis(100)) {
                    Ok((next, action)) => {
                        generation = next;
                        changed_at = None;
                        let error = browser
                            .apply(action)
                            .err()
                            .or_else(|| initial_error.take())
                            .map(|e| format!("Cannot read view: {e}"));
                        // Keep the playlist list fresh for the track context menu on every view.
                        let _ = browser.reload_playlists();
                        // Arm the watch before publishing the listing, so a change
                        // made right after the view appears cannot be missed.
                        watch_current(&mut watcher, &mut watched, &browser.location);
                        if !emit(&browser, generation, error, false, &result_tx, &notify) {
                            break;
                        }
                    }
                    Err(mpsc::RecvTimeoutError::Timeout) => {}
                    Err(mpsc::RecvTimeoutError::Disconnected) => break,
                }
                while fs_rx.try_recv().is_ok() {
                    changed_at = Some(Instant::now());
                }
                if let Some(at) = changed_at
                    && at.elapsed() >= RESCAN_DEBOUNCE
                {
                    changed_at = None;
                    let error = browser
                        .apply(Action::Rescan)
                        .err()
                        .map(|e| format!("Cannot read view: {e}"));
                    let _ = browser.reload_playlists();
                    watch_current(&mut watcher, &mut watched, &browser.location);
                    if !emit(&browser, generation, error, true, &result_tx, &notify) {
                        break;
                    }
                }
            }
        })
        .expect("start directory reader");
    (tx, result_rx)
}

fn emit(
    browser: &Browser,
    generation: u64,
    error: Option<String>,
    rescanned: bool,
    result_tx: &mpsc::SyncSender<Listing>,
    notify: &impl Fn(),
) -> bool {
    if result_tx
        .send(Listing {
            generation,
            location: browser.location.clone(),
            name: browser.name.clone(),
            folders: browser.tree(),
            tracks: browser.tracks.clone(),
            playlists: browser.playlists.clone(),
            error,
            rescanned,
        })
        .is_err()
    {
        return false;
    }
    notify();
    true
}

fn watch_current(
    watcher: &mut Option<RecommendedWatcher>,
    watched: &mut Option<PathBuf>,
    location: &Location,
) {
    let target = match location {
        Location::Directory(path) => Some(path.clone()),
        _ => None,
    };
    if *watched == target {
        return;
    }
    if let (Some(watcher), Some(old)) = (watcher.as_mut(), watched.take()) {
        let _ = watcher.unwatch(&old);
    }
    if let (Some(watcher), Some(new)) = (watcher.as_mut(), target.as_ref())
        && watcher.watch(new, RecursiveMode::NonRecursive).is_ok()
    {
        *watched = target;
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::fs::File;

    #[test]
    fn rescans_when_directory_changes_on_disk() {
        let dir = std::env::temp_dir().join(format!("didi2-watch-test-{}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).unwrap();
        File::create(dir.join("one.mp3")).unwrap();
        let (tx, rx) = worker(None, || {});
        tx.send((1, Action::Navigate(Location::Directory(dir.clone()))))
            .unwrap();
        let listing = rx.recv_timeout(Duration::from_secs(5)).unwrap();
        assert_eq!(listing.generation, 1);
        assert!(!listing.rescanned);
        assert_eq!(listing.tracks.len(), 1);

        // Adding a file on disk triggers an automatic rescan under the same generation.
        File::create(dir.join("two.flac")).unwrap();
        let listing = rx.recv_timeout(Duration::from_secs(10)).unwrap();
        assert_eq!(listing.generation, 1);
        assert!(listing.rescanned);
        assert_eq!(listing.tracks.len(), 2);

        // Removing a file is picked up as well.
        fs::remove_file(dir.join("one.mp3")).unwrap();
        let listing = rx.recv_timeout(Duration::from_secs(10)).unwrap();
        assert!(listing.rescanned);
        assert_eq!(listing.tracks.len(), 1);
        assert_eq!(&*listing.tracks[0].name, "two.flac");

        drop(tx);
        let _ = fs::remove_dir_all(&dir);
    }
}

#[cfg(test)]
mod sidebar_tests {
    use super::*;

    #[test]
    fn sidebar_is_rooted_at_music_directory() {
        let music = crate::settings::music_directory();
        let created_music = !music.is_dir();
        let dir = music.join(format!("didi2-sidebar-test-{}", std::process::id()));
        let sub = dir.join("sub");
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&sub).unwrap();
        let (tx, rx) = worker(None, || {});
        tx.send((1, Action::Navigate(Location::Directory(sub.clone()))))
            .unwrap();
        let listing = rx.recv_timeout(Duration::from_secs(5)).unwrap();
        let root = listing
            .folders
            .iter()
            .find(|f| matches!(f.location, Location::Directory(_)))
            .map(|f| f.location.clone());
        assert_eq!(
            root,
            Some(Location::Directory(music.clone())),
            "tree root should be the music directory"
        );
        // A manual refresh must not collapse the tree to the current directory.
        tx.send((2, Action::Refresh)).unwrap();
        let listing = rx.recv_timeout(Duration::from_secs(5)).unwrap();
        let root = listing
            .folders
            .iter()
            .find(|f| matches!(f.location, Location::Directory(_)))
            .map(|f| f.location.clone());
        assert_eq!(
            root,
            Some(Location::Directory(music.clone())),
            "refresh should keep the music directory as root"
        );
        drop(tx);
        let _ = fs::remove_dir_all(&dir);
        if created_music {
            let _ = fs::remove_dir(&music);
        }
    }
}
