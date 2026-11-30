use std::net::{SocketAddr, UdpSocket};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::thread;
use std::time::Instant;

use anyhow::{Context, Result};
use ds_proto::{Packet, decode, fragment_frame};
use openh264::OpenH264API;
use openh264::encoder::{
    BitRate, Complexity, Encoder, EncoderConfig, FrameRate, FrameType, IntraFramePeriod,
    RateControlMode, UsageType,
};
use openh264::formats::{RgbaSliceU8, YUVBuffer};

use crate::clock::now_us;
use crate::source::{self, RawFrame, SourceKind};
use crate::stats::Series;

pub struct Opts {
    pub to: SocketAddr,
    pub source: SourceKind,
    pub monitor: usize,
    pub fps: u32,
    pub bitrate_kbps: u32,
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
    let config = EncoderConfig::new()
        .usage_type(UsageType::ScreenContentRealTime)
        .rate_control_mode(RateControlMode::Bitrate)
        .bitrate(BitRate::from_bps(o.bitrate_kbps.saturating_mul(1000)))
        .max_frame_rate(FrameRate::from_hz(o.fps as f32))
        // Lets the encoder drop a frame instead of overshooting the bitrate
        // (a dropped frame is better than a queued, late one).
        .skip_frames(true)
        .complexity(Complexity::Low)
        .adaptive_quantization(false) // not supported for screen content
        .background_detection(false)
        // No periodic I-frames (they cause latency spikes); the receiver asks
        // for one when it joins or loses a frame.
        .intra_frame_period(IntraFramePeriod::from_num_frames(u32::MAX));
    let mut enc = Encoder::with_api_config(OpenH264API::from_source(), config)
        .context("H.264 kodlayıcı açılamadı")?;

    eprintln!(
        "[send] {} adresine gönderiliyor ({:?}, {} fps, {} kbit/s)",
        o.to, o.source, o.fps, o.bitrate_kbps
    );
    let mut yuv: Option<YUVBuffer> = None;
    let mut frame_id = 0u32;
    let (mut convert_ms, mut encode_ms, mut wait_ms) =
        (Series::default(), Series::default(), Series::default());
    let (mut bytes, mut keyframes) = (0usize, 0u32);
    let mut report_at = Instant::now();

    for f in frames {
        let f = crop_to_even(f);
        let t0 = now_us();
        wait_ms.push((t0 - f.captured_us) as f64 / 1000.0);

        let buf = match &mut yuv {
            Some(b) if dims(b) == (f.width, f.height) => b,
            slot => slot.insert(YUVBuffer::new(f.width, f.height)),
        };
        buf.read_rgba8(RgbaSliceU8::new(&f.rgba, (f.width, f.height)));
        let t1 = now_us();

        if want_keyframe.swap(false, Ordering::Relaxed) {
            enc.force_intra_frame();
        }
        let bs = enc.encode(buf)?;
        let keyframe = matches!(bs.frame_type(), FrameType::IDR | FrameType::I);
        let data = bs.to_vec();
        let t2 = now_us();
        convert_ms.push((t1 - t0) as f64 / 1000.0);
        encode_ms.push((t2 - t1) as f64 / 1000.0);
        if data.is_empty() {
            continue;
        }

        for dgram in fragment_frame(frame_id, f.captured_us, keyframe, &data) {
            // The receiver may not be up yet; that's fine, keep going.
            let _ = sock.send(&dgram);
        }
        frame_id = frame_id.wrapping_add(1);
        bytes += data.len();
        keyframes += keyframe as u32;

        if report_at.elapsed().as_secs_f64() >= 1.0 {
            let secs = report_at.elapsed().as_secs_f64();
            eprintln!(
                "[send] {:>5.1} fps | {}x{} | kuyruk {:>4.1} ms | dönüşüm {:>4.1} ms | kodlama {:>4.1} ms (p95 {:>4.1}) | {:>5.1} Mbit/s | anahtar kare {}",
                encode_ms.len() as f64 / secs,
                f.width,
                f.height,
                wait_ms.avg(),
                convert_ms.avg(),
                encode_ms.avg(),
                encode_ms.percentile(0.95),
                bytes as f64 * 8.0 / secs / 1e6,
                keyframes,
            );
            for s in [&mut convert_ms, &mut encode_ms, &mut wait_ms] {
                s.clear();
            }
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

fn dims(b: &YUVBuffer) -> (usize, usize) {
    use openh264::formats::YUVSource;
    b.dimensions()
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
