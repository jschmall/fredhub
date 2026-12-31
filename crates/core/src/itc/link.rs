//! ITC link-layer messages: typed views of a packet's payload.
//!
//! Every field carries the confidence the protocol notes give it (`docs/technical/itc.md`):
//! confirmed (every message agrees or a document states it), probable (strong evidence),
//! inferred (our reading) or unknown. Bytes without a documented meaning stay raw, and the
//! whole payload is always kept, so nothing is lost by parsing.

use super::codes;
use serde::Serialize;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "lowercase")]
pub enum Confidence {
    Confirmed,
    Probable,
    Inferred,
    Unknown,
}

/// A value with its confidence.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct F<T> {
    pub v: T,
    pub c: Confidence,
}

fn conf<T>(v: T) -> F<T> {
    F {
        v,
        c: Confidence::Confirmed,
    }
}
fn prob<T>(v: T) -> F<T> {
    F {
        v,
        c: Confidence::Probable,
    }
}
fn unk<T>(v: T) -> F<T> {
    F {
        v,
        c: Confidence::Unknown,
    }
}

/// Lower-case hex of bytes.
pub fn hex(b: &[u8]) -> String {
    b.iter().map(|x| format!("{x:02x}")).collect()
}

fn hexs(b: &[u8]) -> F<String> {
    unk(hex(b))
}

fn u24(b: &[u8]) -> u32 {
    (b[0] as u32) << 16 | (b[1] as u32) << 8 | b[2] as u32
}

/// What a radio is. `Unknown` when neither its ID nor its place in the packet says so.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum RadioKind {
    Base,
    Locomotive,
    Wayside,
    Unknown,
}

/// The known ID prefixes (DETAILED §6): the first bytes, what the radio is, and the railroad as in
/// the locomotive and wayside addresses (none: the prefix does not say it).
const PREFIXES: [(&[u8], RadioKind, Option<&str>); 4] = [
    (&[0x48], RadioKind::Base, None),
    (&[0x49], RadioKind::Locomotive, Some("up")),
    (&[0x83], RadioKind::Locomotive, Some("amtk")),
    (&[0x4c, 0x21], RadioKind::Wayside, Some("up")),
];

/// What the prefix of a radio ID says: the kind of radio and its railroad.
pub fn by_prefix(id: u32) -> (RadioKind, Option<&'static str>) {
    let b = &id.to_be_bytes()[1..];
    PREFIXES
        .iter()
        .find(|(p, ..)| b.starts_with(p))
        .map_or((RadioKind::Unknown, None), |(_, k, rr)| (*k, *rr))
}

/// Radio IDs that hold the road number: railroad, first ID, last ID, and what to subtract from the
/// ID. Inferred from decoded addresses, not from a document. A few Amtrak radios do not follow
/// it, so an address always wins. UP has no such rule.
pub const ROAD_RANGES: [(&str, u32, u32, u32); 5] = [
    // the decimal digits 374, then the number without zeros in front: seen with 3 and 4 digits
    ("ns", 374_100, 374_999, 374_000),
    ("ns", 3_741_000, 3_749_999, 3_740_000),
    ("csxt", 2_700_001, 2_709_999, 2_700_000),
    ("bnsf", 0x190001, 0x190000 + 9_999, 0x190000),
    ("amtk", 8_600_001, 8_609_999, 8_600_000),
];

/// The railroad and road number that a radio ID suggests, by [`ROAD_RANGES`]. It is no proof: the
/// radio can also be no locomotive.
pub fn inferred_road(id: u32) -> Option<(&'static str, u32)> {
    ROAD_RANGES
        .iter()
        .find(|(_, first, last, _)| (*first..=*last).contains(&id))
        .map(|(rr, _, _, zero)| (*rr, id - zero))
}

pub fn radio_kind(id: u32) -> RadioKind {
    by_prefix(id).0
}

#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct Radio {
    /// 24-bit radio ID, as 6 hex digits.
    pub id: String,
    pub kind: RadioKind,
    /// The railroad, when the ID prefix is one that is known to be its own.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub railroad: Option<&'static str>,
    /// Byte offset in the payload.
    pub offset: usize,
}

fn radio(id: u32, offset: usize) -> Radio {
    let (kind, railroad) = by_prefix(id);
    Radio {
        id: format!("{id:06x}"),
        kind,
        railroad,
        offset,
    }
}

/// Radio IDs found by their documented prefixes (non-overlapping, left to right). The docs say
/// these link types name radios but give no field positions, so positions are only offsets.
pub fn scan_radios(p: &[u8]) -> Vec<Radio> {
    let mut out = Vec::new();
    let mut i = 0;
    while i + 3 <= p.len() {
        let id = u24(&p[i..]);
        if radio_kind(id) != RadioKind::Unknown {
            out.push(radio(id, i));
            i += 3;
        } else {
            i += 1;
        }
    }
    out
}

/// The byte right after the sender's ID that the radio search reads as an ID: payload byte 3 of
/// a CNTL (after the base ID at 0..3) and byte 6 of an ACK. It takes nearly every value of its 256
/// and comes with the two bytes after it, so `49 xx yy` / `83 xx yy` read as locomotives and
/// `48 xx yy` as a base, but no bound radio is ever there (real radios: CNTL 0 and 12 + 4k).
/// An ID found at this offset is not a radio.
pub fn is_sender_field(ty: u8, offset: usize) -> bool {
    matches!((ty, offset), (0x05, 3) | (0x03, 6))
}

/// A radio in the base position of its packet: a base, whatever its prefix.
fn base_radio(id: u32, offset: usize) -> Radio {
    Radio {
        kind: RadioKind::Base,
        railroad: None,
        ..radio(id, offset)
    }
}

/// The two radios of a QSTAT, ACK or ACQ by position: the remote that sends it, then its base
/// (QSTAT and ACK from byte 0, ACQ from byte 1). `None` for other types, a packet too short for
/// both, or a base ID in the sender's place (a misread packet).
pub fn remote_and_base(ty: u8, p: &[u8]) -> Option<[Radio; 2]> {
    let at = match ty {
        0x01 | 0x03 => 0,
        0x04 => 1,
        _ => return None,
    };
    if p.len() < at + 6 {
        return None;
    }
    let (remote, base) = (u24(&p[at..]), u24(&p[at + 3..]));
    let ok = remote != 0 && base != 0 && remote != base && radio_kind(remote) != RadioKind::Base;
    ok.then(|| [radio(remote, at), base_radio(base, at + 3)])
}

/// Radio IDs of a QSTAT, ACK, ACQ or CNTL: by position ([`remote_and_base`], [`slots`]) when the
/// packet has the known layout, else [`scan_radios`] without the sender field
/// ([`is_sender_field`]).
pub fn packet_radios(ty: u8, p: &[u8]) -> Vec<Radio> {
    if let Some(r) = remote_and_base(ty, p) {
        return r.into();
    }
    if let (0x05, Some(s)) = (ty, slots(p)) {
        let mut r = vec![base_radio(u24(p), 0)];
        for (i, g) in s.grants.v.iter().enumerate() {
            let id = u32::from_str_radix(&g.id, 16).unwrap_or(0);
            r.push(radio(id, SLOTS_AT + 4 * i));
        }
        return r;
    }
    let mut r = scan_radios(p);
    r.retain(|x| !is_sender_field(ty, x.offset));
    r
}

/// Channel number -> centre frequency: 217.5875 MHz + n x 25 kHz.
pub fn channel_hz(n: u32) -> u64 {
    217_587_500 + 25_000 * n as u64
}

#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct RadioIds {
    pub radios: F<Vec<Radio>>,
}

/// One entry of a CNTL: a remote and what the base gives it (slots, probably).
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct Grant {
    pub id: String,
    pub amount: u8,
}

/// The slot part of a CNTL.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct Slots {
    /// +1 per CNTL of the base, wraps at 256.
    pub seq: F<u8>,
    /// Sum of the amounts.
    pub total: F<u8>,
    pub grants: F<Vec<Grant>>,
    /// Bytes 4, 6-7 and 9-11, meaning unknown.
    pub unknown: F<String>,
}

/// CNTL: the base and the remotes it serves. `slots` only when the whole packet agrees with the
/// layout.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct Cntl {
    pub radios: F<Vec<Radio>>,
    #[serde(flatten)]
    pub slots: Option<Slots>,
}

/// Offset of the first entry of a CNTL.
const SLOTS_AT: usize = 12;

/// The slot part of a CNTL: base 3, sequence 1, unknown 1, total 1, unknown 2, `11` + entry
/// count (6 bits), unknown 3, then 4 bytes per entry (radio ID 3, amount 1). `None` unless the
/// count matches the length and the amounts add up to the total.
pub fn slots(p: &[u8]) -> Option<Slots> {
    if p.len() < SLOTS_AT || p[8] >> 6 != 3 || p.len() != SLOTS_AT + 4 * (p[8] & 0x3f) as usize {
        return None;
    }
    let grants: Vec<Grant> = p[SLOTS_AT..]
        .chunks_exact(4)
        .map(|e| Grant {
            id: format!("{:06x}", u24(e)),
            amount: e[3],
        })
        .collect();
    if grants.iter().map(|g| g.amount as u32).sum::<u32>() != p[5] as u32 {
        return None;
    }
    Some(Slots {
        seq: conf(p[3]),
        total: conf(p[5]),
        grants: prob(grants),
        unknown: hexs(&[p[4], p[6], p[7], p[9], p[10], p[11]]),
    })
}

#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct Beacon {
    pub base_id: F<String>,
    pub lat: F<f64>,
    pub lon: F<f64>,
    pub local_channel: F<u8>,
    pub rate: F<u8>,
    pub util: F<u8>,
    /// The byte before the channel list (0x30 = count 6 in the upper bits).
    pub list_byte: F<u8>,
    pub channels: F<Vec<u8>>,
    /// Bytes after the channel list: first a CRC-16/ARC of all bytes before it, low byte first
    /// (CONFIRMED), then 1 to 3 bytes with an unknown meaning.
    pub rest: F<String>,
}

#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct Time {
    pub radio: F<String>,
    /// UTC as ISO 8601 (from yy mm dd hh mm ss bytes).
    pub utc: F<String>,
    pub rest: F<String>,
}

/// Type 0x07, base timing (name PROBABLE: it matches the optional "base timing" packet of the
/// ITC patent, sent at the start of a 4 s superframe). Only length 10 (8-byte body) is parsed.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct BaseTiming {
    pub base_id: F<String>,
    /// +1 per 0x07 transmission, wraps at 256.
    pub seq: F<u8>,
    /// Byte 4, meaning unknown (always 0 so far).
    pub b4: F<String>,
    /// Byte 5: offset to the base's slot cycle, in units of about 4 ms (DSU).
    pub offset_dsu: F<u8>,
    /// `offset_dsu` x 4 ms.
    pub offset_ms: F<u32>,
    /// Byte 6: the base's local channel (matches its beacon).
    pub local_channel: F<u8>,
    /// Byte 7, meaning unknown (always 0 so far).
    pub b7: F<String>,
}

/// One device in a wayside status array.
#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(tag = "device", rename_all = "lowercase")]
pub enum Device {
    /// 2 bits, received order: 01 normal, 10 reverse, 00 in transit, 11 error.
    Switch { bits: u8, state: F<&'static str> },
    /// 5 bits; the name of the code comes from the railroad's table (`unknown` without one).
    Signal { code: u8, reading: F<String> },
}

#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct Wayside {
    /// WIU address, 12 decimal digits 7 RRR LLL GGG SS.
    pub address: F<String>,
    pub railroad: F<u16>,
    pub line: F<u16>,
    pub group: F<u16>,
    pub ss: F<u8>,
    pub ttl: F<bool>,
    pub vital_type: F<u8>,
    pub version: F<u8>,
    pub time_mod16: F<u8>,
    pub sequence: F<u8>,
    /// Device status bytes as received.
    pub status: F<String>,
    /// Status read with the layout implied by its length (2 bytes: 2 signals; 3 bytes:
    /// 1 switch + 3 signals; probable) when the status fits it, else with a layout detected from
    /// this status alone (inferred). The hub reads it again with each wayside's own layout.
    pub devices: F<Vec<Device>>,
}

#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(tag = "form", rename_all = "snake_case")]
pub enum UnicastForm {
    /// `$HS,` handshake: `03 | radio ID 3 | 03 | len | address`.
    Handshake {
        radio: F<String>,
        address: F<String>,
        truncated: bool,
    },
    /// `18 00 00 xx xx xx xx`, destination address NUL, source address NUL, then EMP.
    Addressed {
        prefix: F<String>,
        dst: F<String>,
        src: F<String>,
        truncated: bool,
        emp: Option<Emp>,
    },
    Other,
}

#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct Emp {
    pub version: F<u8>,
    pub message_type: F<u16>,
    pub message_version: F<u8>,
    pub flags: F<u8>,
    pub data_len: F<u32>,
    pub number: F<u32>,
    pub time_unix: F<u32>,
    /// Bytes after the header that this packet holds (body and possibly HMAC).
    pub rest: F<String>,
}

#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct Network {
    pub src: F<String>,
    pub dst: F<String>,
    pub seq: F<u16>,
    pub unknown: F<String>,
    pub len: F<u16>,
    pub form: UnicastForm,
}

/// An ITC address found in the payload text.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct Address {
    pub text: String,
    pub offset: usize,
    /// Runs to the end of the packet: may be cut short.
    pub truncated: bool,
}

/// A locomotive named by an `l.<rr>.<rr>+<number>` address, credited to its radio ([`loco_end`]).
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct Loco {
    pub radio: String,
    pub railroad: String,
    pub number: String,
    /// Address without the onboard application (`l.up.up+1234`).
    pub address: String,
}

#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct Unicast {
    pub src: F<String>,
    pub dst: F<String>,
    /// Serial number of the message these segments belong to.
    pub seq: F<u8>,
    /// Same byte as `segment` (name from before its meaning was known).
    pub frag: F<u8>,
    /// `priority` and `segments` as one byte (name from before its meaning was known).
    pub len: F<u8>,
    /// Position in the message of this packet's first 12-byte segment.
    pub segment: F<u8>,
    pub priority: F<u8>,
    /// Number of 12-byte segments in this packet.
    pub segments: F<u8>,
    /// Network header and form; first packets (frag 0) only.
    pub network: Option<Network>,
    pub addresses: F<Vec<Address>>,
    pub loco: Option<F<Loco>>,
}

#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum Message {
    Qstat(RadioIds),
    Beacon(Beacon),
    Ack(RadioIds),
    Acq(RadioIds),
    Cntl(Cntl),
    Time(Time),
    Wayside(Wayside),
    Unicast(Box<Unicast>),
    BaseTiming(BaseTiming),
    /// Every other type, and payloads too short or not in the documented form.
    Raw,
}

pub fn type_name(ty: u8) -> &'static str {
    match ty {
        0x01 => "qstat",
        0x02 => "beacon",
        0x03 => "ack",
        0x04 => "acq",
        0x05 => "cntl",
        0x06 => "time",
        BASE_TIMING => "base_timing",
        WAYSIDE_33 | WAYSIDE_34 => "wayside",
        0x70 => "unicast",
        _ => "raw",
    }
}

/// Base timing (see [`BaseTiming`]).
pub const BASE_TIMING: u8 = 0x07;

/// Wayside status. 0x33 and 0x34 are the only wayside link types seen, with the same body (types
/// 0x30-0x32 and 0x35-0x38 in older notes were misread headers of these two). The type does not
/// give the rate: 0x34 comes at half rate too on some lines. Read the rate from the packet.
pub const WAYSIDE_33: u8 = 0x33;
/// Wayside status, see [`WAYSIDE_33`].
pub const WAYSIDE_34: u8 = 0x34;

/// Parse a link payload (CRC and, for types other than 0x01-0x05 and 0x70, the 4-byte tail
/// already removed, as [`super::ItcPacket::payload`] gives it).
pub fn parse(ty: u8, p: &[u8]) -> Message {
    let ids = |c: Confidence| RadioIds {
        radios: F {
            v: packet_radios(ty, p),
            c,
        },
    };
    match ty {
        0x01 => Message::Qstat(ids(Confidence::Confirmed)),
        0x02 => beacon(p).map_or(Message::Raw, Message::Beacon),
        0x03 => Message::Ack(ids(Confidence::Probable)),
        0x04 => Message::Acq(ids(Confidence::Probable)),
        0x05 => Message::Cntl(Cntl {
            radios: ids(Confidence::Confirmed).radios,
            slots: slots(p),
        }),
        0x06 => time(p).map_or(Message::Raw, Message::Time),
        BASE_TIMING => base_timing(p).map_or(Message::Raw, Message::BaseTiming),
        WAYSIDE_33 | WAYSIDE_34 => wayside(p).map_or(Message::Raw, Message::Wayside),
        0x70 => unicast(p).map_or(Message::Raw, |u| Message::Unicast(Box::new(u))),
        _ => Message::Raw,
    }
}

/// First byte of a beacon. CONFIRMED: both have the same layout, and the checksum of the beacon
/// covers this byte. UNKNOWN: what 0x8a means (docs/technical/itc.md).
pub const BEACON_TAGS: [u8; 2] = [0x88, 0x8a];

fn beacon(p: &[u8]) -> Option<Beacon> {
    if p.len() < 16 || !BEACON_TAGS.contains(&p[0]) {
        return None; // type 0x02 packets with other first bytes exist; their layout is unknown
    }
    let i32be = |b: &[u8]| i32::from_be_bytes([b[0], b[1], b[2], b[3]]) as f64 / 600_000.0;
    let n = (p[15] >> 3) as usize;
    let list_end = (16 + n).min(p.len());
    Some(Beacon {
        base_id: conf(format!("{:06x}", u24(&p[1..]))),
        lat: conf(i32be(&p[4..])),
        lon: conf(i32be(&p[8..])),
        local_channel: conf(p[12]),
        rate: conf(p[13]),
        util: prob(p[14]),
        list_byte: prob(p[15]),
        channels: conf(p[16..list_end].to_vec()),
        rest: hexs(&p[list_end..]),
    })
}

/// Parse the 8-byte body of the short form. Other lengths, including the longer form, stay raw.
fn base_timing(p: &[u8]) -> Option<BaseTiming> {
    if p.len() != 8 {
        return None;
    }
    Some(BaseTiming {
        base_id: conf(format!("{:06x}", u24(p))),
        seq: conf(p[3]),
        b4: hexs(&p[4..5]),
        offset_dsu: prob(p[5]),
        offset_ms: prob(p[5] as u32 * 4),
        local_channel: prob(p[6]),
        b7: hexs(&p[7..8]),
    })
}

fn time(p: &[u8]) -> Option<Time> {
    if p.len() < 9 {
        return None;
    }
    let t = &p[3..9];
    if t[1] == 0 || t[1] > 12 || t[2] == 0 || t[2] > 31 || t[3] > 23 || t[4] > 59 || t[5] > 60 {
        return None;
    }
    Some(Time {
        radio: prob(format!("{:06x}", u24(p))),
        utc: prob(format!(
            "{:04}-{:02}-{:02}T{:02}:{:02}:{:02}Z",
            2000 + t[0] as u32,
            t[1],
            t[2],
            t[3],
            t[4],
            t[5]
        )),
        rest: hexs(&p[9..]),
    })
}

/// A wayside's device layout: how many switches (2 bits each, first) and signals (5 bits each).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
pub struct Layout {
    pub switches: usize,
    pub signals: usize,
}

impl Layout {
    pub const fn new(switches: usize, signals: usize) -> Self {
        Layout { switches, signals }
    }
    pub fn bits(self) -> usize {
        self.switches * 2 + self.signals * 5
    }

    /// Whether a status fits: its length is the layout's bits rounded up to bytes, the unused
    /// bits after the last device are zero, and no switch reads `11` (error).
    pub fn fits(self, status: &[u8]) -> bool {
        let n = status.len() * 8;
        let k = self.bits();
        if self.signals == 0 || k > n || n - k >= 8 {
            return false;
        }
        let bit = |i: usize| status[i / 8] >> (7 - i % 8) & 1;
        (k..n).all(|i| bit(i) == 0) && (0..self.switches).all(|s| bit(2 * s) & bit(2 * s + 1) == 0)
    }
}

/// The layout implied by the status length on the line where it was confirmed: 2 bytes =
/// 2 signals, 3 bytes = 1 switch + 3 signals. Other sites differ (group 055 there sends
/// 2 switches + 4 signals in 3 bytes).
pub fn default_layout(status_len: usize) -> Option<Layout> {
    match status_len {
        2 => Some(Layout::new(0, 2)),
        3 => Some(Layout::new(1, 3)),
        _ => None,
    }
}

/// Find a layout that fits every status of one wayside (all of one length): up to 4 switches
/// and 8 signals, unused bits zero, no switch in error. Among those that fit, the one whose
/// signal codes are most often named in the railroad's table wins (a trailing signal that is
/// always 0 is spare bits, and codes outside the table are rare); on a tie, the default layout
/// for the length, then the fewer devices. `None` when nothing fits or the statuses differ in
/// length.
pub fn detect_layout(railroad: u16, statuses: &[&[u8]]) -> Option<Layout> {
    let len = statuses.first()?.len();
    if len == 0 || statuses.iter().any(|s| s.len() != len) {
        return None;
    }
    let table = codes::table(railroad);
    let named = |c: u8| table.is_some_and(|t| t.aspect(c).is_some());
    let mut best: Option<(f64, bool, usize, Layout)> = None;
    for sw in 0..=4 {
        for sig in 1..=8 {
            let l = Layout::new(sw, sig);
            if !statuses.iter().all(|s| l.fits(s)) {
                continue;
            }
            let (mut hit, mut all) = (0usize, 0usize);
            for s in statuses {
                for g in 0..sig {
                    all += 1;
                    hit += named(signal_code(s, sw * 2 + 5 * g)) as usize;
                }
            }
            let score = hit as f64 / all as f64;
            let key = (
                score,
                default_layout(len) == Some(l),
                usize::MAX - sw - sig,
                l,
            );
            let better = match &best {
                None => true,
                Some(b) => (key.0, key.1, key.2) > (b.0, b.1, b.2),
            };
            if better {
                best = Some(key);
            }
        }
    }
    best.map(|b| b.3)
}

fn signal_code(status: &[u8], start: usize) -> u8 {
    let bit = |i: usize| status[i / 8] >> (7 - i % 8) & 1;
    (0..5).fold(0u8, |v, j| v | bit(start + j) << j)
}

/// Read device status: an MSB-first bit stream; each field is read lowest bit first.
/// Switches (2 bits) come first, then signals (5 bits). Signal names come from the railroad's
/// code table ([`codes`]); a code without a name reads `unknown` with confidence unknown.
pub fn decode_status(status: &[u8], layout: Layout, railroad: u16) -> Option<Vec<Device>> {
    if layout.bits() > status.len() * 8 {
        return None;
    }
    let bit = |i: usize| status[i / 8] >> (7 - i % 8) & 1;
    let mut out = Vec::new();
    for s in 0..layout.switches {
        // the received pair, first bit first (01 = normal)
        let bits = bit(2 * s) << 1 | bit(2 * s + 1);
        let state = match bits {
            0b01 => "normal",
            0b10 => "reverse",
            0b00 => "in_transit",
            _ => "error",
        };
        out.push(Device::Switch {
            bits,
            state: conf(state),
        });
    }
    for g in 0..layout.signals {
        let code = signal_code(status, layout.switches * 2 + 5 * g);
        out.push(Device::Signal {
            code,
            reading: signal_reading(railroad, code),
        });
    }
    Some(out)
}

/// The name of a signal code from the railroad's table, with its status as the confidence;
/// `unknown` (confidence unknown) for a code or railroad without a name.
pub fn signal_reading(railroad: u16, code: u8) -> F<String> {
    match codes::table(railroad).and_then(|t| t.aspect(code)) {
        Some((a, st)) => F {
            v: a.to_string(),
            c: match st {
                codes::Status::Confirmed => Confidence::Confirmed,
                codes::Status::Inferred => Confidence::Inferred,
                codes::Status::Unknown => Confidence::Unknown,
            },
        },
        None => unk("unknown".to_string()),
    }
}

fn wayside(p: &[u8]) -> Option<Wayside> {
    if p.len() < 9 {
        return None;
    }
    let a = (0..5).fold(0u64, |v, i| v << 8 | p[i] as u64);
    let digits = format!("{a:012}");
    if digits.len() != 12 || !digits.starts_with('7') {
        return None;
    }
    let num = |r: std::ops::Range<usize>| digits[r].parse::<u16>().unwrap_or(0);
    let w = u16::from_be_bytes([p[5], p[6]]);
    let status = &p[8..];
    let railroad = num(1..4);
    // the length's default layout if this status fits it, else one that fits this status alone
    let layout = default_layout(status.len())
        .filter(|l| l.fits(status))
        .map(|l| (l, Confidence::Probable))
        .or_else(|| detect_layout(railroad, &[status]).map(|l| (l, Confidence::Inferred)));
    let devices = layout
        .and_then(|(l, _)| decode_status(status, l, railroad))
        .unwrap_or_default();
    Some(Wayside {
        address: conf(digits.clone()),
        railroad: conf(railroad),
        line: conf(num(4..7)),
        group: conf(num(7..10)),
        ss: conf(num(10..12) as u8),
        ttl: conf(w >> 15 & 1 == 1),
        vital_type: conf((w >> 9 & 0x3f) as u8),
        version: conf((w >> 4 & 0x1f) as u8),
        time_mod16: conf((w & 0xf) as u8),
        sequence: conf(p[7]),
        status: conf(hex(status)),
        devices: F {
            v: devices,
            c: layout.map_or(Confidence::Unknown, |(_, c)| c),
        },
    })
}

fn is_addr_char(b: u8) -> bool {
    b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'.' || b == b'+' || b == b'_' || b == b'-'
}

/// ITC addresses in a payload: printable runs that start `l.`, `w.`, `b.` or `c.`.
pub fn scan_addresses(p: &[u8]) -> Vec<Address> {
    let mut out = Vec::new();
    let mut i = 0;
    while i + 2 < p.len() {
        if matches!(p[i], b'l' | b'w' | b'b' | b'c')
            && p[i + 1] == b'.'
            && (i == 0 || !is_addr_char(p[i - 1]))
        {
            let end = p[i..]
                .iter()
                .position(|&b| !is_addr_char(b))
                .map_or(p.len(), |n| i + n);
            if end - i >= 4 {
                out.push(Address {
                    text: String::from_utf8_lossy(&p[i..end]).into_owned(),
                    offset: i,
                    truncated: end == p.len(),
                });
                i = end;
                continue;
            }
        }
        i += 1;
    }
    out
}

/// `l.<rr>.<rr>+<number>[.<app>]` -> (railroad, number, address without app).
pub fn loco_address(text: &str) -> Option<(String, String, String)> {
    let rest = text.strip_prefix("l.")?;
    let (rr, tail) = rest.split_once('.')?;
    let (rr2, num_app) = tail.split_once('+')?;
    let number: String = num_app.chars().take_while(|c| c.is_ascii_digit()).collect();
    if rr.is_empty() || rr != rr2 || number.is_empty() {
        return None;
    }
    Some((
        rr.to_string(),
        number.clone(),
        format!("l.{rr}.{rr}+{number}"),
    ))
}

fn cstr(p: &[u8]) -> (String, usize, bool) {
    match p.iter().position(|&b| b == 0) {
        Some(n) => (String::from_utf8_lossy(&p[..n]).into_owned(), n + 1, false),
        None => (String::from_utf8_lossy(p).into_owned(), p.len(), true),
    }
}

fn emp(p: &[u8]) -> Option<Emp> {
    if p.len() < 17 || p[0] != 0x04 {
        return None;
    }
    let u32be = |b: &[u8]| u32::from_be_bytes([b[0], b[1], b[2], b[3]]);
    Some(Emp {
        version: conf(p[0]),
        message_type: conf(u16::from_be_bytes([p[1], p[2]])),
        message_version: conf(p[3]),
        flags: conf(p[4]),
        data_len: conf(u24(&p[5..])),
        number: conf(u32be(&p[8..])),
        time_unix: conf(u32be(&p[12..])),
        rest: hexs(&p[16..]),
    })
}

fn network(p: &[u8]) -> Option<Network> {
    if p.len() < 12 {
        return None;
    }
    let body = &p[12..];
    let form = if body.starts_with(b"$HS,") && body.len() >= 10 {
        let n = body[9] as usize;
        let a = &body[10..(10 + n).min(body.len())];
        UnicastForm::Handshake {
            radio: prob(format!("{:06x}", u24(&body[5..]))),
            address: conf(String::from_utf8_lossy(a).into_owned()),
            truncated: 10 + n > body.len(),
        }
    } else if body.len() >= 7 && body[..3] == [0x18, 0, 0] {
        let (dst, n1, t1) = cstr(&body[7..]);
        let (src, n2, t2) = if t1 {
            (String::new(), 0, true)
        } else {
            cstr(&body[7 + n1..])
        };
        let after = 7 + n1 + n2;
        UnicastForm::Addressed {
            prefix: hexs(&body[..7]),
            dst: conf(dst),
            src: conf(src),
            truncated: t1 || t2,
            emp: if t1 || t2 { None } else { emp(&body[after..]) },
        }
    } else {
        UnicastForm::Other
    };
    Some(Network {
        src: prob(format!("{:06x}", u24(p))),
        dst: prob(format!("{:06x}", u24(&p[3..]))),
        seq: prob(u16::from_be_bytes([p[6], p[7]])),
        unknown: hexs(&p[8..10]),
        len: prob(u16::from_be_bytes([p[10], p[11]])),
        form,
    })
}

/// Which end of a unicast is a locomotive: the radio a handshake gives for itself, else the end
/// whose own address is a locomotive's, else the end that is not a base by its prefix. `None`
/// when that is not clear.
fn loco_end(src: u32, dst: u32, net: Option<&Network>) -> Option<u32> {
    match net.map(|n| &n.form) {
        Some(UnicastForm::Handshake { radio, .. }) => {
            let r = u32::from_str_radix(&radio.v, 16).ok()?;
            return (r == src || r == dst).then_some(r);
        }
        Some(UnicastForm::Addressed {
            dst: to,
            src: from,
            truncated,
            ..
        }) => {
            let is_loco = |a: &str| loco_address(a).is_some();
            // a source address that is cut short can be a locomotive's too
            let cut = *truncated && (from.v.is_empty() || from.v.starts_with('l'));
            if is_loco(&to.v) != is_loco(&from.v) && !cut {
                return Some(if is_loco(&from.v) { src } else { dst });
            }
        }
        _ => {}
    }
    match [src, dst].map(|r| radio_kind(r) == RadioKind::Base) {
        [true, false] => Some(dst),
        [false, true] => Some(src),
        _ => None,
    }
}

/// The locomotive a unicast names, with its radio. A message can name two locomotives, one at
/// each end: the number is then the one of the end that [`loco_end`] gives.
fn unicast_loco(
    src: u32,
    dst: u32,
    net: Option<&Network>,
    addresses: &[Address],
) -> Option<F<Loco>> {
    let end = loco_end(src, dst, net)?;
    let own = match net.map(|n| &n.form) {
        Some(UnicastForm::Addressed {
            dst: to, src: from, ..
        }) => Some(if end == src { &from.v } else { &to.v }),
        _ => None,
    };
    let (railroad, number, address) = addresses
        .iter()
        .filter(|a| !a.truncated && own.is_none_or(|o| *o == a.text))
        .find_map(|a| loco_address(&a.text))?;
    Some(prob(Loco {
        radio: format!("{end:06x}"),
        railroad,
        number,
        address,
    }))
}

fn unicast(p: &[u8]) -> Option<Unicast> {
    if p.len() < 9 {
        return None;
    }
    let (src, dst) = (u24(p), u24(&p[3..]));
    let network = if p[7] == 0 { network(&p[9..]) } else { None };
    let addresses = scan_addresses(p);
    let loco = unicast_loco(src, dst, network.as_ref(), &addresses);
    Some(Unicast {
        src: prob(format!("{src:06x}")),
        dst: prob(format!("{dst:06x}")),
        seq: prob(p[6]),
        frag: prob(p[7]),
        len: prob(p[8]),
        segment: prob(p[7]),
        priority: prob(p[8] >> 4),
        segments: prob(p[8] & 0xf),
        network,
        addresses: conf(addresses),
        loco,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn unhex(s: &str) -> Vec<u8> {
        (0..s.len())
            .step_by(2)
            .map(|i| u8::from_str_radix(&s[i..i + 2], 16).unwrap())
            .collect()
    }

    #[test]
    fn road_numbers_from_radio_ids() {
        for (id, want) in [
            (374_999, Some(("ns", 999))),
            (3_749_999, Some(("ns", 9999))),
            (2_700_042, Some(("csxt", 42))),
            (0x190000 + 1234, Some(("bnsf", 1234))),
            (8_600_123, Some(("amtk", 123))),
            // no number, a zero in front (NS), one past the end, and UP
            (2_700_000, None),
            (374_099, None),
            (3_740_999, None),
            (0x190000 + 10_000, None),
            (8_610_000, None),
            (0x49f0aa, None),
        ] {
            assert_eq!(inferred_road(id), want, "{id}");
        }
    }

    #[test]
    fn beacon_fields() {
        // made-up base and position, documented layout
        let mut p = vec![0x88, 0x48, 0x01, 0x23];
        p.extend(24_000_000i32.to_be_bytes()); // 40.0
        p.extend((-72_000_000i32).to_be_bytes()); // -120.0
        p.extend([0x66, 0x01, 0x05, 0x30, 1, 2, 3, 4, 5, 6, 0xaa, 0xbb, 0x28]);
        let Message::Beacon(b) = parse(2, &p) else {
            panic!()
        };
        assert_eq!(b.base_id.v, "480123");
        assert_eq!((b.lat.v, b.lon.v), (40.0, -120.0));
        assert_eq!(b.local_channel.v, 0x66);
        assert_eq!(b.channels.v, vec![1, 2, 3, 4, 5, 6]);
        assert_eq!(b.rest.v, "aabb28");
        assert_eq!(channel_hz(102), 220_137_500);
        assert_eq!(parse(2, &unhex("4901004800010000")), Message::Raw);
    }

    /// A made-up beacon with its own checksum after the channel list.
    fn beacon_with_tag(tag: u8) -> Vec<u8> {
        let mut p = vec![tag, 0x48, 0x01, 0x23];
        p.extend(24_000_000i32.to_be_bytes()); // 40.0
        p.extend((-72_000_000i32).to_be_bytes()); // -120.0
        p.extend([0x66, 0x01, 0x05, 0x30, 1, 2, 3, 4, 5, 6]);
        let crc = crate::itc::crc::crc16_arc(&p);
        p.extend(crc.to_le_bytes());
        p.push(0x28);
        p
    }

    #[test]
    fn beacon_with_tag_8a_has_the_same_layout() {
        let Message::Beacon(a) = parse(2, &beacon_with_tag(0x88)) else {
            panic!("88 is not read")
        };
        let Message::Beacon(b) = parse(2, &beacon_with_tag(0x8a)) else {
            panic!("8a is not read")
        };
        // only the checksum, which covers the tag, differs
        assert_ne!(a.rest, b.rest);
        assert_eq!(
            Beacon {
                rest: a.rest.clone(),
                ..b
            },
            a
        );
        // other tags are not known to have this layout
        for tag in [0x00, 0x48, 0x80, 0x89, 0x8b, 0x98] {
            assert_eq!(parse(2, &beacon_with_tag(tag)), Message::Raw, "{tag:02x}");
        }
    }

    #[test]
    fn wayside_fields_and_status() {
        // made-up address 7 802 999 100 03, TTL 1, vital type 1, version 0, time 7, seq 0x4f
        let a: u64 = 780_299_910_003;
        let mut p = a.to_be_bytes()[3..].to_vec();
        p.extend([0x82, 0x07, 0x4f, 0x7d, 0xef, 0x00]);
        let Message::Wayside(w) = parse(0x33, &p) else {
            panic!()
        };
        assert_eq!(w.address.v, "780299910003");
        assert_eq!(
            (w.railroad.v, w.line.v, w.group.v, w.ss.v),
            (802, 999, 100, 3)
        );
        assert!(w.ttl.v);
        assert_eq!((w.vital_type.v, w.version.v, w.time_mod16.v), (1, 0, 7));
        assert_eq!(w.sequence.v, 0x4f);
        let codes: Vec<u8> = w
            .devices
            .v
            .iter()
            .filter_map(|d| match d {
                Device::Signal { code, .. } => Some(*code),
                _ => None,
            })
            .collect();
        assert_eq!(codes, vec![15, 15, 15]);
        assert!(matches!(&w.devices.v[0], Device::Switch { state, .. } if state.v == "normal"));
        // dark: 5e f7 80 -> 30, 30, 30
        let d = decode_status(&unhex("5ef780"), Layout::new(1, 3), 802).unwrap();
        assert!(d[1..]
            .iter()
            .all(|x| matches!(x, Device::Signal { code: 30, .. })));
        // 2 bytes: 73 80 -> 14, 14
        let d = decode_status(&unhex("7380"), Layout::new(0, 2), 802).unwrap();
        assert!(d
            .iter()
            .all(|x| matches!(x, Device::Signal { code: 14, .. })));
    }

    #[test]
    fn only_0x33_and_0x34_are_wayside_types() {
        let a: u64 = 780_299_910_003;
        let mut p = a.to_be_bytes()[3..].to_vec();
        p.extend([0x82, 0x07, 0x4f, 0x7d, 0xef, 0x00]);
        assert!(matches!(parse(0x33, &p), Message::Wayside(_)));
        assert!(matches!(parse(0x34, &p), Message::Wayside(_)));
        for t in [0x30, 0x31, 0x32, 0x35, 0x36, 0x37, 0x38] {
            assert_eq!(parse(t, &p), Message::Raw, "type {t:#x}");
            assert_eq!(type_name(t), "raw");
        }
    }

    #[test]
    fn layouts_fit_and_are_detected() {
        let s = |h: &str| unhex(h);
        // 1 switch + 3 signals: 17 bits, the last 7 must be zero
        assert!(Layout::new(1, 3).fits(&s("5ef780")));
        // 2 switches + 4 signals in 3 bytes: does not fit the 3-byte default
        assert!(!Layout::new(1, 3).fits(&s("5f7bde")));
        assert!(Layout::new(2, 4).fits(&s("5f7bde")));
        assert_eq!(detect_layout(802, &[&s("5f7bde")]), Some(Layout::new(2, 4)));
        // the default wins over a spare trailing signal (1+4 also fits 5ef780)
        assert_eq!(detect_layout(802, &[&s("5ef780")]), Some(Layout::new(1, 3)));
        assert_eq!(
            detect_layout(802, &[&s("7600"), &s("1080")]),
            Some(Layout::new(0, 2))
        );
        // 4 bytes: 3 switches + 5 signals all at stop beats 6 signals with unnamed codes
        assert_eq!(
            detect_layout(802, &[&s("57def7bc")]),
            Some(Layout::new(3, 5))
        );
        // a switch in error does not fit
        assert!(!Layout::new(1, 3).fits(&s("fef780")));
        assert_eq!(detect_layout(802, &[&s("7600"), &s("5ef780")]), None);
        // the parser reads a 3-byte status that does not fit 1+3 with the detected layout
        let a: u64 = 780_299_905_503;
        let mut p = a.to_be_bytes()[3..].to_vec();
        p.extend([0x82, 0x07, 0x4f, 0x5f, 0x7b, 0xde]);
        let Message::Wayside(w) = parse(0x34, &p) else {
            panic!()
        };
        assert_eq!(w.devices.v.len(), 6);
        assert_eq!(w.devices.c, Confidence::Inferred);
    }

    #[test]
    fn base_timing_len_10_only() {
        // made-up base ID; layout from the stored packets of one base
        let p = [0x48, 0x0f, 0xf1, 0xb7, 0x00, 0x07, 0x71, 0x00];
        let Message::BaseTiming(b) = parse(BASE_TIMING, &p) else {
            panic!("not parsed")
        };
        assert_eq!(b.base_id.v, "480ff1");
        assert_eq!((b.seq.v, b.offset_dsu.v, b.offset_ms.v), (0xb7, 7, 28));
        assert_eq!(
            (b.local_channel.v, b.local_channel.c),
            (113, Confidence::Probable)
        );
        assert_eq!((b.b4.v.as_str(), b.b4.c), ("00", Confidence::Unknown));
        assert_eq!(b.b7.v, "00");
        assert_eq!(type_name(BASE_TIMING), "base_timing");
        // only the short form is parsed
        assert_eq!(parse(BASE_TIMING, &p[..4]), Message::Raw);
        assert_eq!(parse(BASE_TIMING, &[0; 12]), Message::Raw);
        assert_eq!(crate::itc::frame::payload_len(BASE_TIMING, 10), 8);
        assert_eq!(crate::itc::frame::payload_len(BASE_TIMING, 14), 8);
        assert_eq!(crate::itc::frame::payload_len(0x08, 10), 4);
    }

    #[test]
    fn unknown_codes_have_no_name() {
        assert_eq!(signal_reading(802, 15).v, "stop");
        assert_eq!(signal_reading(802, 15).c, Confidence::Inferred);
        for (rr, code) in [(802, 1), (802, 0), (802, 31), (999, 15)] {
            let r = signal_reading(rr, code);
            assert_eq!(
                (r.v.as_str(), r.c),
                ("unknown", Confidence::Unknown),
                "{rr} {code}"
            );
        }
    }

    #[test]
    fn time_fields() {
        let Message::Time(t) = parse(6, &unhex("4800011a0c0a102d2e")) else {
            panic!()
        };
        assert_eq!(t.utc.v, "2026-12-10T16:45:46Z");
        assert_eq!(t.radio.v, "480001");
    }

    fn unicast_packet(src: u32, dst: u32, body: &[u8]) -> Vec<u8> {
        let mut p = Vec::new();
        p.extend(&src.to_be_bytes()[1..]);
        p.extend(&dst.to_be_bytes()[1..]);
        p.extend([0x10, 0x00, body.len() as u8 + 12]);
        p.extend(&src.to_be_bytes()[1..]);
        p.extend(&dst.to_be_bytes()[1..]);
        p.extend([0x00, 0x10, 0xaa, 0xbb, 0x00, body.len() as u8]);
        p.extend(body);
        p
    }

    #[test]
    fn unicast_handshake() {
        let mut hs = b"$HS,".to_vec();
        hs.extend([0x03, 0x49, 0x00, 0x01, 0x03, 12]);
        hs.extend(b"l.xx.xx+1234");
        hs.extend([3, 3, 0, 0]);
        let p = unicast_packet(0x490001, 0x480002, &hs);
        let Message::Unicast(u) = parse(0x70, &p) else {
            panic!()
        };
        let n = u.network.unwrap();
        match n.form {
            UnicastForm::Handshake {
                address, truncated, ..
            } => {
                assert_eq!(address.v, "l.xx.xx+1234");
                assert!(!truncated);
            }
            f => panic!("{f:?}"),
        }
        let l = u.loco.unwrap().v;
        assert_eq!(
            (l.radio.as_str(), l.railroad.as_str(), l.number.as_str()),
            ("490001", "xx", "1234")
        );
    }

    #[test]
    fn unicast_addressed_with_emp() {
        let mut b = vec![0x18, 0, 0, 1, 2, 3, 0xc0];
        b.extend(b"l.xx.xx+55.mdm\0b.xx.mdm1\0");
        b.extend([0x04, 0x04, 0x62, 0x02, 0x11, 0, 0, 0x0b]);
        b.extend([0, 0, 0, 7, 0x60, 0, 0, 0, 0xde, 0xad]);
        let p = unicast_packet(0x480002, 0x833001, &b);
        let Message::Unicast(u) = parse(0x70, &p) else {
            panic!()
        };
        let UnicastForm::Addressed { dst, src, emp, .. } = u.network.unwrap().form else {
            panic!()
        };
        assert_eq!(
            (dst.v.as_str(), src.v.as_str()),
            ("l.xx.xx+55.mdm", "b.xx.mdm1")
        );
        let e = emp.unwrap();
        assert_eq!(e.message_type.v, 1122);
        assert_eq!((e.flags.v, e.data_len.v, e.number.v), (0x11, 11, 7));
        assert_eq!(u.loco.unwrap().v.address, "l.xx.xx+55");
        assert_eq!(u.addresses.v.len(), 2);
    }

    #[test]
    fn radio_scan_and_truncated_address() {
        let r = scan_radios(&unhex("07490a0b4800120000"));
        let ids: Vec<_> = r.iter().map(|x| (x.id.as_str(), x.offset)).collect();
        assert_eq!(ids, vec![("490a0b", 1), ("480012", 4)]);
        let a = scan_addresses(b"\x00\x01b.up.ctc");
        assert!(a[0].truncated);
    }

    #[test]
    fn sender_field_is_not_a_radio() {
        // made-up CNTL: base 48aa01, sender field 49 00 2a, a locomotive at 12, a wayside radio at 16
        let p = unhex(concat!(
            "48aa01",
            "49002a",
            "000000000000",
            "49f0aa00",
            "4c21b0"
        ));
        let ids = |ty| -> Vec<(String, usize)> {
            match parse(ty, &p) {
                Message::Cntl(Cntl { radios, .. })
                | Message::Ack(RadioIds { radios })
                | Message::Qstat(RadioIds { radios }) => {
                    radios.v.into_iter().map(|x| (x.id, x.offset)).collect()
                }
                _ => panic!(),
            }
        };
        let s = |v: &[(&str, usize)]| {
            v.iter()
                .map(|&(a, b)| (a.to_string(), b))
                .collect::<Vec<_>>()
        };
        assert_eq!(
            ids(0x05),
            s(&[("48aa01", 0), ("49f0aa", 12), ("4c21b0", 16)])
        );
        // the same bytes as a QSTAT keep byte 3 (the rule is CNTL and ACK only)
        assert_eq!(ids(0x01).len(), 4);
        // a base-looking sender field (48 ..) goes too
        let p = unhex(concat!("48aa01", "48002a", "0000"));
        assert_eq!(packet_radios(0x05, &p).len(), 1);
        // made-up ACK: wayside sender 4c21b0, base 48aa02, sender field 83 00 2a at byte 6
        let p = unhex(concat!("4c21b0", "48aa02", "83002a"));
        let r: Vec<_> = packet_radios(0x03, &p)
            .into_iter()
            .map(|x| x.offset)
            .collect();
        assert_eq!(r, vec![0, 3]);
        assert!(!is_sender_field(0x05, 12) && !is_sender_field(0x04, 3));
    }

    /// Made-up CNTL of `base` with these entries.
    fn cntl(base: u32, grants: &[(u32, u8)]) -> Vec<u8> {
        let mut p = base.to_be_bytes()[1..].to_vec();
        let total = grants.iter().map(|g| g.1).sum();
        p.extend([0x07, 0, total, 0x40, 0x40, 0xc0 | grants.len() as u8]);
        p.extend([0x80, 0, 0]);
        for (id, n) in grants {
            p.extend(&id.to_be_bytes()[1..]);
            p.push(*n);
        }
        p
    }

    #[test]
    fn cntl_entries_by_position() {
        // no known prefix anywhere: the base and both remotes are still found
        let p = cntl(0x38aa01, &[(0x21bb02, 6), (0x4c77cc, 20)]);
        let Message::Cntl(c) = parse(5, &p) else {
            panic!()
        };
        let r: Vec<_> = c
            .radios
            .v
            .iter()
            .map(|r| (r.id.as_str(), r.kind, r.offset))
            .collect();
        assert_eq!(
            r,
            [
                ("38aa01", RadioKind::Base, 0),
                ("21bb02", RadioKind::Unknown, 12),
                ("4c77cc", RadioKind::Unknown, 16)
            ]
        );
        let s = c.slots.unwrap();
        assert_eq!((s.seq.v, s.total.v, s.grants.v.len()), (7, 26, 2));
        assert_eq!(
            (s.grants.v[1].amount, s.unknown.v.as_str()),
            (20, "004040800000")
        );
        // one and no entries
        assert_eq!(packet_radios(5, &cntl(0x48aa01, &[(0x49f0aa, 4)])).len(), 2);
        assert_eq!(packet_radios(5, &cntl(0x48aa01, &[])).len(), 1);
        // a wrong total or count: no slots, and only IDs with a known prefix
        let mut bad = p.clone();
        bad[5] += 1;
        assert!(slots(&bad).is_none());
        assert!(packet_radios(5, &bad).is_empty());
        assert!(slots(&p[..p.len() - 4]).is_none());
        // the JSON keeps `radios` and adds the slot fields beside it
        let v = serde_json::to_value(parse(5, &p)).unwrap();
        assert_eq!((&v["kind"], &v["total"]["v"]), (&"cntl".into(), &26.into()));
        assert_eq!(v["radios"]["v"][1]["id"], "21bb02");
    }

    /// The names in the JSON fit every railroad; the railroad has its own field, only when known.
    #[test]
    fn radio_kinds_in_the_json() {
        let p = cntl(
            0x48aa01,
            &[
                (0x49f0aa, 1),
                (0x83f0aa, 1),
                (0x4c21aa, 1),
                (0x4c22aa, 1),
                (0x21bb02, 1),
            ],
        );
        let v = serde_json::to_value(parse(5, &p)).unwrap();
        let r = |id: &str, kind: &str, offset: i32| serde_json::json!({"id": id, "kind": kind, "offset": offset});
        let of = |rr: &str, mut v: serde_json::Value| {
            v["railroad"] = rr.into();
            v
        };
        assert_eq!(
            v["radios"]["v"],
            serde_json::json!([
                r("48aa01", "base", 0),
                of("up", r("49f0aa", "locomotive", 12)),
                of("amtk", r("83f0aa", "locomotive", 16)),
                of("up", r("4c21aa", "wayside", 20)),
                r("4c22aa", "unknown", 24),
                r("21bb02", "unknown", 28),
            ])
        );
        // a base by its place in the packet, whatever its ID looks like
        let b = &packet_radios(1, &unhex("21bb0249aa01000000"))[1];
        assert_eq!((b.kind, b.railroad), (RadioKind::Base, None));
    }

    #[test]
    fn remote_then_base_by_position() {
        let got = |ty, h: &str| -> Vec<(String, RadioKind)> {
            packet_radios(ty, &unhex(h))
                .into_iter()
                .map(|r| (r.id, r.kind))
                .collect()
        };
        let want = [
            ("21bb02".to_string(), RadioKind::Unknown),
            ("38aa01".to_string(), RadioKind::Base),
        ];
        assert_eq!(got(0x01, "21bb0238aa01000000"), want);
        assert_eq!(got(0x03, "21bb0238aa0183002a"), want);
        assert_eq!(got(0x04, "0121bb0238aa010000"), want);
        // a base in the sender's place, or a short packet: the prefix search
        assert_eq!(got(0x01, "48aa0121bb02000000").len(), 1);
        assert_eq!(got(0x01, "21bb02"), []);
    }

    #[test]
    fn loco_end_without_known_prefixes() {
        let hs = |radio: [u8; 3]| {
            let mut b = b"$HS,".to_vec();
            b.push(3);
            b.extend(radio);
            b.extend([3, 12]);
            b.extend(b"l.xx.xx+1234\0\0");
            b
        };
        let end = |src, dst, b: &[u8]| match parse(0x70, &unicast_packet(src, dst, b)) {
            Message::Unicast(u) => u.loco.map(|l| l.v.radio),
            _ => panic!(),
        };
        let (loco, base) = (0x21bb02, 0x38aa01);
        // a handshake names its own radio, in both directions
        let b = hs([0x21, 0xbb, 0x02]);
        assert_eq!(end(loco, base, &b).as_deref(), Some("21bb02"));
        assert_eq!(end(base, loco, &b).as_deref(), Some("21bb02"));
        assert_eq!(end(loco, base, &hs([1, 2, 3])), None);
        // addresses: the locomotive's end is the one with its address
        let mut a = vec![0x18, 0, 0, 1, 2, 3, 0xc0];
        a.extend(b"l.xx.xx+55.mdm\0b.xx.mdm1\0\0\0");
        assert_eq!(end(base, loco, &a).as_deref(), Some("21bb02"));
        // an address in some other form: the end that is not a base, if one is
        let o = b"\x01\x02l.xx.xx+55\0\0";
        assert_eq!(end(loco, base, o), None);
        assert_eq!(end(0x48aa01, loco, o).as_deref(), Some("21bb02"));
    }

    /// A message that names two locomotives: each number belongs to the radio of its own end.
    #[test]
    fn unicast_between_two_locomotives() {
        let msg = |tail: &[u8]| {
            let mut b = vec![0x18, 0, 0, 1, 2, 3, 0xc0];
            b.extend(b"l.xx.xx+55.mdm\0");
            b.extend(tail);
            b
        };
        let got = |src, dst, b: &[u8]| match parse(0x70, &unicast_packet(src, dst, b)) {
            Message::Unicast(u) => u.loco.map(|l| (l.v.radio, l.v.number)),
            _ => panic!(),
        };
        let is = |radio: &str, number: &str| Some((radio.to_string(), number.to_string()));
        let (loco, base, other) = (0x21bb02, 0x48aa01, 0x38aa01);
        let two = msg(b"l.xx.xx+77.mdm\0\0\0");
        assert_eq!(got(base, loco, &two), is("21bb02", "55"));
        assert_eq!(got(loco, base, &two), is("21bb02", "77"));
        // no end is a base by its prefix
        assert_eq!(got(loco, other, &two), None);
        // the source address is cut short: it can be a locomotive too
        for cut in [&b"l.xx.xx+7"[..], b"l.xx", b""] {
            assert_eq!(got(base, loco, &msg(cut)), is("21bb02", "55"));
            assert_eq!(got(loco, base, &msg(cut)), None);
            assert_eq!(got(loco, other, &msg(cut)), None);
        }
    }
}
