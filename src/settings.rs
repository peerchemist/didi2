use serde::{Deserialize, Serialize};
use std::{
    fs, io,
    path::{Path, PathBuf},
};

#[derive(Serialize, Deserialize)]
#[serde(default)]
pub struct Settings {
    pub directory: PathBuf,
    pub playlist: Option<PathBuf>,
    pub track: Option<PathBuf>,
    pub position: f64,
    pub volume: f32,
    pub dark: Option<bool>,
    pub shuffle: bool,
    pub repeat: bool,
    pub window_size: Option<[f32; 2]>,
    pub window_maximized: bool,
}

pub fn music_directory() -> PathBuf {
    dirs::audio_dir()
        .filter(|p| p.is_dir())
        .or_else(dirs::home_dir)
        .unwrap_or_else(|| PathBuf::from("."))
}

impl Default for Settings {
    fn default() -> Self {
        Self {
            directory: music_directory(),
            playlist: None,
            track: None,
            position: 0.0,
            volume: 0.7,
            dark: None,
            shuffle: false,
            repeat: false,
            window_size: None,
            window_maximized: false,
        }
    }
}

pub fn config_directory() -> Option<PathBuf> {
    dirs::config_dir().map(|p| p.join("didi2"))
}

pub fn replace_file(path: &Path, bytes: &[u8]) -> io::Result<()> {
    fs::create_dir_all(path.parent().unwrap())?;
    let temporary = path.with_extension("tmp");
    fs::write(&temporary, bytes)?;
    // Windows rename cannot replace an existing destination.
    #[cfg(target_os = "windows")]
    if path.exists() {
        fs::remove_file(path)?;
    }
    fs::rename(temporary, path)
}

impl Settings {
    pub fn load() -> Self {
        let mut value: Self = config_directory()
            .and_then(|directory| fs::read(directory.join("session.json")).ok())
            .and_then(|bytes| serde_json::from_slice(&bytes).ok())
            .unwrap_or_default();
        if !value.position.is_finite() || value.position < 0.0 {
            value.position = 0.0;
        }
        value.volume = if value.volume.is_finite() {
            value.volume.clamp(0.0, 1.0)
        } else {
            0.7
        };
        if value.window_size.is_some_and(|[width, height]| {
            !width.is_finite()
                || !height.is_finite()
                || !(660.0..=16_384.0).contains(&width)
                || !(310.0..=16_384.0).contains(&height)
        }) {
            value.window_size = None;
        }
        value
    }

    pub fn save(&self) -> io::Result<()> {
        let Some(directory) = config_directory() else {
            return Ok(());
        };
        let bytes = serde_json::to_vec_pretty(self)?;
        replace_file(&directory.join("session.json"), &bytes)?;
        Ok(())
    }
}
