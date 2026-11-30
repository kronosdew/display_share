use std::sync::mpsc::{Receiver, SyncSender, TrySendError, sync_channel};
use std::thread;
use std::time::Duration;

use anyhow::Result;

use crate::clock::now_us;

#[derive(clap::ValueEnum, Clone, Copy, Debug)]
pub enum SourceKind {
    /// Real screen capture (Windows: WGC/DXGI, macOS: ScreenCaptureKit).
    Screen,
    /// Synthetic moving test pattern (works everywhere, used for tests).
    Pattern,
}

pub struct RawFrame {
    pub width: usize,
    pub height: usize,
    pub rgba: Vec<u8>,
    /// When we got the frame from the OS, in our clock.
    pub captured_us: u64,
}

/// Starts producing frames. The channel holds at most one waiting frame:
/// if the encoder is busy, newer frames replace older ones instead of queueing
/// (queueing would only add latency).
pub fn start(kind: SourceKind, monitor: usize, fps: u32) -> Result<Receiver<RawFrame>> {
    let (tx, rx) = sync_channel(1);
    match kind {
        SourceKind::Pattern => {
            thread::spawn(move || pattern(tx, fps));
        }
        SourceKind::Screen => screen::start(tx, monitor, fps)?,
    }
    Ok(rx)
}

/// Returns false when the consumer is gone.
fn offer(tx: &SyncSender<RawFrame>, f: RawFrame) -> bool {
    !matches!(tx.try_send(f), Err(TrySendError::Disconnected(_)))
}

fn pattern(tx: SyncSender<RawFrame>, fps: u32) {
    const W: usize = 1920;
    const H: usize = 1080;
    let period = Duration::from_secs_f64(1.0 / fps.max(1) as f64);
    let mut n = 0usize;
    loop {
        let started = std::time::Instant::now();
        let mut rgba = vec![0u8; W * H * 4];
        let bar = (n * 16) % W;
        for y in 0..H {
            for x in 0..W {
                let p = (y * W + x) * 4;
                let on_bar = x >= bar && x < bar + 64;
                rgba[p] = if on_bar { 255 } else { (x * 255 / W) as u8 };
                rgba[p + 1] = if on_bar { 255 } else { (y * 255 / H) as u8 };
                rgba[p + 2] = if on_bar { 255 } else { 96 };
                rgba[p + 3] = 255;
            }
        }
        if !offer(
            &tx,
            RawFrame {
                width: W,
                height: H,
                rgba,
                captured_us: now_us(),
            },
        ) {
            return;
        }
        n += 1;
        thread::sleep(period.saturating_sub(started.elapsed()));
    }
}

#[cfg(any(target_os = "windows", target_os = "macos"))]
mod screen {
    use super::*;
    use anyhow::{Context, anyhow};
    use xcap::{Monitor, VideoRecorderOptions};

    pub fn start(tx: SyncSender<RawFrame>, monitor: usize, fps: u32) -> Result<()> {
        // The recorder lives on its own thread (it may not be Send on every OS);
        // setup errors are reported back before we return.
        let (ready_tx, ready_rx) = sync_channel::<Result<()>>(1);
        thread::spawn(move || {
            let setup = || -> Result<_> {
                let m = Monitor::all()?
                    .into_iter()
                    .nth(monitor)
                    .with_context(|| format!("monitör {monitor} bulunamadı"))?;
                let (rec, frames) =
                    m.video_recorder_with_options(VideoRecorderOptions::default().fps(fps))?;
                rec.start()?;
                Ok((rec, frames))
            };
            let (_rec, frames) = match setup() {
                Ok(v) => {
                    let _ = ready_tx.send(Ok(()));
                    v
                }
                Err(e) => {
                    let _ = ready_tx.send(Err(e));
                    return;
                }
            };
            for f in frames {
                let raw = RawFrame {
                    width: f.width as usize,
                    height: f.height as usize,
                    rgba: f.raw,
                    captured_us: now_us(),
                };
                if !offer(&tx, raw) {
                    return;
                }
            }
        });
        ready_rx
            .recv()
            .map_err(|_| anyhow!("yakalama iş parçacığı durdu"))?
    }

    pub fn list() -> Result<()> {
        for (i, m) in Monitor::all()?.iter().enumerate() {
            println!(
                "{i}: {} {}x{} @{}Hz{}",
                m.name()?,
                m.width()?,
                m.height()?,
                m.frequency()?,
                if m.is_primary()? { " (birincil)" } else { "" }
            );
        }
        Ok(())
    }
}

#[cfg(not(any(target_os = "windows", target_os = "macos")))]
mod screen {
    use super::*;

    pub fn start(_: SyncSender<RawFrame>, _: usize, _: u32) -> Result<()> {
        anyhow::bail!("ekran yakalama yalnızca Windows ve macOS'ta var; --source pattern kullanın")
    }

    pub fn list() -> Result<()> {
        start(sync_channel(1).0, 0, 0)
    }
}

pub fn list_monitors() -> Result<()> {
    screen::list()
}
