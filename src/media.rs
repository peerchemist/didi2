use std::path::Path;

#[derive(Clone, Copy, PartialEq, Eq)]
pub enum Playback {
    Stopped,
    Paused,
    Playing,
}

#[cfg_attr(
    not(all(
        feature = "media-controls",
        any(target_os = "linux", target_os = "macos")
    )),
    allow(dead_code)
)]
pub enum Command {
    Play,
    Pause,
    Toggle,
    Next,
    Previous,
    Stop,
    SeekBy(f64),
    SetPosition(f64),
    SetVolume(f64),
    SetShuffle(bool),
    Raise,
    Quit,
}

#[cfg_attr(
    not(all(
        feature = "media-controls",
        any(target_os = "linux", target_os = "macos")
    )),
    allow(dead_code)
)]
pub struct State<'a> {
    pub track: Option<&'a Path>,
    pub playback: Playback,
    pub position: f64,
    pub duration: f64,
    pub volume: f64,
    pub shuffle: bool,
}

#[cfg(all(
    feature = "media-controls",
    any(target_os = "linux", target_os = "macos")
))]
mod platform {
    use super::*;
    use souvlaki::{
        MediaControlEvent, MediaControls, MediaMetadata, MediaPlayback, MediaPosition,
        PlatformConfig, SeekDirection,
    };
    use std::{path::PathBuf, sync::mpsc, time::Duration};

    pub struct Controls {
        controls: Option<MediaControls>,
        events: mpsc::Receiver<Command>,
        metadata: Option<(Option<PathBuf>, Duration)>,
        playback: Option<(Playback, Duration)>,
        volume: Option<f64>,
        shuffle: Option<bool>,
    }

    impl Controls {
        pub fn new(notify: impl Fn() + Send + 'static) -> Self {
            let (sender, events) = mpsc::sync_channel(32);
            let name = format!("didi2.instance{}", std::process::id());
            let controls = (|| {
                let mut controls = MediaControls::new(PlatformConfig {
                    dbus_name: &name,
                    display_name: "Didi2",
                    hwnd: None,
                })?;
                controls.attach(move |event| {
                    let command = match event {
                        MediaControlEvent::Play => Command::Play,
                        MediaControlEvent::Pause => Command::Pause,
                        MediaControlEvent::Toggle => Command::Toggle,
                        MediaControlEvent::Next => Command::Next,
                        MediaControlEvent::Previous => Command::Previous,
                        MediaControlEvent::Stop => Command::Stop,
                        MediaControlEvent::Seek(direction) => {
                            Command::SeekBy(offset(direction, 5.0))
                        }
                        MediaControlEvent::SeekBy(direction, amount) => {
                            Command::SeekBy(offset(direction, amount.as_secs_f64()))
                        }
                        MediaControlEvent::SetPosition(position) => {
                            Command::SetPosition(position.0.as_secs_f64())
                        }
                        MediaControlEvent::SetVolume(volume) => Command::SetVolume(volume),
                        MediaControlEvent::SetShuffle(shuffle) => Command::SetShuffle(shuffle),
                        MediaControlEvent::Raise => Command::Raise,
                        MediaControlEvent::Quit => Command::Quit,
                        _ => return,
                    };
                    // OS callbacks must never block the native event loop.
                    if sender.try_send(command).is_ok() {
                        notify();
                    }
                })?;
                Ok::<_, souvlaki::Error>(controls)
            })()
            .map_err(|error| eprintln!("System media controls unavailable: {error}"))
            .ok();
            Self {
                controls,
                events,
                metadata: None,
                playback: None,
                volume: None,
                shuffle: None,
            }
        }

        pub fn next_command(&mut self) -> Option<Command> {
            let command = self.events.try_recv().ok()?;
            match command {
                // Publish the accepted value even when an invalid or clamped request
                // leaves the controller's current value unchanged.
                Command::SetVolume(_) => self.volume = None,
                Command::SeekBy(_) | Command::SetPosition(_) => self.playback = None,
                _ => (),
            }
            Some(command)
        }

        pub fn publish(&mut self, state: State<'_>) {
            if let Err(error) = self.update(state) {
                eprintln!("System media controls disconnected: {error}");
                self.controls.take();
            }
        }

        fn update(&mut self, state: State<'_>) -> Result<(), souvlaki::Error> {
            let Some(controls) = &mut self.controls else {
                return Ok(());
            };
            let duration = Duration::try_from_secs_f64(state.duration).unwrap_or_default();
            let metadata_changed =
                self.metadata
                    .as_ref()
                    .is_none_or(|(path, previous_duration)| {
                        path.as_deref() != state.track || *previous_duration != duration
                    });
            if metadata_changed {
                let title = state
                    .track
                    .and_then(Path::file_stem)
                    .map(|s| s.to_string_lossy());
                controls.set_metadata(MediaMetadata {
                    title: title.as_deref(),
                    duration: (duration > Duration::ZERO).then_some(duration),
                    ..Default::default()
                })?;
                self.metadata = Some((state.track.map(Path::to_path_buf), duration));
            }
            // Publish OS progress at most once per second to limit native and D-Bus updates.
            let position = Duration::try_from_secs_f64(state.position.max(0.0)).unwrap_or_default();
            let playback_changed = self.playback.is_none_or(|(playback, previous_position)| {
                playback != state.playback
                    || previous_position.as_secs() != position.as_secs()
                    || (playback != Playback::Playing && previous_position != position)
            });
            if metadata_changed || playback_changed {
                let progress = Some(MediaPosition(position));
                controls.set_playback(match state.playback {
                    Playback::Stopped => MediaPlayback::Stopped,
                    Playback::Paused => MediaPlayback::Paused { progress },
                    Playback::Playing => MediaPlayback::Playing { progress },
                })?;
                self.playback = Some((state.playback, position));
            }
            if self.volume != Some(state.volume) {
                #[cfg(target_os = "linux")]
                controls.set_volume(state.volume)?;
                self.volume = Some(state.volume);
            }
            if self.shuffle != Some(state.shuffle) {
                #[cfg(target_os = "macos")]
                controls.set_shuffle(Some(state.shuffle))?;
                self.shuffle = Some(state.shuffle);
            }
            Ok(())
        }
    }

    fn offset(direction: SeekDirection, amount: f64) -> f64 {
        match direction {
            SeekDirection::Forward => amount,
            SeekDirection::Backward => -amount,
        }
    }
}

#[cfg(not(all(
    feature = "media-controls",
    any(target_os = "linux", target_os = "macos")
)))]
mod platform {
    use super::*;
    pub struct Controls;
    impl Controls {
        pub fn new(_notify: impl Fn() + Send + 'static) -> Self {
            Self
        }
        pub fn next_command(&mut self) -> Option<Command> {
            None
        }
        pub fn publish(&mut self, _state: State<'_>) {}
    }
}

pub use platform::Controls;
