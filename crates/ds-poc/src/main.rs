//! F0 prototype: capture -> H.264 -> UDP -> decode -> display, with latency
//! measurement. LAN only and NOT encrypted: do not use on untrusted networks.

mod clock;
mod codec;
mod receiver;
mod sender;
mod source;
mod stats;

use std::net::SocketAddr;
use std::time::Duration;

use anyhow::{Result, bail};
use clap::{Parser, Subcommand};

use codec::EncoderKind;
use source::SourceKind;

#[derive(Parser)]
#[command(
    version,
    about = "display_share F0 latency prototype (LAN only, unencrypted)"
)]
struct Cli {
    #[command(subcommand)]
    cmd: Cmd,
}

#[derive(Subcommand)]
enum Cmd {
    /// Share this computer's screen to a receiver.
    Send {
        /// Receiver address, e.g. 192.168.1.20:9000
        #[arg(long)]
        to: SocketAddr,
        #[command(flatten)]
        enc: EncodeArgs,
    },
    /// Receive and show a shared screen.
    Recv {
        #[arg(long, default_value = "0.0.0.0:9000")]
        listen: SocketAddr,
        /// Do not open a window (measure only).
        #[arg(long)]
        headless: bool,
        /// Stop after this many seconds (default: run until the window is closed).
        #[arg(long)]
        seconds: Option<u64>,
    },
    /// Send and receive on this machine (127.0.0.1) to measure the pipeline.
    Loopback {
        #[command(flatten)]
        enc: EncodeArgs,
        #[arg(long)]
        headless: bool,
        #[arg(long, default_value_t = 10)]
        seconds: u64,
    },
    /// List monitors that can be shared.
    Monitors,
}

#[derive(clap::Args, Clone)]
struct EncodeArgs {
    #[arg(long, value_enum, default_value_t = SourceKind::Screen)]
    source: SourceKind,
    /// Monitor index (see `ds-poc monitors`).
    #[arg(long, default_value_t = 0)]
    monitor: usize,
    #[arg(long, default_value_t = 60)]
    fps: u32,
    #[arg(long, default_value_t = 8000)]
    bitrate_kbps: u32,
    /// Which H.264 encoder to use.
    #[arg(long, value_enum, default_value_t = EncoderKind::Auto)]
    encoder: EncoderKind,
}

impl EncodeArgs {
    fn opts(&self, to: SocketAddr) -> sender::Opts {
        sender::Opts {
            to,
            source: self.source,
            monitor: self.monitor,
            fps: self.fps,
            bitrate_kbps: self.bitrate_kbps,
            encoder: self.encoder,
        }
    }
}

fn main() -> Result<()> {
    eprintln!("UYARI: F0 prototipi şifresizdir, yalnızca güvendiğiniz yerel ağda kullanın.");
    match Cli::parse().cmd {
        Cmd::Send { to, enc } => sender::run(enc.opts(to)),
        Cmd::Recv {
            listen,
            headless,
            seconds,
        } => {
            receiver::run(listen, headless, seconds.map(Duration::from_secs))?;
            Ok(())
        }
        Cmd::Loopback {
            enc,
            headless,
            seconds,
        } => {
            let listen: SocketAddr = "127.0.0.1:0".parse()?;
            let socket = receiver::bind(listen)?;
            let to = socket.local_addr()?;
            let opts = enc.opts(to);
            std::thread::spawn(move || {
                if let Err(e) = sender::run(opts) {
                    eprintln!("[send] hata: {e:#}");
                    std::process::exit(1);
                }
            });
            let summary = receiver::run_on(socket, headless, Some(Duration::from_secs(seconds)))?;
            if summary.frames == 0 {
                bail!("hiç kare gösterilmedi");
            }
            Ok(())
        }
        Cmd::Monitors => source::list_monitors(),
    }
}
