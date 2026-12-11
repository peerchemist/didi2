use serde::{Deserialize, Serialize};
use std::{
    fs, io,
    path::{Path, PathBuf},
};

#[derive(Serialize, Deserialize)]
pub struct Playlist {
    pub name: String,
    pub files: Vec<PathBuf>,
}

#[derive(Clone)]
pub struct Saved {
    pub path: PathBuf,
    pub name: String,
}

/// Only the display name is needed to list playlists; parsing the whole file
/// (including every track path) on each view change wastes memory and CPU.
#[derive(Deserialize)]
struct PlaylistName {
    #[serde(default)]
    name: String,
}

impl Playlist {
    fn validate(&self) -> io::Result<()> {
        if self.name.trim().is_empty() {
            return Err(io::Error::other("A playlist needs a name"));
        }
        if let Some(path) = self.files.iter().find(|path| !path.is_absolute()) {
            return Err(io::Error::other(format!(
                "Playlist files must use absolute paths: {}",
                path.display()
            )));
        }
        Ok(())
    }
}

pub fn read(path: &Path) -> io::Result<Playlist> {
    let playlist: Playlist = serde_json::from_slice(&fs::read(path)?)?;
    playlist.validate()?;
    Ok(playlist)
}

fn validate_path(directory: &Path, path: &Path) -> io::Result<()> {
    if path.parent() != Some(directory) {
        return Err(io::Error::other(
            "Playlist is outside the playlists directory",
        ));
    }
    Ok(())
}

pub fn rename(directory: &Path, path: &Path, name: &str) -> io::Result<()> {
    validate_path(directory, path)?;
    let mut playlist = read(path)?;
    playlist.name = name.to_owned();
    save(directory, Some(path), playlist)
}

pub fn delete(directory: &Path, path: &Path) -> io::Result<()> {
    validate_path(directory, path)?;
    match fs::remove_file(path) {
        Err(error) if error.kind() == io::ErrorKind::NotFound => Ok(()),
        result => result,
    }
}

pub fn list(directory: &Path) -> io::Result<Vec<Saved>> {
    fs::create_dir_all(directory)?;
    let mut playlists = Vec::new();
    for entry in fs::read_dir(directory)? {
        let entry = entry?;
        let path = entry.path();
        if !entry.file_type()?.is_file()
            || !path
                .extension()
                .is_some_and(|extension| extension.eq_ignore_ascii_case("json"))
        {
            continue;
        }
        // Keep damaged playlists visible: selecting one reports the parse error.
        let name = fs::read(&path)
            .ok()
            .and_then(|bytes| serde_json::from_slice::<PlaylistName>(&bytes).ok())
            .map(|header| header.name)
            .filter(|name| !name.trim().is_empty())
            .unwrap_or_else(|| {
                path.file_stem()
                    .unwrap_or_default()
                    .to_string_lossy()
                    .into_owned()
            });
        playlists.push(Saved { path, name });
    }
    playlists.sort_by(|a, b| {
        natord::compare_ignore_case(&a.name, &b.name).then_with(|| a.path.cmp(&b.path))
    });
    Ok(playlists)
}

pub fn save(directory: &Path, existing: Option<&Path>, mut playlist: Playlist) -> io::Result<()> {
    playlist.name = playlist.name.trim().to_owned();
    playlist.validate()?;
    fs::create_dir_all(directory)?;
    let path = if let Some(path) = existing {
        validate_path(directory, path)?;
        path.to_path_buf()
    } else {
        // Keep filenames portable; the JSON retains the full display name.
        let stem: String = playlist
            .name
            .chars()
            .take(48)
            .map(|c| {
                if c.is_alphanumeric() || c == '-' {
                    c
                } else {
                    '_'
                }
            })
            .collect();
        let mut counter = 0u32;
        loop {
            let suffix = if counter == 0 {
                String::new()
            } else {
                format!("-{counter}")
            };
            let path = directory.join(format!("playlist-{stem}{suffix}.json"));
            if !path.exists() {
                break path;
            }
            counter += 1;
        }
    };
    let bytes = serde_json::to_vec_pretty(&playlist)?;
    crate::settings::replace_file(&path, &bytes)
}
