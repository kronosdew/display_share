<p align="right"><b>English</b> · <a href="README.tr.md">Türkçe</a></p>

# display_share

Low-latency, end-to-end encrypted, open-source screen sharing and remote collaboration between two computers (Windows / macOS).

**No accounts. No data stored. No cost.**

- 🔒 **Private by design:** end-to-end encryption, pairing with a one-time code plus emoji verification, no telemetry, nothing kept on any server.
- ⚡ **Low latency:** GPU capture and encoding, direct peer-to-peer connection. Target: < 40 ms on LAN, < 100 ms over the internet.
- 🖥️ **Cross-platform:** Windows 10/11 and macOS 13+ (Apple Silicon and Intel), in any direction.
- 🤝 **Collaboration:** remote mouse and keyboard with explicit permission, on-screen annotation, clipboard, file transfer, voice.
- 💸 **Free:** runs on free infrastructure. You can also point it at your own servers.

> [!WARNING]
> **Status: early prototype (F0).** The current `ds-poc` tool is **not encrypted yet**. It is only for latency testing on a local network you trust. Encryption and pairing arrive in F1. See the [roadmap](#roadmap).

## Download

Get the latest version from **[Releases](https://github.com/kronosdew/display_share/releases/latest)**:

| Platform | File |
|---|---|
| Windows 10/11 (x64) | `ds-poc-windows-x64.zip` |
| macOS, Apple Silicon (M1/M2/M3/M4) | `ds-poc-macos-arm64.tar.gz` |
| macOS, Intel | `ds-poc-macos-x64.tar.gz` |

Each file has a matching `.sha256` checksum.

**Unsigned builds:** the app is not code-signed yet, so your OS will warn you the first time you open it.
- **macOS:** open *System Settings → Privacy & Security* and click **Open Anyway**. Alternatively, run `xattr -d com.apple.quarantine ds-poc`.
- **Windows:** in the SmartScreen dialog, choose **More info → Run anyway**.

Updates: the desktop app (from F2) updates itself from inside the app. The prototype must be downloaded again manually.

## Trying the prototype

On the **viewing** computer:

```sh
ds-poc recv                                   # listens on port 9000 and opens a window
```

On the **sharing** computer (use the viewer's local IP address):

```sh
ds-poc monitors                               # list screens
ds-poc send --to 192.168.1.20:9000            # optional: --monitor 0 --fps 60 --bitrate-kbps 8000
```

Encoder: by default the GPU's hardware H.264 encoder is used (macOS: VideoToolbox, Windows: Media Foundation → NVIDIA/Intel/AMD); if it can't start, it falls back to the openh264 software encoder. Force one with `--encoder platform` or `--encoder openh264`. The encoder in use is printed at startup.

To measure on one computer: `ds-poc loopback --seconds 10`

Permissions:
- **macOS:** allow *System Settings → Privacy & Security → Screen Recording* for your terminal app.
- **Windows:** allow the receiver through the firewall when prompted (private network).

What the numbers mean:
- `gecikme` (latency): time from screen capture on the sender until the frame reaches the viewer's window. Clocks are synchronized automatically. Your monitor's refresh time (0–16 ms at 60 Hz) comes on top of this.
- `kodlama` / `çözme` (encode / decode): video encode and decode time (encode includes color conversion).
- `kayıp` (lost): frames lost on the network. A new keyframe is requested automatically.

## Building from source

Requirements: [Rust](https://rustup.rs) (stable).
- **Windows:** Visual Studio Build Tools, with the "Desktop development with C++" workload.
- **macOS:** `xcode-select --install`.

```sh
cargo build --release -p ds-poc     # -> target/release/ds-poc(.exe)
cargo test --workspace
```

## Roadmap

| Phase | Scope | Status |
|---|---|---|
| F0 | Capture → H.264 → UDP → display, latency measurement | 🚧 In progress |
| F1 | End-to-end encryption (Noise + SFrame), code/QR pairing, connecting over the internet | ⏳ |
| F2 | Desktop app (Tauri), in-app updates, remote control, annotation, clipboard, voice | ⏳ |
| F3 | Adaptive quality, hardware encoders, file transfer, hardening | ⏳ |
| F4 | v1.0 release | ⏳ |

The detailed technical plan (in Turkish) is in [`docs/TEKNIK_PLAN.md`](docs/TEKNIK_PLAN.md).

## Security

Please report vulnerabilities privately. See [SECURITY.md](SECURITY.md).

## Contributing

See [CONTRIBUTING.md](CONTRIBUTING.md).

## License

[GPL-3.0](LICENSE). Anyone who distributes a modified version must publish its source code too. This keeps the tool, and every copy of it, open and auditable.
