use crate::playlist;
use std::{
    cmp::Ordering,
    fs, io,
    path::{Path, PathBuf},
    sync::{Arc, mpsc},
    thread,
    time::SystemTime,
};

#[derive(Clone, Debug)]
pub struct Track {
    pub path: PathBuf,
    pub name: String,
    pub kind: String,
    pub bytes: u64,
    pub modified: Option<SystemTime>,
    pub available: bool,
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
    pub name: String,
    pub depth: usize,
    pub expanded: bool,
}

pub enum Action {
    Navigate(Location),
    Toggle(Location),
    Refresh,
    ReloadPlaylists,
}

pub struct Listing {
    pub generation: u64,
    pub location: Location,
    pub name: String,
    pub folders: Vec<Folder>,
    pub tracks: Arc<Vec<Track>>,
    pub playlists: Vec<playlist::Saved>,
    pub error: Option<String>,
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
    Track {
        name: name(&path),
        kind: path
            .extension()
            .unwrap_or_default()
            .to_string_lossy()
            .to_ascii_lowercase(),
        bytes: metadata.as_ref().map_or(0, fs::Metadata::len),
        modified,
        available: metadata.is_some(),
        path,
    }
}

fn folder(path: PathBuf, depth: usize) -> Folder {
    Folder {
        name: name(&path),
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
                name: playlist.name.clone(),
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
            self.folders = vec![folder(path.clone(), 0)];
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
            while let Ok((generation, action)) = rx.recv() {
                let error = browser
                    .apply(action)
                    .err()
                    .or_else(|| initial_error.take())
                    .map(|e| format!("Cannot read view: {e}"));
                // Keep the playlist list fresh for the track context menu on every view.
                let _ = browser.reload_playlists();
                if result_tx
                    .send(Listing {
                        generation,
                        location: browser.location.clone(),
                        name: browser.name.clone(),
                        folders: browser.tree(),
                        tracks: browser.tracks.clone(),
                        playlists: browser.playlists.clone(),
                        error,
                    })
                    .is_err()
                {
                    break;
                }
                notify();
            }
        })
        .expect("start directory reader");
    (tx, result_rx)
}
