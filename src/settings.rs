use serde::{Deserialize, Serialize};
use std::{fs, io, path::PathBuf};

#[derive(Serialize, Deserialize)]
#[serde(default)]
pub struct Settings {
    pub directory: PathBuf,
    pub track: Option<PathBuf>,
    pub position: f64,
    pub volume: f32,
    pub dark: Option<bool>,
    pub shuffle: bool,
    pub repeat: bool,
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
            track: None,
            position: 0.0,
            volume: 0.7,
            dark: None,
            shuffle: false,
            repeat: false,
        }
    }
}

fn config_file() -> Option<PathBuf> {
    dirs::config_dir().map(|p| p.join("didi2").join("session.json"))
}

impl Settings {
    pub fn load() -> Self {
        let mut value: Self = config_file()
            .and_then(|p| fs::read(p).ok())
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
        value
    }

    pub fn save(&self) -> io::Result<()> {
        let Some(path) = config_file() else {
            return Ok(());
        };
        fs::create_dir_all(path.parent().unwrap())?;
        let temporary = path.with_extension("tmp");
        fs::write(&temporary, serde_json::to_vec_pretty(self)?)?;
        // Windows rename cannot replace an existing destination.
        #[cfg(target_os = "windows")]
        if path.exists() {
            fs::remove_file(&path)?;
        }
        fs::rename(temporary, path)
    }
}
