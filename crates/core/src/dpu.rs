//! Distributed power (DPU) messages on 452.925/452.950/457.925/457.950 MHz: checksums and fields.
//! Layout and confidence of each field: `docs/technical/protocols.md`. Values whose meaning or unit is not
//! verified are named `*_raw`; bytes of unknown meaning are only in the message hex.

use serde::Serialize;

pub const SYNC: [u8; 2] = [0x3b, 0x16];
/// Byte 3 of a message from the lead and from a remote.
const LEAD: u8 = 0x43;
const REMOTE: u8 = 0xc4;
/// Byte 3 of a lead message that is sent a second time, about 0.3 s after the first. Observed: it
/// is [`LEAD`] with bit 3 set, the LRC fits it, and the CRC is still that of the first message.
/// That the bit means "repeated copy" is inferred from this; who sends the copy is unknown.
const LEAD_REPEATED: u8 = LEAD | 0x08;
/// Message lengths (bytes) heard so far.
pub const LENGTHS: [usize; 5] = [12, 20, 23, 24, 28];
/// Accepted range of the length byte.
pub const MIN_LEN: usize = 10;
pub const MAX_LEN: usize = 80;

/// CRC-16, polynomial 0x8005, initial value 0, MSB first.
pub fn crc16(bytes: &[u8]) -> u16 {
    bytes.iter().fold(0u16, |crc, &b| {
        (0..8).fold(crc ^ ((b as u16) << 8), |c, _| {
            (c << 1) ^ if c & 0x8000 != 0 { 0x8005 } else { 0 }
        })
    })
}

/// A complete message: sync, matching length byte, CRC-16 and LRC (XOR of all bytes = 0).
/// The CRC of a repeated copy ([`LEAD_REPEATED`]) is that of the first message.
pub fn valid(m: &[u8]) -> bool {
    let n = m.len();
    if !(MIN_LEN..=MAX_LEN).contains(&n)
        || m[..2] != SYNC
        || m[2] as usize != n
        || m.iter().fold(0, |a, b| a ^ b) != 0
    {
        return false;
    }
    let mut body = m[..n - 3].to_vec();
    if body[3] == LEAD_REPEATED {
        body[3] = LEAD;
    }
    crc16(&body).to_be_bytes() == m[n - 3..n - 1]
}

/// The 11 bits of one async word: start 0, 8 data bits LSB first, odd parity, stop 1.
pub fn word_bits(b: u8) -> [u8; 11] {
    let mut w = [0; 11];
    for (i, bit) in w[1..9].iter_mut().enumerate() {
        *bit = b >> i & 1;
    }
    w[9] = 1 - (b.count_ones() % 2) as u8;
    w[10] = 1;
    w
}

/// `3B 16 len body crc crc lrc` around `body` (tests, simulation).
pub fn encode(body: &[u8]) -> Vec<u8> {
    let mut m = SYNC.to_vec();
    m.push(body.len() as u8 + 6);
    m.extend_from_slice(body);
    let crc = crc16(&m);
    m.extend(crc.to_be_bytes());
    m.push(m.iter().fold(0, |a, b| a ^ b));
    m
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "lowercase")]
pub enum Role {
    Lead,
    Remote,
    /// Header byte not seen before.
    Other,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "lowercase")]
pub enum Kind {
    /// Lead, every ~20 s when nothing changes.
    Poll,
    /// Lead: throttle and brake settings for the remotes.
    Command,
    /// Remote: its state.
    Status,
    Unknown,
}

#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct DpuFrame {
    pub role: Role,
    pub kind: Kind,
    /// Radio address of the transmitting unit, hex. Not a road number.
    pub addr: String,
    /// Same value on the lead and the remote of one train, hex (meaning unknown).
    pub train_key: String,
    pub seq: u8,
    /// A second copy of a lead message (inferred, see [`LEAD_REPEATED`]).
    pub repeated: bool,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub command: Option<Command>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub status: Option<Status>,
}

/// What the lead orders, plus the lead's own state.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct Command {
    /// "off", "idle", "N1".."N8" or "dynamic"; None for an unknown code.
    pub throttle: Option<&'static str>,
    pub throttle_raw: u8,
    /// Mode of the lead itself (the remotes can pull while it brakes).
    pub lead_mode: Option<&'static str>,
    pub lead_mode_raw: u8,
    /// Automatic brake reduction; 0 = released.
    pub auto_brake_psi: f32,
    pub lead_dynamic_raw: u8,
    /// 0 released .. 0x3f full; bit 6 probably bail-off.
    pub independent_raw: u8,
}

#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct Status {
    pub throttle: Option<&'static str>,
    pub throttle_raw: u8,
    pub mode: Option<&'static str>,
    pub mode_raw: u8,
    pub equalizing_psi: f32,
    pub brake_pipe_psi: f32,
    pub brake_cylinder_psi: f32,
    pub main_reservoir_psi: u8,
    pub flow_raw: u8,
    pub tractive_raw: u8,
}

/// Bit 5 is set for a moment when the notch changes; it is not part of the value.
fn throttle(b: u8) -> Option<&'static str> {
    const NOTCH: [&str; 9] = ["idle", "N1", "N2", "N3", "N4", "N5", "N6", "N7", "N8"];
    match b & !0x20 {
        0x0a => Some("off"),
        t @ 0x8a..=0x92 => Some(NOTCH[(t - 0x8a) as usize]),
        0x80..=0x89 => Some("dynamic"),
        _ => None,
    }
}

fn mode(b: u8) -> Option<&'static str> {
    match b {
        0x13 => Some("power"),
        0x11 => Some("idle"),
        0x15 => Some("dynamic_setup"),
        0x1d => Some("dynamic"),
        _ => None,
    }
}

impl DpuFrame {
    /// Fields of a message; None if it fails [`valid`].
    pub fn parse(m: &[u8]) -> Option<Self> {
        if !valid(m) {
            return None;
        }
        let role = match m[3] {
            LEAD | LEAD_REPEATED => Role::Lead,
            REMOTE => Role::Remote,
            _ => Role::Other,
        };
        let psi = |b: u8| b as f32 / 2.0;
        let (mut command, mut status) = (None, None);
        let kind = match (role, m.len()) {
            (Role::Lead, 12) => Kind::Poll,
            (Role::Lead, n @ (20 | 23)) => {
                // the 23-byte form has three more bytes after the throttle
                let f = &m[n - 8..];
                command = Some(Command {
                    throttle: throttle(m[9]),
                    throttle_raw: m[9],
                    lead_mode: mode(f[0]),
                    lead_mode_raw: f[0],
                    lead_dynamic_raw: f[1],
                    auto_brake_psi: if f[3] == 0x80 { 0.0 } else { psi(f[3]) },
                    independent_raw: f[4],
                });
                Kind::Command
            }
            (Role::Remote, 24 | 28) => {
                status = Some(Status {
                    throttle: throttle(m[9]),
                    throttle_raw: m[9],
                    mode: mode(m[11]),
                    mode_raw: m[11],
                    equalizing_psi: psi(m[12]),
                    brake_pipe_psi: psi(m[13]),
                    brake_cylinder_psi: psi(m[14]),
                    main_reservoir_psi: m[15],
                    flow_raw: m[16],
                    tractive_raw: m[17],
                });
                Kind::Status
            }
            _ => Kind::Unknown,
        };
        Some(DpuFrame {
            role,
            kind,
            addr: format!("{:02x}{:02x}", m[4], m[5]),
            train_key: format!("{:02x}", m[6]),
            seq: m[7] & 0x1f,
            repeated: m[3] == LEAD_REPEATED,
            command,
            status,
        })
    }
}

/// Lower-case hex of a message.
pub fn hex(m: &[u8]) -> String {
    m.iter().map(|b| format!("{b:02x}")).collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn checksums() {
        // CRC-16/BUYPASS check value
        assert_eq!(crc16(b"123456789"), 0xfee8);
        let m = encode(&[0x43, 1, 2, 3, 4, 0x20]);
        assert!(valid(&m) && m.len() == 12);
        for i in 0..m.len() {
            let mut x = m.clone();
            x[i] ^= 4;
            assert!(!valid(&x), "byte {i}");
        }
        assert!(!valid(&m[..11]));
        assert!(!valid(&[]));
    }

    #[test]
    fn fields_of_each_length() {
        let p = |b: &[u8]| DpuFrame::parse(&encode(b)).unwrap();
        let f = p(&[0x43, 0xab, 0xcd, 0x12, 0x07, 0x20]);
        assert_eq!((f.role, f.kind, f.seq), (Role::Lead, Kind::Poll, 7));
        assert_eq!((f.addr.as_str(), f.train_key.as_str()), ("abcd", "12"));
        let short = [0x43, 1, 2, 3, 0x25, 0xa0, 0x8e, 0, 0, 0x1d, 80, 0, 24, 0x3f];
        let mut long = short.to_vec();
        long.splice(7..7, [10, 10, 10]);
        for b in [&short[..], &long] {
            let f = p(b);
            assert_eq!((f.kind, f.seq), (Kind::Command, 5));
            let c = f.command.unwrap();
            assert_eq!((c.throttle, c.lead_mode), (Some("N4"), Some("dynamic")));
            assert_eq!(
                (c.lead_dynamic_raw, c.auto_brake_psi, c.independent_raw),
                (80, 12.0, 0x3f)
            );
        }
        let mut st = vec![
            0xc4, 1, 2, 3, 0x25, 9, 0xaf, 0x14, 0x13, 180, 179, 1, 125, 2, 6,
        ];
        for pad in [3, 4] {
            st.resize(st.len() + pad, 0);
            let s = p(&st).status.unwrap();
            assert_eq!((s.throttle, s.mode), (Some("N5"), Some("power")));
            assert_eq!(
                (s.equalizing_psi, s.brake_pipe_psi, s.brake_cylinder_psi),
                (90.0, 89.5, 0.5)
            );
            assert_eq!(
                (s.main_reservoir_psi, s.flow_raw, s.tractive_raw),
                (125, 2, 6)
            );
        }
        // valid, but not a known role or length
        assert_eq!(p(&[0x55, 1, 2, 3, 4, 5]).role, Role::Other);
        assert_eq!(p(&[0x43, 1, 2, 3, 4, 5, 6]).kind, Kind::Unknown);
    }

    #[test]
    fn repeated_copy_of_a_lead_message() {
        let first = encode(&[0x43, 1, 2, 3, 0x25, 0xa0, 0x8e, 0, 0, 0x1d, 80, 0, 24, 0x3f]);
        // bit 3 of byte 3 set, LRC to match, CRC unchanged
        let mut copy = first.clone();
        copy[3] ^= 8;
        assert!(!valid(&copy), "LRC of the first message");
        *copy.last_mut().unwrap() ^= 8;
        let (a, b) = (
            DpuFrame::parse(&first).unwrap(),
            DpuFrame::parse(&copy).unwrap(),
        );
        assert!(!a.repeated && b.repeated);
        assert_eq!(
            b,
            DpuFrame {
                repeated: true,
                ..a
            }
        );
        // a CRC made over the changed byte is not what the copies have
        assert!(!valid(&encode(&copy[3..copy.len() - 3])));
        // only this bit of a lead message
        for (i, bit) in [(3, 4), (3, 0x10), (4, 8)] {
            let mut x = first.clone();
            x[i] ^= bit;
            *x.last_mut().unwrap() ^= bit;
            assert!(!valid(&x), "byte {i} bit {bit:#x}");
        }
        let mut remote = encode(&[0xc4, 1, 2, 3, 4, 5]);
        remote[3] ^= 8;
        *remote.last_mut().unwrap() ^= 8;
        assert!(!valid(&remote));
    }

    #[test]
    fn throttle_codes() {
        for (b, t) in [
            (0x8a, Some("idle")),
            (0x8b, Some("N1")),
            (0x92, Some("N8")),
            (0x80, Some("dynamic")),
            (0x0a, Some("off")),
            (0x93, None),
            (0x00, None),
        ] {
            assert_eq!(throttle(b), t, "{b:02x}");
        }
        assert_eq!(throttle(0xb0), Some("N6"));
    }
}
