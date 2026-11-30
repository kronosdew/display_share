use std::net::{SocketAddr, UdpSocket};
use std::sync::mpsc::{Receiver, RecvTimeoutError, Sender, channel};
use std::thread;
use std::time::{Duration, Instant};

use anyhow::{Context, Result};
use ds_proto::{Packet, Reassembler, decode};
use openh264::decoder::Decoder;
use openh264::formats::YUVSource;

use crate::clock::{ClockSync, now_us};
use crate::stats::Series;

/// A decoded frame ready to show.
struct Shown {
    width: usize,
    height: usize,
    /// 0RGB pixels (minifb format).
    #[cfg_attr(not(feature = "window"), allow(dead_code))]
    pixels: Vec<u32>,
    /// Capture time converted to our clock; None until clock sync has a sample.
    captured_local_us: Option<i64>,
}

/// Network-side numbers, sent to the display loop once per second.
#[derive(Default)]
struct NetReport {
    decode_ms: Series,
    bytes: usize,
    lost: u32,
    rtt_us: Option<u64>,
}

enum Msg {
    Frame(Shown),
    Report(NetReport),
}

pub struct Summary {
    pub frames: usize,
}

pub fn bind(listen: SocketAddr) -> Result<UdpSocket> {
    let s = socket2::Socket::new(
        socket2::Domain::for_address(listen),
        socket2::Type::DGRAM,
        Some(socket2::Protocol::UDP),
    )?;
    // Keyframes arrive as a burst of ~100+ datagrams; the default receive
    // buffer (64 KiB on Windows) would drop part of it.
    let _ = s.set_recv_buffer_size(4 << 20);
    s.bind(&listen.into())
        .with_context(|| format!("{listen} dinlenemedi"))?;
    Ok(s.into())
}

pub fn run(listen: SocketAddr, headless: bool, duration: Option<Duration>) -> Result<Summary> {
    run_on(bind(listen)?, headless, duration)
}

pub fn run_on(sock: UdpSocket, headless: bool, duration: Option<Duration>) -> Result<Summary> {
    eprintln!("[recv] {} dinleniyor", sock.local_addr()?);
    let (tx, rx) = channel();
    thread::spawn(move || {
        if let Err(e) = net_loop(sock, tx) {
            eprintln!("[recv] ağ hatası: {e:#}");
        }
    });
    display_loop(rx, headless, duration.map(|d| Instant::now() + d))
}

fn net_loop(sock: UdpSocket, tx: Sender<Msg>) -> Result<()> {
    sock.set_read_timeout(Some(Duration::from_millis(20)))?;
    let mut buf = vec![0u8; 65536];
    let mut out = Vec::new();
    let mut peer: Option<SocketAddr> = None;
    let mut reasm = Reassembler::default();
    let mut decoder = Decoder::new()?;
    let mut clock = ClockSync::default();
    let mut need_keyframe = true;
    let mut last_id: Option<u32> = None;
    let mut last_ping = Instant::now() - Duration::from_secs(1);
    let mut last_kf_request = last_ping;
    let mut report = NetReport::default();
    let mut report_at = Instant::now();
    let mut rgb = Vec::new();

    loop {
        if let Some(p) = peer {
            if last_ping.elapsed() >= Duration::from_millis(200) {
                Packet::Ping { t0_us: now_us() }.encode(&mut out);
                let _ = sock.send_to(&out, p);
                last_ping = Instant::now();
            }
            if need_keyframe && last_kf_request.elapsed() >= Duration::from_millis(250) {
                Packet::KeyframeRequest.encode(&mut out);
                let _ = sock.send_to(&out, p);
                last_kf_request = Instant::now();
            }
        }
        if report_at.elapsed() >= Duration::from_secs(1) {
            report.rtt_us = clock.rtt_us();
            if tx.send(Msg::Report(std::mem::take(&mut report))).is_err() {
                return Ok(());
            }
            report_at = Instant::now();
        }

        let (n, from) = match sock.recv_from(&mut buf) {
            Ok(v) => v,
            Err(e)
                if matches!(
                    e.kind(),
                    std::io::ErrorKind::WouldBlock | std::io::ErrorKind::TimedOut
                ) =>
            {
                continue;
            }
            Err(_) => continue, // e.g. ICMP echoes on Windows
        };
        let pkt = match decode(&buf[..n]) {
            Ok(p) => p,
            Err(_) => continue,
        };
        // F0 trusts the first sender it hears from (no auth yet: LAN only).
        if *peer.get_or_insert(from) != from {
            continue;
        }
        match pkt {
            Packet::Pong { t0_us, t1_us } => clock.add(t0_us, t1_us, now_us()),
            Packet::Video(frag) => {
                let Some(frame) = reasm.push(&frag) else {
                    continue;
                };
                report.bytes += frame.data.len();
                let gap = last_id.is_some_and(|l| frame.frame_id != l.wrapping_add(1));
                last_id = Some(frame.frame_id);
                if gap && !frame.keyframe {
                    report.lost += 1;
                    need_keyframe = true;
                }
                if frame.keyframe {
                    need_keyframe = false;
                }
                if need_keyframe {
                    continue; // can't decode P-frames without their reference
                }
                let t0 = now_us();
                let Some(yuv) = decoder.decode(&frame.data).ok().flatten() else {
                    continue;
                };
                let (w, h) = yuv.dimensions();
                rgb.resize(w * h * 3, 0);
                yuv.write_rgb8(&mut rgb);
                let pixels = rgb
                    .as_chunks::<3>()
                    .0
                    .iter()
                    .map(|&[r, g, b]| (r as u32) << 16 | (g as u32) << 8 | b as u32)
                    .collect();
                report.decode_ms.push((now_us() - t0) as f64 / 1000.0);
                let shown = Shown {
                    width: w,
                    height: h,
                    pixels,
                    captured_local_us: clock.to_local(frame.capture_us),
                };
                if tx.send(Msg::Frame(shown)).is_err() {
                    return Ok(());
                }
            }
            Packet::Ping { .. } | Packet::KeyframeRequest => {}
        }
    }
}

/// Shows frames (or just measures them when headless) and prints stats.
fn display_loop(rx: Receiver<Msg>, headless: bool, deadline: Option<Instant>) -> Result<Summary> {
    #[cfg(feature = "window")]
    let mut window: Option<minifb::Window> = None;
    #[cfg(not(feature = "window"))]
    if !headless {
        anyhow::bail!("bu derleme pencere desteği olmadan yapıldı; --headless kullanın");
    }

    let mut latency = Series::default();
    let mut all_latency = Series::default();
    let mut shown = 0usize;
    let mut shown_this_sec = 0usize;
    let mut size = (0, 0);

    loop {
        if deadline.is_some_and(|d| Instant::now() >= d) {
            break;
        }
        let msg = match rx.recv_timeout(Duration::from_millis(4)) {
            Ok(m) => m,
            Err(RecvTimeoutError::Timeout) => {
                #[cfg(feature = "window")]
                if let Some(w) = &mut window {
                    if !w.is_open() {
                        break;
                    }
                    w.update();
                }
                continue;
            }
            Err(RecvTimeoutError::Disconnected) => break,
        };
        match msg {
            Msg::Report(r) => {
                eprintln!(
                    "[recv] {:>5.1} fps | {}x{} | gecikme ort {:>5.1} ms p95 {:>5.1} ms | çözme {:>4.1} ms | {:>5.1} Mbit/s | rtt {} | kayıp {}",
                    shown_this_sec,
                    size.0,
                    size.1,
                    latency.avg(),
                    latency.percentile(0.95),
                    r.decode_ms.avg(),
                    r.bytes as f64 * 8.0 / 1e6,
                    r.rtt_us
                        .map_or("-".into(), |v| format!("{:.2} ms", v as f64 / 1000.0)),
                    r.lost,
                );
                all_latency.extend(&latency);
                latency.clear();
                shown_this_sec = 0;
            }
            Msg::Frame(f) => {
                size = (f.width, f.height);
                #[cfg(feature = "window")]
                if !headless {
                    let w = match &mut window {
                        Some(w) => w,
                        None => window.insert(open_window(f.width, f.height)?),
                    };
                    if !w.is_open() {
                        break;
                    }
                    w.update_with_buffer(&f.pixels, f.width, f.height)?;
                }
                // "Shown" = handed to the OS compositor. The monitor's own
                // scan-out (0-16 ms at 60 Hz) comes on top of this number.
                if let Some(c) = f.captured_local_us {
                    latency.push((now_us() as i64 - c) as f64 / 1000.0);
                }
                shown += 1;
                shown_this_sec += 1;
            }
        }
    }
    all_latency.extend(&latency);
    eprintln!(
        "[recv] özet: {shown} kare | gecikme ort {:.1} ms, p50 {:.1} ms, p95 {:.1} ms",
        all_latency.avg(),
        all_latency.percentile(0.5),
        all_latency.percentile(0.95)
    );
    Ok(Summary { frames: shown })
}

#[cfg(feature = "window")]
fn open_window(w: usize, h: usize) -> Result<minifb::Window> {
    // Start at half size for big screens; the window can be resized.
    let (iw, ih) = if w > 1600 { (w / 2, h / 2) } else { (w, h) };
    let mut win = minifb::Window::new(
        "display_share F0",
        iw,
        ih,
        minifb::WindowOptions {
            resize: true,
            scale_mode: minifb::ScaleMode::AspectRatioStretch,
            ..Default::default()
        },
    )?;
    win.set_target_fps(0); // we pace on incoming frames, not a timer
    Ok(win)
}
