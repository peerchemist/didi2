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
    pub modified: SystemTime,
}

#[derive(Clone, Debug)]
pub struct Folder {
    pub path: PathBuf,
    pub depth: usize,
    pub expanded: bool,
}

pub enum Action {
    Navigate(PathBuf),
    Toggle(PathBuf),
    Refresh,
}

pub struct Listing {
    pub generation: u64,
    pub directory: PathBuf,
    pub folders: Vec<Folder>,
    pub tracks: Arc<Vec<Track>>,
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
        tracks.push(Track {
            name: entry.file_name().to_string_lossy().into_owned(),
            kind: path
                .extension()
                .unwrap_or_default()
                .to_string_lossy()
                .to_ascii_lowercase(),
            path,
            bytes: metadata.len(),
            modified: metadata.modified().unwrap_or(SystemTime::UNIX_EPOCH),
        });
    }
    tracks.sort_by(|a, b| compare(a, b, "name"));
    Ok(tracks)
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
            folders.push(Folder {
                path: entry.path(),
                depth,
                expanded: false,
            });
        }
    }
    folders.sort_by(|a, b| {
        natord::compare_ignore_case(
            &a.path.file_name().unwrap_or_default().to_string_lossy(),
            &b.path.file_name().unwrap_or_default().to_string_lossy(),
        )
    });
    Ok(folders)
}

struct Browser {
    directory: PathBuf,
    folders: Vec<Folder>,
    tracks: Arc<Vec<Track>>,
}

impl Browser {
    fn expand(&mut self, index: usize) -> io::Result<()> {
        if self.folders[index].expanded {
            return Ok(());
        }
        let node = &self.folders[index];
        let children = children(&node.path, node.depth + 1)?;
        self.folders[index].expanded = true;
        self.folders.splice(index + 1..index + 1, children);
        Ok(())
    }

    fn navigate(&mut self, path: PathBuf) -> io::Result<()> {
        let path = fs::canonicalize(path)?;
        let tracks = Arc::new(read_tracks(&path)?);
        if self.folders.is_empty() || !path.starts_with(&self.folders[0].path) {
            self.folders = vec![Folder {
                path: path.clone(),
                depth: 0,
                expanded: false,
            }];
        }
        // Expand only the branch leading to the selected directory.
        let mut index = 0;
        while index < self.folders.len() {
            if path.starts_with(&self.folders[index].path) {
                self.expand(index)?;
            }
            index += 1;
        }
        self.directory = path;
        self.tracks = tracks;
        Ok(())
    }

    fn apply(&mut self, action: Action) -> io::Result<()> {
        match action {
            Action::Navigate(path) => self.navigate(path),
            Action::Refresh => {
                // Refresh resets expansion so renamed/deleted subdirectories cannot linger.
                let old = std::mem::take(&mut self.folders);
                match self.navigate(self.directory.clone()) {
                    Ok(()) => Ok(()),
                    Err(e) => {
                        self.folders = old;
                        Err(e)
                    }
                }
            }
            Action::Toggle(path) => {
                let Some(index) = self.folders.iter().position(|f| f.path == path) else {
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

pub fn worker() -> (mpsc::Sender<(u64, Action)>, mpsc::Receiver<Listing>) {
    let (tx, rx) = mpsc::channel();
    let (result_tx, result_rx) = mpsc::sync_channel(1);
    thread::Builder::new()
        .name("directory-reader".into())
        .spawn(move || {
            let mut browser = Browser {
                directory: PathBuf::new(),
                folders: Vec::new(),
                tracks: Arc::new(Vec::new()),
            };
            while let Ok((generation, action)) = rx.recv() {
                let error = browser
                    .apply(action)
                    .err()
                    .map(|e| format!("Cannot read folder: {e}"));
                if result_tx
                    .send(Listing {
                        generation,
                        directory: browser.directory.clone(),
                        folders: browser.folders.clone(),
                        tracks: browser.tracks.clone(),
                        error,
                    })
                    .is_err()
                {
                    break;
                }
            }
        })
        .expect("start directory reader");
    (tx, result_rx)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn scans_only_supported_files_and_sorts_track_numbers() {
        let dir = std::env::temp_dir().join(format!("didi2-scan-{}", std::process::id()));
        fs::create_dir_all(&dir).unwrap();
        for name in ["10 - Ten.MP3", "2 - Two.flac", "notes.txt"] {
            fs::write(dir.join(name), []).unwrap();
        }
        fs::create_dir_all(dir.join("album.mp3")).unwrap();
        let tracks = read_tracks(&dir).unwrap();
        assert_eq!(tracks.len(), 2);
        assert_eq!(tracks[0].name, "2 - Two.flac");
        let mut browser = Browser {
            directory: PathBuf::new(),
            folders: vec![],
            tracks: Arc::new(vec![]),
        };
        browser.navigate(dir.clone()).unwrap();
        assert_eq!(browser.folders.len(), 2);
        assert!(browser.navigate(dir.join("missing")).is_err());
        assert_eq!(browser.tracks.len(), 2);
        browser
            .apply(Action::Toggle(fs::canonicalize(&dir).unwrap()))
            .unwrap();
        assert_eq!(browser.folders.len(), 1);
        fs::remove_dir_all(dir).unwrap();
    }
}
