//! display_share wire format (F0 prototype).
//!
//! Every UDP datagram starts with a version byte and a kind byte. Encoded video
//! frames are split into fragments small enough to never be IP-fragmented, and
//! put back together on the receiving side.
//!
//! F0 has no encryption yet: it is a LAN latency prototype only. Noise + SFrame
//! come in F1 and will wrap these packets.

use std::collections::BTreeMap;

pub const VERSION: u8 = 1;

/// Largest datagram we send. Stays under the common 1280-byte IPv6 minimum MTU
/// with room for future encryption overhead.
pub const MAX_DATAGRAM: usize = 1200;

const KIND_VIDEO: u8 = 1;
const KIND_PING: u8 = 2;
const KIND_PONG: u8 = 3;
const KIND_KEYFRAME_REQUEST: u8 = 4;

const FLAG_KEYFRAME: u8 = 1;

/// version + kind + flags + frame_id + frag_idx + frag_count + capture_us
const VIDEO_HEADER: usize = 1 + 1 + 1 + 4 + 2 + 2 + 8;
pub const MAX_FRAGMENT_PAYLOAD: usize = MAX_DATAGRAM - VIDEO_HEADER;

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Packet<'a> {
    Video(Fragment<'a>),
    /// Sent by the receiver; `t0_us` is in the receiver's clock.
    Ping {
        t0_us: u64,
    },
    /// Echo of a ping; `t1_us` is the sender's clock when it answered.
    Pong {
        t0_us: u64,
        t1_us: u64,
    },
    KeyframeRequest,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Fragment<'a> {
    pub frame_id: u32,
    pub frag_idx: u16,
    pub frag_count: u16,
    /// Capture time in the sender's clock, microseconds.
    pub capture_us: u64,
    pub keyframe: bool,
    pub data: &'a [u8],
}

#[derive(Debug, PartialEq, Eq)]
pub enum DecodeError {
    TooShort,
    BadVersion(u8),
    UnknownKind(u8),
    BadFragment,
}

impl Packet<'_> {
    pub fn encode(&self, out: &mut Vec<u8>) {
        out.clear();
        out.push(VERSION);
        match self {
            Packet::Video(f) => {
                out.push(KIND_VIDEO);
                out.push(if f.keyframe { FLAG_KEYFRAME } else { 0 });
                out.extend_from_slice(&f.frame_id.to_be_bytes());
                out.extend_from_slice(&f.frag_idx.to_be_bytes());
                out.extend_from_slice(&f.frag_count.to_be_bytes());
                out.extend_from_slice(&f.capture_us.to_be_bytes());
                out.extend_from_slice(f.data);
            }
            Packet::Ping { t0_us } => {
                out.push(KIND_PING);
                out.extend_from_slice(&t0_us.to_be_bytes());
            }
            Packet::Pong { t0_us, t1_us } => {
                out.push(KIND_PONG);
                out.extend_from_slice(&t0_us.to_be_bytes());
                out.extend_from_slice(&t1_us.to_be_bytes());
            }
            Packet::KeyframeRequest => out.push(KIND_KEYFRAME_REQUEST),
        }
    }
}

pub fn decode(buf: &[u8]) -> Result<Packet<'_>, DecodeError> {
    let [version, kind, rest @ ..] = buf else {
        return Err(DecodeError::TooShort);
    };
    if *version != VERSION {
        return Err(DecodeError::BadVersion(*version));
    }
    match *kind {
        KIND_VIDEO => {
            if rest.len() < VIDEO_HEADER - 2 {
                return Err(DecodeError::TooShort);
            }
            let f = Fragment {
                keyframe: rest[0] & FLAG_KEYFRAME != 0,
                frame_id: u32::from_be_bytes(rest[1..5].try_into().unwrap()),
                frag_idx: u16::from_be_bytes(rest[5..7].try_into().unwrap()),
                frag_count: u16::from_be_bytes(rest[7..9].try_into().unwrap()),
                capture_us: u64::from_be_bytes(rest[9..17].try_into().unwrap()),
                data: &rest[17..],
            };
            if f.frag_count == 0 || f.frag_idx >= f.frag_count {
                return Err(DecodeError::BadFragment);
            }
            Ok(Packet::Video(f))
        }
        KIND_PING => Ok(Packet::Ping {
            t0_us: read_u64(rest, 0)?,
        }),
        KIND_PONG => Ok(Packet::Pong {
            t0_us: read_u64(rest, 0)?,
            t1_us: read_u64(rest, 8)?,
        }),
        KIND_KEYFRAME_REQUEST => Ok(Packet::KeyframeRequest),
        k => Err(DecodeError::UnknownKind(k)),
    }
}

fn read_u64(buf: &[u8], at: usize) -> Result<u64, DecodeError> {
    buf.get(at..at + 8)
        .map(|b| u64::from_be_bytes(b.try_into().unwrap()))
        .ok_or(DecodeError::TooShort)
}

/// Splits one encoded frame into ready-to-send datagrams.
pub fn fragment_frame(frame_id: u32, capture_us: u64, keyframe: bool, data: &[u8]) -> Vec<Vec<u8>> {
    let chunks: Vec<&[u8]> = if data.is_empty() {
        vec![&[]]
    } else {
        data.chunks(MAX_FRAGMENT_PAYLOAD).collect()
    };
    let frag_count = u16::try_from(chunks.len()).expect("frame too large for one u16 of fragments");
    chunks
        .into_iter()
        .enumerate()
        .map(|(i, chunk)| {
            let mut buf = Vec::with_capacity(VIDEO_HEADER + chunk.len());
            Packet::Video(Fragment {
                frame_id,
                frag_idx: i as u16,
                frag_count,
                capture_us,
                keyframe,
                data: chunk,
            })
            .encode(&mut buf);
            buf
        })
        .collect()
}

#[derive(Debug, PartialEq, Eq)]
pub struct Frame {
    pub frame_id: u32,
    pub capture_us: u64,
    pub keyframe: bool,
    pub data: Vec<u8>,
}

struct Partial {
    capture_us: u64,
    keyframe: bool,
    parts: Vec<Option<Vec<u8>>>,
    received: usize,
}

/// Puts fragments back into frames. Frames are only ever delivered in
/// increasing `frame_id` order: anything older than the last delivered frame
/// is dropped, because for live screen sharing a late frame is a useless frame.
#[derive(Default)]
pub struct Reassembler {
    pending: BTreeMap<u32, Partial>,
    last_delivered: Option<u32>,
}

/// How many incomplete frames we keep around waiting for missing fragments.
const MAX_PENDING: usize = 8;

impl Reassembler {
    pub fn push(&mut self, f: &Fragment<'_>) -> Option<Frame> {
        if self.last_delivered.is_some_and(|last| f.frame_id <= last) {
            return None;
        }
        let entry = self.pending.entry(f.frame_id).or_insert_with(|| Partial {
            capture_us: f.capture_us,
            keyframe: f.keyframe,
            parts: vec![None; f.frag_count as usize],
            received: 0,
        });
        let slot = entry.parts.get_mut(f.frag_idx as usize)?; // count mismatch: ignore
        if slot.is_none() {
            *slot = Some(f.data.to_vec());
            entry.received += 1;
        }
        if entry.received == entry.parts.len() {
            let p = self.pending.remove(&f.frame_id).unwrap();
            // Everything older than this frame can no longer be shown.
            self.pending.retain(|&id, _| id > f.frame_id);
            self.last_delivered = Some(f.frame_id);
            return Some(Frame {
                frame_id: f.frame_id,
                capture_us: p.capture_us,
                keyframe: p.keyframe,
                data: p.parts.into_iter().flatten().flatten().collect(),
            });
        }
        while self.pending.len() > MAX_PENDING {
            self.pending.pop_first();
        }
        None
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn frags(id: u32, len: usize) -> (Vec<u8>, Vec<Vec<u8>>) {
        let data: Vec<u8> = (0..len).map(|i| (i % 251) as u8).collect();
        let f = fragment_frame(id, 1000 + id as u64, id == 0, &data);
        (data, f)
    }

    fn push_raw(r: &mut Reassembler, dgram: &[u8]) -> Option<Frame> {
        match decode(dgram).unwrap() {
            Packet::Video(f) => r.push(&f),
            p => panic!("unexpected {p:?}"),
        }
    }

    #[test]
    fn control_packets_roundtrip() {
        let mut buf = Vec::new();
        for p in [
            Packet::Ping { t0_us: 42 },
            Packet::Pong {
                t0_us: 42,
                t1_us: u64::MAX,
            },
            Packet::KeyframeRequest,
        ] {
            p.encode(&mut buf);
            assert_eq!(decode(&buf).unwrap(), p);
        }
    }

    #[test]
    fn datagrams_fit_mtu() {
        let (_, f) = frags(1, 100_000);
        assert!(f.iter().all(|d| d.len() <= MAX_DATAGRAM));
        assert_eq!(f.len(), 100_000usize.div_ceil(MAX_FRAGMENT_PAYLOAD));
    }

    #[test]
    fn reassembles_out_of_order() {
        let (data, mut f) = frags(0, 5000);
        f.reverse();
        let mut r = Reassembler::default();
        let mut out = None;
        for d in &f {
            out = push_raw(&mut r, d).or(out);
        }
        let frame = out.unwrap();
        assert_eq!(frame.data, data);
        assert!(frame.keyframe);
        assert_eq!(frame.capture_us, 1000);
    }

    #[test]
    fn duplicate_fragment_is_harmless() {
        let (data, f) = frags(3, 3000);
        let mut r = Reassembler::default();
        assert!(push_raw(&mut r, &f[0]).is_none());
        assert!(push_raw(&mut r, &f[0]).is_none());
        assert!(push_raw(&mut r, &f[1]).is_none());
        assert_eq!(push_raw(&mut r, &f[2]).unwrap().data, data);
    }

    #[test]
    fn late_frame_is_dropped_after_newer_one_completes() {
        let (_, old) = frags(1, 3000);
        let (_, new) = frags(2, 100);
        let mut r = Reassembler::default();
        assert!(push_raw(&mut r, &old[0]).is_none()); // frame 1 incomplete
        assert_eq!(push_raw(&mut r, &new[0]).unwrap().frame_id, 2);
        // rest of frame 1 arrives late: must not be delivered
        assert!(push_raw(&mut r, &old[1]).is_none());
        assert!(push_raw(&mut r, &old[2]).is_none());
    }

    #[test]
    fn rejects_garbage() {
        assert_eq!(decode(&[]), Err(DecodeError::TooShort));
        assert_eq!(decode(&[9, 1]), Err(DecodeError::BadVersion(9)));
        assert_eq!(decode(&[VERSION, 99]), Err(DecodeError::UnknownKind(99)));
        assert_eq!(
            decode(&[VERSION, KIND_VIDEO, 0]),
            Err(DecodeError::TooShort)
        );
        let mut bad = fragment_frame(1, 0, false, &[1, 2, 3]).remove(0);
        bad[9] = 0; // frag_count high byte
        bad[10] = 0; // frag_count = 0
        assert_eq!(decode(&bad), Err(DecodeError::BadFragment));
    }
}
