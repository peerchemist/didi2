//! Isolates the exact production audio worker, with no GUI toolkit initialized or used.
//! Pass a folder for the idle control, or a WAV/audio file to initialize playback.
#[path = "../src/audio.rs"]
#[allow(dead_code)]
mod audio;
use std::{
    path::PathBuf,
    time::{Duration, Instant},
};
fn main() -> Result<(), Box<dyn std::error::Error>> {
    let mut location = None;
    let mut seconds = 30_u64;
    let mut args = std::env::args_os().skip(1);
    while let Some(arg) = args.next() {
        match arg.to_str() {
            Some("--no-session") => (),
            Some("--quit-after") => {
                seconds = args
                    .next()
                    .ok_or("missing seconds")?
                    .to_string_lossy()
                    .parse()?
            }
            _ => location = Some(PathBuf::from(arg)),
        }
    }
    let location = location.ok_or("Pass a folder (idle) or audio file (playback)")?;
    let engine = if location.is_file() {
        let (tx, rx) = audio::worker();
        tx.send(audio::Command::Volume(0.7))?;
        tx.send(audio::Command::Play {
            id: 1,
            path: location,
            position: 0.0,
        })?;
        Some((tx, rx))
    } else {
        None
    };
    let start = Instant::now();
    while start.elapsed().as_secs() < seconds {
        if let Some((_, rx)) = &engine {
            while let Ok(snapshot) = rx.try_recv() {
                if snapshot.failed {
                    return Err(snapshot
                        .error
                        .unwrap_or_else(|| "Playback failed".into())
                        .into());
                }
            }
        }
        std::thread::sleep(Duration::from_millis(100));
    }
    Ok(())
}
