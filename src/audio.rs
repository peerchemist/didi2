use rodio::{Decoder, DeviceSinkBuilder, MixerDeviceSink, Player, Source};
use std::{fs::File, path::PathBuf, sync::mpsc, thread, time::Duration};

pub enum Command {
    Play {
        id: u64,
        path: PathBuf,
        position: f64,
    },
    Toggle,
    Stop(u64),
    Seek(f64),
    Volume(f32),
}

#[derive(Clone, Default)]
pub struct Snapshot {
    pub id: u64,
    pub position: f64,
    pub duration: f64,
    pub playing: bool,
    pub ended: bool,
    pub failed: bool,
    pub info: String,
    pub error: Option<String>,
}

pub fn worker() -> (mpsc::Sender<Command>, mpsc::Receiver<Snapshot>) {
    let (tx, rx) = mpsc::channel();
    let (snap_tx, snap_rx) = mpsc::sync_channel(1);
    thread::Builder::new()
        .name("audio-control".into())
        .spawn(move || {
            // Open the audio device only on first playback, so browsing works without a device.
            let mut output: Option<MixerDeviceSink> = None;
            let mut player: Option<Player> = None;
            let mut snapshot = Snapshot::default();
            let mut volume = 0.7;
            loop {
                match rx.recv_timeout(Duration::from_millis(100)) {
                    Ok(Command::Play { id, path, position }) => {
                        player.take();
                        snapshot = Snapshot {
                            id,
                            ..Default::default()
                        };
                        let result = (|| -> Result<(), Box<dyn std::error::Error>> {
                            let decoder = Decoder::try_from(File::open(&path)?)?;
                            snapshot.duration =
                                decoder.total_duration().map_or(0.0, |d| d.as_secs_f64());
                            snapshot.info = format!(
                                "{} Hz · {} ch · {}",
                                decoder.sample_rate(),
                                decoder.channels(),
                                path.extension()
                                    .unwrap_or_default()
                                    .to_string_lossy()
                                    .to_uppercase()
                            );
                            if output.is_none() {
                                let mut device = DeviceSinkBuilder::open_default_sink()?;
                                device.log_on_drop(false);
                                output = Some(device);
                            }
                            let sink = Player::connect_new(output.as_ref().unwrap().mixer());
                            sink.set_volume(volume);
                            sink.append(decoder);
                            if position > 0.0
                                && let Err(e) = sink.try_seek(Duration::from_secs_f64(position))
                            {
                                snapshot.error = Some(format!("Resume seek failed: {e}"));
                            }
                            snapshot.playing = true;
                            player = Some(sink);
                            Ok(())
                        })();
                        if let Err(e) = result {
                            snapshot.failed = true;
                            snapshot.error = Some(format!("Cannot play {}: {e}", path.display()));
                        }
                    }
                    Ok(Command::Toggle) => {
                        if let Some(p) = &player {
                            if p.is_paused() {
                                p.play();
                            } else {
                                p.pause();
                            }
                        }
                    }
                    Ok(Command::Stop(id)) => {
                        player.take();
                        snapshot.id = id;
                        snapshot.playing = false;
                        snapshot.ended = false;
                        snapshot.position = 0.0;
                    }
                    Ok(Command::Seek(position)) => {
                        if let Some(p) = &player
                            && let Err(e) = p.try_seek(Duration::from_secs_f64(position.max(0.0)))
                        {
                            snapshot.error = Some(format!("Cannot seek: {e}"));
                        }
                    }
                    Ok(Command::Volume(value)) => {
                        volume = value.clamp(0.0, 1.0);
                        if let Some(p) = &player {
                            p.set_volume(volume);
                        }
                    }
                    Err(mpsc::RecvTimeoutError::Timeout) => (),
                    Err(mpsc::RecvTimeoutError::Disconnected) => break,
                }
                if let Some(p) = &player {
                    snapshot.position = p.get_pos().as_secs_f64();
                    snapshot.ended = p.empty();
                    snapshot.playing = !snapshot.ended && !p.is_paused();
                }
                // Keep the latest state bounded; end/error flags persist until delivered.
                match snap_tx.try_send(snapshot.clone()) {
                    Ok(()) => {
                        snapshot.error = None;
                    }
                    Err(mpsc::TrySendError::Full(_)) => (),
                    Err(mpsc::TrySendError::Disconnected(_)) => break,
                }
            }
        })
        .expect("start audio worker");
    (tx, snap_rx)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn decodes_and_seeks_a_stream_without_an_audio_device() {
        let rate = 8000_u32;
        let mut wav = Vec::new();
        wav.extend_from_slice(b"RIFF");
        wav.extend_from_slice(&(36 + rate * 2).to_le_bytes());
        wav.extend_from_slice(b"WAVEfmt ");
        wav.extend_from_slice(&16_u32.to_le_bytes());
        wav.extend_from_slice(&1_u16.to_le_bytes());
        wav.extend_from_slice(&1_u16.to_le_bytes());
        wav.extend_from_slice(&rate.to_le_bytes());
        wav.extend_from_slice(&(rate * 2).to_le_bytes());
        wav.extend_from_slice(&2_u16.to_le_bytes());
        wav.extend_from_slice(&16_u16.to_le_bytes());
        wav.extend_from_slice(b"data");
        wav.extend_from_slice(&(rate * 2).to_le_bytes());
        wav.resize(44 + rate as usize * 2, 0);
        let mut decoder = Decoder::try_from(std::io::Cursor::new(wav)).unwrap();
        assert_eq!(decoder.total_duration(), Some(Duration::from_secs(1)));
        decoder.try_seek(Duration::from_millis(500)).unwrap();
        assert!(decoder.next().is_some());
    }
}
