//! H.264 encoders: the OS hardware encoder where available (macOS
//! VideoToolbox, Windows Media Foundation), openh264 in software otherwise.
//! All of them output Annex-B, which is what the receiver's decoder expects.

#[cfg(target_os = "windows")]
mod mf;
mod sw;
#[cfg(target_os = "macos")]
mod vt;

use anyhow::Result;

use crate::source::RawFrame;

pub struct Encoded {
    /// H.264 Annex-B bitstream (start-code delimited NAL units).
    pub data: Vec<u8>,
    pub keyframe: bool,
}

pub trait VideoEncoder {
    /// Human-readable name, e.g. "VideoToolbox (donanım)".
    fn name(&self) -> String;
    /// Encodes one frame of the size given at creation. Returns `None` when
    /// the encoder dropped the frame (e.g. to stay within the bitrate).
    fn encode(&mut self, frame: &RawFrame, force_keyframe: bool) -> Result<Option<Encoded>>;
}

#[derive(clap::ValueEnum, Clone, Copy, Debug)]
pub enum EncoderKind {
    /// OS hardware encoder, falling back to openh264 if it can't start.
    Auto,
    /// OS encoder only (VideoToolbox / Media Foundation); fail if unavailable.
    Platform,
    /// openh264 software encoder.
    Openh264,
}

#[derive(Clone, Copy)]
pub struct Params {
    pub width: usize,
    pub height: usize,
    pub fps: u32,
    pub bitrate_bps: u32,
}

pub fn create(kind: EncoderKind, p: Params) -> Result<Box<dyn VideoEncoder>> {
    match kind {
        EncoderKind::Openh264 => Ok(Box::new(sw::Openh264::new(p)?)),
        EncoderKind::Platform => platform(p),
        EncoderKind::Auto => platform(p).or_else(|e| {
            eprintln!("[send] işletim sistemi kodlayıcısı açılamadı ({e:#}); openh264'e geçiliyor");
            Ok(Box::new(sw::Openh264::new(p)?))
        }),
    }
}

#[cfg(target_os = "macos")]
fn platform(p: Params) -> Result<Box<dyn VideoEncoder>> {
    Ok(Box::new(vt::VtEncoder::new(p)?))
}

#[cfg(target_os = "windows")]
fn platform(p: Params) -> Result<Box<dyn VideoEncoder>> {
    Ok(Box::new(mf::MfEncoder::new(p)?))
}

#[cfg(not(any(target_os = "macos", target_os = "windows")))]
fn platform(_: Params) -> Result<Box<dyn VideoEncoder>> {
    anyhow::bail!("bu işletim sisteminde donanım kodlayıcı desteği yok")
}

/// Converts length-prefixed (AVCC) NAL units to Annex-B start codes.
#[cfg_attr(not(target_os = "macos"), allow(dead_code))]
pub fn avcc_to_annexb(src: &[u8], len_size: usize, out: &mut Vec<u8>) {
    let mut i = 0;
    while i + len_size <= src.len() {
        let n = src[i..i + len_size]
            .iter()
            .fold(0usize, |acc, &b| acc << 8 | b as usize);
        i += len_size;
        let Some(nal) = src.get(i..i + n) else { break };
        out.extend_from_slice(&[0, 0, 0, 1]);
        out.extend_from_slice(nal);
        i += n;
    }
}

/// RGBA -> NV12 (BT.601), the input format Media Foundation encoders accept.
#[cfg_attr(not(target_os = "windows"), allow(dead_code))]
pub fn rgba_to_nv12(f: &RawFrame, out: &mut Vec<u8>) {
    use openh264::formats::{RgbaSliceU8, YUVBuffer, YUVSource};
    let (w, h) = (f.width, f.height);
    let mut yuv = YUVBuffer::new(w, h);
    yuv.read_rgba8(RgbaSliceU8::new(&f.rgba, (w, h)));
    out.clear();
    out.extend_from_slice(yuv.y());
    for (u, v) in yuv.u().iter().zip(yuv.v()) {
        out.extend_from_slice(&[*u, *v]);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn avcc_conversion() {
        let src = [0, 0, 0, 2, 0x67, 1, 0, 0, 0, 1, 0x65];
        let mut out = Vec::new();
        avcc_to_annexb(&src, 4, &mut out);
        assert_eq!(out, [0, 0, 0, 1, 0x67, 1, 0, 0, 0, 1, 0x65]);
        // truncated input must not panic
        out.clear();
        avcc_to_annexb(&[0, 0, 0, 9, 1], 4, &mut out);
        assert!(out.is_empty());
    }

    #[test]
    fn nv12_layout() {
        let f = RawFrame {
            width: 4,
            height: 2,
            rgba: vec![255; 4 * 2 * 4],
            captured_us: 0,
        };
        let mut out = Vec::new();
        rgba_to_nv12(&f, &mut out);
        assert_eq!(out.len(), 4 * 2 + 4); // Y plane + interleaved UV (2x1 chroma)
        assert!(out[..8].iter().all(|&y| y > 230)); // white
        assert!(out[8..].iter().all(|&c| (120..=136).contains(&c))); // neutral chroma
    }
}
