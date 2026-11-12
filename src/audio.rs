use rodio::{Decoder, DeviceSinkBuilder, MixerDeviceSink, Player, Source};
use std::{
    fs::File,
    path::{Path, PathBuf},
    sync::mpsc,
    thread,
    time::Duration,
};

pub enum Command {
    Play {
        id: u64,
        path: PathBuf,
        position: f64,
    },
    Toggle,
    SetPlaying(bool),
    Stop(u64),
    Seek(f64),
    Volume(f32),
    Shutdown,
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

const DEFAULT_VOLUME: f32 = 0.7;

/// Outcome of handing a snapshot to the UI channel.
enum Publish {
    Sent,
    /// The UI has not consumed the previous snapshot yet; skip this round.
    Stale,
    /// The UI is gone; shut the worker down.
    Closed,
}

/// Mutable state owned by the audio-control thread.
struct Worker {
    output: Option<MixerDeviceSink>,
    player: Option<Player>,
    snapshot: Snapshot,
    volume: f32,
}

impl Worker {
    fn new() -> Self {
        Worker {
            output: None,
            player: None,
            snapshot: Snapshot::default(),
            volume: DEFAULT_VOLUME,
        }
    }

    /// Handle one command. Returns false when the worker should shut down.
    fn handle(&mut self, command: Command) -> bool {
        match command {
            Command::Play { id, path, position } => self.play(id, &path, position),
            Command::Toggle => {
                let pause = self.player.as_ref().is_some_and(|p| !p.is_paused());
                self.set_paused(pause);
            }
            Command::SetPlaying(playing) => self.set_paused(!playing),
            Command::Stop(id) => {
                self.player.take();
                self.output.take();
                self.snapshot.id = id;
                self.snapshot.playing = false;
                self.snapshot.ended = false;
                self.snapshot.position = 0.0;
            }
            Command::Seek(position) => self.seek(position),
            Command::Volume(value) => {
                self.volume = value.clamp(0.0, 1.0);
                if let Some(p) = &self.player {
                    p.set_volume(self.volume);
                }
            }
            Command::Shutdown => return false,
        }
        true
    }

    fn play(&mut self, id: u64, path: &Path, position: f64) {
        self.player.take();
        self.snapshot = Snapshot {
            id,
            ..Default::default()
        };
        if let Err(e) = self.open(path, position) {
            self.output.take();
            self.snapshot.failed = true;
            self.snapshot.error = Some(format!("Cannot play {}: {e}", path.display()));
        }
    }

    fn open(&mut self, path: &Path, position: f64) -> Result<(), Box<dyn std::error::Error>> {
        let decoder = Decoder::try_from(File::open(path)?)?;
        self.snapshot.duration = decoder.total_duration().map_or(0.0, |d| d.as_secs_f64());
        self.snapshot.info = format!(
            "{} Hz · {} ch · {}",
            decoder.sample_rate(),
            decoder.channels(),
            path.extension()
                .unwrap_or_default()
                .to_string_lossy()
                .to_uppercase()
        );
        // Open the audio device only on first playback, so browsing works without a device.
        if self.output.is_none() {
            let mut device = DeviceSinkBuilder::open_default_sink()?;
            device.log_on_drop(false);
            self.output = Some(device);
        }
        let sink = Player::connect_new(self.output.as_ref().unwrap().mixer());
        sink.set_volume(self.volume);
        sink.append(decoder);
        if position > 0.0
            && let Err(e) = sink.try_seek(Duration::from_secs_f64(position))
        {
            self.snapshot.error = Some(format!("Resume seek failed: {e}"));
        }
        self.snapshot.playing = true;
        self.player = Some(sink);
        Ok(())
    }

    fn set_paused(&mut self, paused: bool) {
        if let Some(p) = &self.player {
            if paused {
                p.pause();
            } else {
                p.play();
            }
        }
    }

    fn seek(&mut self, position: f64) {
        if let Some(p) = &self.player
            && let Err(e) = p.try_seek(Duration::from_secs_f64(position.max(0.0)))
        {
            self.snapshot.error = Some(format!("Cannot seek: {e}"));
        }
    }

    /// Pull the latest playback state from the player into the snapshot.
    fn refresh(&mut self) {
        if let Some(p) = &self.player {
            self.snapshot.position = p.get_pos().as_secs_f64();
            self.snapshot.ended = p.empty();
            self.snapshot.playing = !self.snapshot.ended && !p.is_paused();
        }
    }
}

/// Hand the current snapshot to the UI without ever blocking on it.
fn publish(
    snap_tx: &mpsc::SyncSender<Snapshot>,
    snapshot: &Snapshot,
    notify: &impl Fn(),
) -> Publish {
    match snap_tx.try_send(snapshot.clone()) {
        Ok(()) => {
            notify();
            Publish::Sent
        }
        Err(mpsc::TrySendError::Full(_)) => Publish::Stale,
        Err(mpsc::TrySendError::Disconnected(_)) => Publish::Closed,
    }
}

pub fn worker(
    notify: impl Fn() + Send + 'static,
) -> (
    mpsc::Sender<Command>,
    mpsc::Receiver<Snapshot>,
    thread::JoinHandle<()>,
) {
    let (tx, rx) = mpsc::channel();
    let (snap_tx, snap_rx) = mpsc::sync_channel(1);
    let handle = thread::Builder::new()
        .name("audio-control".into())
        .spawn(move || {
            let mut worker = Worker::new();
            loop {
                // Sleep until a command when idle.
                let command = if worker.snapshot.playing {
                    rx.recv_timeout(Duration::from_millis(100))
                } else {
                    rx.recv().map_err(|_| mpsc::RecvTimeoutError::Disconnected)
                };
                let running = match command {
                    Ok(command) => worker.handle(command),
                    Err(mpsc::RecvTimeoutError::Timeout) => true,
                    Err(mpsc::RecvTimeoutError::Disconnected) => false,
                };
                if !running {
                    break;
                }
                worker.refresh();
                // A stale UI snapshot must never prevent transport or shutdown commands.
                match publish(&snap_tx, &worker.snapshot, &notify) {
                    Publish::Sent => worker.snapshot.error = None,
                    Publish::Stale => continue,
                    Publish::Closed => break,
                }
            }
        })
        .expect("start audio worker");
    (tx, snap_rx, handle)
}
