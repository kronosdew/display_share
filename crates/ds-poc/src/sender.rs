use std::net::{SocketAddr, UdpSocket};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::thread;
use std::time::Instant;

use anyhow::Result;
use ds_proto::{Packet, decode, fragment_frame};

use crate::clock::now_us;
use crate::codec::{self, EncoderKind, VideoEncoder};
use crate::source::{self, RawFrame, SourceKind};
use crate::stats::Series;

pub struct Opts {
    pub to: SocketAddr,
    pub source: SourceKind,
    pub monitor: usize,
    pub fps: u32,
    pub bitrate_kbps: u32,
    pub encoder: EncoderKind,
}

pub fn run(o: Opts) -> Result<()> {
    let bind: SocketAddr = if o.to.is_ipv4() {
        "0.0.0.0:0"
    } else {
        "[::]:0"
    }
    .parse()?;
    let sock = UdpSocket::bind(bind)?;
    sock.connect(o.to)?;
    let want_keyframe = Arc::new(AtomicBool::new(false));
    spawn_control(sock.try_clone()?, want_keyframe.clone());

    let frames = source::start(o.source, o.monitor, o.fps)?;
    eprintln!(
        "[send] {} adresine gönderiliyor ({:?}, {} fps, {} kbit/s)",
        o.to, o.source, o.fps, o.bitrate_kbps
    );
    // Created on the first frame, and again whenever the screen size changes.
    let mut enc: Option<(Box<dyn VideoEncoder>, (usize, usize))> = None;
    let mut frame_id = 0u32;
    let (mut encode_ms, mut wait_ms) = (Series::default(), Series::default());
    let (mut bytes, mut keyframes) = (0usize, 0u32);
    let mut report_at = Instant::now();

    for f in frames {
        let f = crop_to_even(f);
        let t0 = now_us();
        wait_ms.push((t0 - f.captured_us) as f64 / 1000.0);

        let size = (f.width, f.height);
        let mut force_keyframe = want_keyframe.swap(false, Ordering::Relaxed);
        let encoder = match &mut enc {
            Some((e, s)) if *s == size => e,
            slot => {
                let params = codec::Params {
                    width: f.width,
                    height: f.height,
                    fps: o.fps,
                    bitrate_bps: o.bitrate_kbps.saturating_mul(1000),
                };
                let e = codec::create(o.encoder, params)?;
                eprintln!("[send] kodlayıcı: {} ({}x{})", e.name(), f.width, f.height);
                force_keyframe = true;
                &mut slot.insert((e, size)).0
            }
        };
        let out = encoder.encode(&f, force_keyframe)?;
        encode_ms.push((now_us() - t0) as f64 / 1000.0);
        let Some(out) = out else { continue };

        for dgram in fragment_frame(frame_id, f.captured_us, out.keyframe, &out.data) {
            // The receiver may not be up yet; that's fine, keep going.
            let _ = sock.send(&dgram);
        }
        frame_id = frame_id.wrapping_add(1);
        bytes += out.data.len();
        keyframes += out.keyframe as u32;

        if report_at.elapsed().as_secs_f64() >= 1.0 {
            let secs = report_at.elapsed().as_secs_f64();
            eprintln!(
                "[send] {:>5.1} fps | {}x{} | kuyruk {:>4.1} ms | kodlama {:>4.1} ms (p95 {:>4.1}) | {:>5.1} Mbit/s | anahtar kare {}",
                encode_ms.len() as f64 / secs,
                f.width,
                f.height,
                wait_ms.avg(),
                encode_ms.avg(),
                encode_ms.percentile(0.95),
                bytes as f64 * 8.0 / secs / 1e6,
                keyframes,
            );
            encode_ms.clear();
            wait_ms.clear();
            (bytes, keyframes) = (0, 0);
            report_at = Instant::now();
        }
    }
    Ok(())
}

/// Answers pings (for clock sync) and keyframe requests from the receiver.
fn spawn_control(sock: UdpSocket, want_keyframe: Arc<AtomicBool>) {
    thread::spawn(move || {
        let mut buf = [0u8; 2048];
        let mut out = Vec::new();
        loop {
            // Errors here are usually ICMP "port unreachable" echoes from a
            // receiver that isn't running yet; ignore and keep listening.
            let Ok(n) = sock.recv(&mut buf) else { continue };
            match decode(&buf[..n]) {
                Ok(Packet::Ping { t0_us }) => {
                    Packet::Pong {
                        t0_us,
                        t1_us: now_us(),
                    }
                    .encode(&mut out);
                    let _ = sock.send(&out);
                }
                Ok(Packet::KeyframeRequest) => want_keyframe.store(true, Ordering::Relaxed),
                _ => {}
            }
        }
    });
}

/// H.264 4:2:0 needs even dimensions; drop the last row/column if needed.
fn crop_to_even(f: RawFrame) -> RawFrame {
    let (w, h) = (f.width & !1, f.height & !1);
    if (w, h) == (f.width, f.height) {
        return f;
    }
    let mut rgba = Vec::with_capacity(w * h * 4);
    for row in f.rgba.chunks_exact(f.width * 4).take(h) {
        rgba.extend_from_slice(&row[..w * 4]);
    }
    RawFrame {
        width: w,
        height: h,
        rgba,
        ..f
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn crop_odd_frame() {
        let f = RawFrame {
            width: 3,
            height: 3,
            rgba: (0..36).collect(),
            captured_us: 7,
        };
        let c = crop_to_even(f);
        assert_eq!((c.width, c.height, c.captured_us), (2, 2, 7));
        assert_eq!(
            c.rgba,
            [0, 1, 2, 3, 4, 5, 6, 7, 12, 13, 14, 15, 16, 17, 18, 19]
        );
    }
}
