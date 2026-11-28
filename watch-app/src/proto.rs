//! Shared state, NAND persistence, widget summary formatting, and BLE protocol
//! for controlling CMF Buds 2 Plus (`B184`) via an Android / host PairFree bridge.
//!
//! ## Protocol frames (watch ↔ phone)
//!
//! Phone → Watch:
//! - `CB1=` [seq, flags, anc, eq, bass, bat_l, bat_r, bat_c,
//!            vol, max_vol, pos_lo, pos_hi, dur_lo, dur_hi,
//!            art_lo, art_hi, art_hi2, art_hi3, flags2, 0, 0, 0]  (22 bytes total incl. 4-byte prefix)
//!   flags2 bit6 = media_active, bit7 = playing
//! - `CB1T` [seq, title_len, ...title..., artist_len, ...artist...]
//! - `CB1P` [art_gen: u32le, chunk_idx: u8, total: u8, ...RGB332 data...]
//!
//! Watch → Phone:
//! - `CB1?` hello / re-sync request
//! - `CB1A` [seq, anc_mode] set ANC
//! - `CB1B` [seq, bass] set bass
//! - `CB1E` [seq, eq] set EQ
//! - `CB1L` [seq, 0|1] toggle low latency
//! - `CB1S` [seq, 0|1] toggle spatial
//! - `CB1I` [seq, 0|1] toggle in-ear
//! - `CB1F` [seq, ring_mask] find-my-buds
//! - `CB1M` [seq, op] media key (0=play, 1=pause, 2=toggle, 3=prev, 4=next)
//! - `CB1V` [seq, vol] set volume (0..max_vol)
//! - `CB1K` [seq, pos_lo, pos_hi] seek to position in seconds
//! - `CB1R` [seq, art_lo, art_hi, art_hi2, art_hi3] request artwork for art_gen

pub const MSG_HELLO: &[u8; 4] = b"CB1?";
pub const SAVE_MAGIC: [u8; 3] = *b"CB1";
pub const SAVE_LEN: usize = 12;

/// Media key opcodes sent in CB1M frames.
/// Must match `BudsWatchProtocol` constants in the Android bridge.
pub mod media_op {
    pub const TOGGLE: u8 = 0; // play/pause toggle
    pub const PLAY: u8 = 1;
    pub const PAUSE: u8 = 2;
    pub const PREV: u8 = 3;
    pub const NEXT: u8 = 4;
    pub const VOL_DOWN: u8 = 5;
    pub const VOL_UP: u8 = 6;
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[repr(u8)]
pub enum AncMode {
    Off = 0,
    Transparency = 1,
    AncHigh = 2,
    AncMid = 3,
    AncLow = 4,
    AncAdaptive = 5,
}

impl AncMode {
    pub fn from_byte(b: u8) -> Self {
        match b {
            0 => Self::Off,
            1 => Self::Transparency,
            2 => Self::AncHigh,
            3 => Self::AncMid,
            4 => Self::AncLow,
            _ => Self::AncAdaptive,
        }
    }

    pub fn is_anc(self) -> bool {
        matches!(self, Self::AncHigh | Self::AncMid | Self::AncLow | Self::AncAdaptive)
    }

    pub fn short_label(self) -> &'static str {
        match self {
            Self::Off => "ANC Off",
            Self::Transparency => "Transp",
            Self::AncHigh => "ANC High",
            Self::AncMid => "ANC Mid",
            Self::AncLow => "ANC Low",
            Self::AncAdaptive => "ANC Adapt",
        }
    }

    pub fn widget_icon(self) -> u8 {
        match self {
            Self::Off => 2,
            Self::Transparency => 1,
            _ => 0,
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[repr(u8)]
pub enum EqPreset {
    Rock = 1,
    Electronic = 2,
    Pop = 3,
    Vocals = 4,
    Classical = 5,
    Custom = 6,
}

impl EqPreset {
    pub fn from_byte(b: u8) -> Self {
        match b {
            1 => Self::Rock,
            2 => Self::Electronic,
            3 => Self::Pop,
            4 => Self::Vocals,
            5 => Self::Classical,
            6 => Self::Custom,
            _ => Self::Pop,
        }
    }

    pub fn next(self) -> Self {
        match self {
            Self::Pop => Self::Rock,
            Self::Rock => Self::Electronic,
            Self::Electronic => Self::Vocals,
            Self::Vocals => Self::Classical,
            Self::Classical => Self::Custom,
            Self::Custom => Self::Pop,
        }
    }

    pub fn name(self) -> &'static str {
        match self {
            Self::Rock => "Rock",
            Self::Electronic => "Elec",
            Self::Pop => "Pop",
            Self::Vocals => "Vocals",
            Self::Classical => "Classic",
            Self::Custom => "Custom",
        }
    }
}

/// 48×48 RGB332 artwork: 2304 bytes.
pub const ART_W: usize = 48;
pub const ART_H: usize = 48;
pub const ART_BYTES: usize = ART_W * ART_H; // 2304

/// Maximum track title / artist stored (UTF-8 bytes).
pub const TRACK_MAX: usize = 56;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct BudsState {
    // Connectivity
    pub bridge_online: bool,
    pub buds_connected: bool,
    // Audio settings
    pub anc: AncMode,
    pub last_anc: AncMode,
    pub eq: EqPreset,
    pub bass: u8,
    pub low_latency: bool,
    pub spatial: bool,
    pub in_ear: bool,
    pub ring_mask: u8, // 0=off, 1=L, 2=R, 3=both
    // Battery (0..=100, 255=unknown)
    pub bat_left: u8,
    pub bat_right: u8,
    pub bat_case: u8,
    // Media playback state (from 22-byte CB1= frame)
    pub volume: u8,
    pub max_volume: u8,
    pub pos_sec: u16,  // current playback position in seconds
    pub dur_sec: u16,  // track duration in seconds
    pub art_gen: u32,  // artwork generation counter (0 = no art)
    pub playing: bool,
    pub media_active: bool,
    // Track info (from CB1T)
    pub track_title: [u8; TRACK_MAX],
    pub title_len: u8,
    pub track_artist: [u8; TRACK_MAX],
    pub artist_len: u8,
    // Artwork (from CB1P chunks)
    pub art_buf: [u8; ART_BYTES],
    pub art_ready: bool,
    pub art_chunks_received: u8, // how many chunks accumulated for current art_gen
    pub art_total_chunks: u8,
    // Error tracking
    pub media_available: bool,
    pub media_rc: i32,
    pub send_rc: i32,
}

impl Default for BudsState {
    fn default() -> Self {
        Self::new()
    }
}

impl BudsState {
    pub const fn new() -> Self {
        Self {
            bridge_online: false,
            buds_connected: false,
            anc: AncMode::AncAdaptive,
            last_anc: AncMode::AncAdaptive,
            eq: EqPreset::Pop,
            bass: 2,
            low_latency: false,
            spatial: false,
            in_ear: true,
            ring_mask: 0,
            bat_left: 255,
            bat_right: 255,
            bat_case: 255,
            volume: 0,
            max_volume: 15,
            pos_sec: 0,
            dur_sec: 0,
            art_gen: 0,
            playing: false,
            media_active: false,
            track_title: [0u8; TRACK_MAX],
            title_len: 0,
            track_artist: [0u8; TRACK_MAX],
            artist_len: 0,
            art_buf: [0u8; ART_BYTES],
            art_ready: false,
            art_chunks_received: 0,
            art_total_chunks: 0,
            media_available: false,
            media_rc: 0,
            send_rc: 0,
        }
    }

    pub fn set_anc(&mut self, mode: AncMode) {
        self.anc = mode;
        if mode.is_anc() {
            self.last_anc = mode;
        }
    }

    pub fn track_title_str(&self) -> &str {
        let len = (self.title_len as usize).min(TRACK_MAX);
        core::str::from_utf8(&self.track_title[..len]).unwrap_or("Unknown")
    }

    pub fn track_artist_str(&self) -> &str {
        let len = (self.artist_len as usize).min(TRACK_MAX);
        core::str::from_utf8(&self.track_artist[..len]).unwrap_or("")
    }

    pub fn encode_save(&self) -> [u8; SAVE_LEN] {
        let flags = (self.low_latency as u8)
            | ((self.spatial as u8) << 1)
            | ((self.in_ear as u8) << 2);
        [
            SAVE_MAGIC[0],
            SAVE_MAGIC[1],
            SAVE_MAGIC[2],
            1,
            self.anc as u8,
            self.last_anc as u8,
            self.eq as u8,
            self.bass.min(5),
            flags,
            self.bat_left,
            self.bat_right,
            self.bat_case,
        ]
    }

    pub fn load_save(&mut self, data: &[u8]) {
        if data.len() < SAVE_LEN || data[..3] != SAVE_MAGIC || data[3] != 1 {
            return;
        }
        self.anc = AncMode::from_byte(data[4]);
        let la = AncMode::from_byte(data[5]);
        self.last_anc = if la.is_anc() { la } else { AncMode::AncAdaptive };
        self.eq = EqPreset::from_byte(data[6]);
        self.bass = data[7].min(5);
        self.low_latency = data[8] & 1 != 0;
        self.spatial = data[8] & 2 != 0;
        self.in_ear = data[8] & 4 != 0;
        self.bat_left = data[9];
        self.bat_right = data[10];
        self.bat_case = data[11];
    }

    /// Parse incoming BLE message from the PairFree/companion bridge.
    ///
    /// Supported frames:
    /// - `CB1=` (22 bytes) extended status with media fields
    /// - `CB1=` (12 bytes) legacy status (no media fields)
    /// - `CB1T` track title/artist
    /// - `CB1P` artwork chunk
    /// - `!state` text test helper
    pub fn apply_msg(&mut self, msg: &[u8]) -> bool {
        if msg.len() >= 4 && &msg[..3] == b"CB1" {
            match msg[3] {
                b'=' => {
                    if msg.len() >= 22 {
                        return self.apply_status_22(msg);
                    } else if msg.len() >= 12 {
                        return self.apply_status_12(msg);
                    }
                }
                b'T' => return self.apply_track(msg),
                b'P' => return self.apply_art_chunk(msg),
                _ => {}
            }
        }
        if let Ok(text) = core::str::from_utf8(msg) {
            if let Some(rest) = text.strip_prefix("!state ") {
                let mut parts = rest.split_ascii_whitespace();
                let conn = parts.next().and_then(parse_u8).unwrap_or(1);
                let anc = parts.next().and_then(parse_u8).unwrap_or(5);
                let bl = parts.next().and_then(parse_u8).unwrap_or(85);
                let br = parts.next().and_then(parse_u8).unwrap_or(80);
                let bc = parts.next().and_then(parse_u8).unwrap_or(60);
                self.bridge_online = true;
                self.buds_connected = conn != 0;
                self.set_anc(AncMode::from_byte(anc));
                self.bat_left = bl;
                self.bat_right = br;
                self.bat_case = bc;
                return true;
            }
        }
        false
    }

    /// Parse 22-byte `CB1=` extended status frame (new format).
    ///
    /// Layout (all offsets relative to start of msg):
    /// ```
    /// [0..4]  = "CB1="
    /// [4]     = seq
    /// [5]     = flags (bit0=connected, bit1=low_latency, bit2=spatial, bit3=in_ear, bit[5:4]=ring_mask)
    /// [6]     = anc mode
    /// [7]     = eq preset
    /// [8]     = bass (0..5)
    /// [9]     = bat_left
    /// [10]    = bat_right
    /// [11]    = bat_case
    /// [12]    = volume
    /// [13]    = max_volume
    /// [14..16] = pos_sec (u16 LE)
    /// [16..18] = dur_sec (u16 LE)
    /// [18..22] = art_gen (u32 LE)
    /// -- bytes beyond 22 may be added in future, ignore --
    /// flags bit6 of msg[5] extension: use flags2 at byte 22 if present
    /// Actually flags2 is packed into msg[5] upper bits:
    ///   bit6 = media_active, bit7 = playing
    /// ```
    fn apply_status_22(&mut self, msg: &[u8]) -> bool {
        let flags = msg[5];
        self.bridge_online = true;
        self.buds_connected = (flags & 1) != 0;
        self.low_latency = (flags & 2) != 0;
        self.spatial = (flags & 4) != 0;
        self.in_ear = (flags & 8) != 0;
        self.ring_mask = (flags >> 4) & 3;
        self.media_active = (flags & 0x40) != 0;
        self.playing = (flags & 0x80) != 0;
        self.set_anc(AncMode::from_byte(msg[6]));
        self.eq = EqPreset::from_byte(msg[7]);
        self.bass = msg[8].min(5);
        self.bat_left = msg[9];
        self.bat_right = msg[10];
        self.bat_case = msg[11];
        self.volume = msg[12];
        self.max_volume = if msg[13] > 0 { msg[13] } else { 15 };
        self.pos_sec = u16::from_le_bytes([msg[14], msg[15]]);
        self.dur_sec = u16::from_le_bytes([msg[16], msg[17]]);
        let new_gen = u32::from_le_bytes([msg[18], msg[19], msg[20], msg[21]]);
        if new_gen != self.art_gen {
            // New artwork generation - invalidate cached art
            self.art_gen = new_gen;
            self.art_ready = false;
            self.art_chunks_received = 0;
            self.art_total_chunks = 0;
        }
        true
    }

    /// Parse legacy 12-byte `CB1=` status frame (no media fields).
    fn apply_status_12(&mut self, msg: &[u8]) -> bool {
        let flags = msg[5];
        self.bridge_online = true;
        self.buds_connected = (flags & 1) != 0;
        self.low_latency = (flags & 2) != 0;
        self.spatial = (flags & 4) != 0;
        self.in_ear = (flags & 8) != 0;
        self.ring_mask = (flags >> 4) & 3;
        self.set_anc(AncMode::from_byte(msg[6]));
        self.eq = EqPreset::from_byte(msg[7]);
        self.bass = msg[8].min(5);
        self.bat_left = msg[9];
        self.bat_right = msg[10];
        self.bat_case = msg[11];
        true
    }

    /// Parse `CB1T` track title/artist frame.
    ///
    /// Layout: `CB1T [seq] [title_len] [title bytes...] [artist_len] [artist bytes...]`
    fn apply_track(&mut self, msg: &[u8]) -> bool {
        // msg[0..4] = "CB1T", msg[4] = seq, msg[5] = title_len
        if msg.len() < 6 {
            return false;
        }
        let title_len = (msg[5] as usize).min(TRACK_MAX);
        let title_start = 6;
        let title_end = title_start + title_len;
        if msg.len() < title_end {
            return false;
        }
        self.track_title[..title_len].copy_from_slice(&msg[title_start..title_end]);
        self.title_len = title_len as u8;

        // artist follows: [artist_len][artist bytes]
        if msg.len() > title_end {
            let artist_len = (msg[title_end] as usize).min(TRACK_MAX);
            let artist_start = title_end + 1;
            let artist_end = artist_start + artist_len;
            if msg.len() >= artist_end {
                self.track_artist[..artist_len].copy_from_slice(&msg[artist_start..artist_end]);
                self.artist_len = artist_len as u8;
            }
        }
        true
    }

    /// Parse `CB1P` artwork chunk frame.
    ///
    /// Layout: `CB1P [art_gen: u32le] [chunk_idx: u8] [total: u8] [RGB332 data...]`
    /// Each chunk carries up to 118 bytes of RGB332 pixel data.
    /// Chunks are indexed 0..total-1 and cover sequential pixel ranges.
    fn apply_art_chunk(&mut self, msg: &[u8]) -> bool {
        // msg[0..4] = "CB1P", msg[4..8] = art_gen u32le, msg[8] = idx, msg[9] = total
        if msg.len() < 10 {
            return false;
        }
        let art_gen_recv = u32::from_le_bytes([msg[4], msg[5], msg[6], msg[7]]);
        let idx = msg[8] as usize;
        let total = msg[9] as usize;
        if art_gen_recv != self.art_gen || total == 0 || idx >= total {
            return false;
        }
        let data = &msg[10..];
        let chunk_size = ART_BYTES.div_ceil(total);
        let offset = idx * chunk_size;
        let write_len = data.len().min(ART_BYTES.saturating_sub(offset));
        if write_len == 0 {
            return false;
        }
        self.art_buf[offset..offset + write_len].copy_from_slice(&data[..write_len]);
        self.art_total_chunks = total as u8;
        self.art_chunks_received = self.art_chunks_received.saturating_add(1);
        if self.art_chunks_received >= total as u8 {
            self.art_ready = true;
        }
        true
    }

    pub fn fmt_battery_line<'a>(&self, buf: &'a mut [u8; 32]) -> &'a str {
        let mut n = 0usize;
        n = push_bytes(buf, n, b"L:");
        n = push_bat(buf, n, self.bat_left);
        n = push_bytes(buf, n, b"  R:");
        n = push_bat(buf, n, self.bat_right);
        n = push_bytes(buf, n, b"  C:");
        n = push_bat(buf, n, self.bat_case);
        core::str::from_utf8(&buf[..n]).unwrap_or("")
    }

    pub fn fmt_widget_value<'a>(&self, buf: &'a mut [u8; 40]) -> &'a str {
        let mut n = 0usize;
        n = push_bytes(buf, n, self.anc.short_label().as_bytes());
        n = push_bytes(buf, n, b"\n");
        if self.buds_connected && (self.bat_left <= 100 || self.bat_right <= 100) {
            n = push_bytes(buf, n, b"L:");
            n = push_bat(buf, n, self.bat_left);
            n = push_bytes(buf, n, b" R:");
            n = push_bat(buf, n, self.bat_right);
            if self.bat_case <= 100 {
                n = push_bytes(buf, n, b" C:");
                n = push_bat(buf, n, self.bat_case);
            }
        } else if self.bridge_online {
            n = push_bytes(buf, n, b"Buds disconnected");
        } else {
            n = push_bytes(buf, n, b"Tap to open controls");
        }
        core::str::from_utf8(&buf[..n]).unwrap_or("")
    }

    /// Compact signature for widget deduplication so NAND is written only on meaningful state change.
    pub fn widget_sig(&self) -> u32 {
        ((self.bridge_online as u32) << 31)
            | ((self.buds_connected as u32) << 30)
            | ((self.anc as u32) << 24)
            | ((self.bat_left as u32) << 16)
            | ((self.bat_right as u32) << 8)
            | (self.bat_case as u32)
    }
}

/// Build a 6-byte command frame: `CB1<kind><seq><arg>`.
pub fn cmd_frame(kind: u8, seq: u8, arg: u8) -> [u8; 6] {
    [b'C', b'B', b'1', kind, seq, arg]
}

/// Build a CB1M media-key command frame (5 bytes: `CB1M<seq><op>`).
pub fn cmd_media(seq: u8, op: u8) -> [u8; 6] {
    [b'C', b'B', b'1', b'M', seq, op]
}

/// Build a CB1V set-volume command frame.
pub fn cmd_set_volume(seq: u8, vol: u8) -> [u8; 6] {
    [b'C', b'B', b'1', b'V', seq, vol]
}

/// Build a CB1K seek-to command frame (7 bytes: `CB1K<seq><pos_lo><pos_hi>`).
pub fn cmd_seek(seq: u8, pos_sec: u16) -> [u8; 7] {
    let [lo, hi] = pos_sec.to_le_bytes();
    [b'C', b'B', b'1', b'K', seq, lo, hi]
}

/// Build a CB1R artwork-request command frame (9 bytes: `CB1R<seq><gen: u32le>`).
pub fn cmd_art_request(seq: u8, art_gen: u32) -> [u8; 9] {
    let [a, b, c, d] = art_gen.to_le_bytes();
    [b'C', b'B', b'1', b'R', seq, a, b, c, d]
}

fn parse_u8(s: &str) -> Option<u8> {
    if s.is_empty() {
        return None;
    }
    let mut v = 0u16;
    for b in s.bytes() {
        if !b.is_ascii_digit() {
            return None;
        }
        v = v * 10 + (b - b'0') as u16;
        if v > 255 {
            return None;
        }
    }
    Some(v as u8)
}

fn push_bytes(buf: &mut [u8], pos: usize, src: &[u8]) -> usize {
    let take = src.len().min(buf.len().saturating_sub(pos));
    buf[pos..pos + take].copy_from_slice(&src[..take]);
    pos + take
}

pub fn push_pct(buf: &mut [u8], pos: usize, val: u8) -> usize {
    let v = val.min(100);
    let mut tmp = [0u8; 4];
    let n = if v >= 100 {
        tmp[..3].copy_from_slice(b"100");
        3
    } else if v >= 10 {
        tmp[0] = b'0' + v / 10;
        tmp[1] = b'0' + v % 10;
        2
    } else {
        tmp[0] = b'0' + v;
        1
    };
    tmp[n] = b'%';
    push_bytes(buf, pos, &tmp[..n + 1])
}

pub fn push_pct_opt(buf: &mut [u8], val: u8) -> usize {
    push_bat(buf, 0, val)
}

fn push_bat(buf: &mut [u8], pos: usize, val: u8) -> usize {
    if val <= 100 {
        push_pct(buf, pos, val)
    } else {
        push_bytes(buf, pos, b"--")
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn binary_status_12_roundtrip_and_persistence() {
        let mut s = BudsState::new();
        assert!(!s.bridge_online);
        // flags: connected(1) | low_latency(2) | in_ear(8) | ring_L(1<<4=16) => 27
        let pkt = [
            b'C', b'B', b'1', b'=', 7, 27, AncMode::AncHigh as u8, EqPreset::Electronic as u8, 4,
            90, 85, 65,
        ];
        assert!(s.apply_msg(&pkt));
        assert!(s.bridge_online);
        assert!(s.buds_connected);
        assert_eq!(s.anc, AncMode::AncHigh);
        assert_eq!(s.eq, EqPreset::Electronic);
        assert_eq!(s.bass, 4);
        assert!(s.low_latency);
        assert!(!s.spatial);
        assert!(s.in_ear);
        assert_eq!(s.ring_mask, 1);
        assert_eq!((s.bat_left, s.bat_right, s.bat_case), (90, 85, 65));

        let saved = s.encode_save();
        let mut s2 = BudsState::new();
        s2.load_save(&saved);
        assert_eq!(s2.anc, AncMode::AncHigh);
        assert_eq!(s2.eq, EqPreset::Electronic);
        assert_eq!(s2.bass, 4);
        assert!(s2.low_latency);
        assert!(!s2.spatial);
        assert!(s2.in_ear);
    }

    #[test]
    fn binary_status_22_parses_media_fields() {
        let mut s = BudsState::new();
        // flags: connected(1) | media_active(0x40) | playing(0x80) => 0xC1
        let mut pkt = [0u8; 22];
        pkt[0..4].copy_from_slice(b"CB1=");
        pkt[4] = 1; // seq
        pkt[5] = 0xC1; // flags: connected + media_active + playing
        pkt[6] = AncMode::AncMid as u8;
        pkt[7] = EqPreset::Rock as u8;
        pkt[8] = 3; // bass
        pkt[9] = 80;  // bat_left
        pkt[10] = 75; // bat_right
        pkt[11] = 50; // bat_case
        pkt[12] = 8;  // volume
        pkt[13] = 15; // max_volume
        pkt[14..16].copy_from_slice(&90u16.to_le_bytes()); // pos_sec
        pkt[16..18].copy_from_slice(&210u16.to_le_bytes()); // dur_sec
        pkt[18..22].copy_from_slice(&42u32.to_le_bytes()); // art_gen
        assert!(s.apply_msg(&pkt));
        assert!(s.bridge_online);
        assert!(s.buds_connected);
        assert!(s.media_active);
        assert!(s.playing);
        assert_eq!(s.anc, AncMode::AncMid);
        assert_eq!(s.volume, 8);
        assert_eq!(s.max_volume, 15);
        assert_eq!(s.pos_sec, 90);
        assert_eq!(s.dur_sec, 210);
        assert_eq!(s.art_gen, 42);
        assert!(!s.art_ready); // no chunks yet
    }

    #[test]
    fn track_frame_parses_title_and_artist() {
        let mut s = BudsState::new();
        let title = b"Never Gonna Give You Up";
        let artist = b"Rick Astley";
        let mut pkt = vec![b'C', b'B', b'1', b'T', 1u8, title.len() as u8];
        pkt.extend_from_slice(title);
        pkt.push(artist.len() as u8);
        pkt.extend_from_slice(artist);
        assert!(s.apply_msg(&pkt));
        assert_eq!(s.track_title_str(), "Never Gonna Give You Up");
        assert_eq!(s.track_artist_str(), "Rick Astley");
    }

    #[test]
    fn artwork_chunks_accumulate() {
        let mut s = BudsState::new();
        s.art_gen = 7; // set expected gen
        // 2304 bytes = 20 chunks of 116 bytes (last may be smaller), use 2 for test
        let total: u8 = 2;
        let chunk_size = ART_BYTES / 2; // 1152
        // chunk 0
        let mut pkt0 = vec![b'C', b'B', b'1', b'P'];
        pkt0.extend_from_slice(&7u32.to_le_bytes()); // art_gen
        pkt0.push(0); // idx
        pkt0.push(total);
        pkt0.extend(core::iter::repeat(0xAAu8).take(chunk_size));
        assert!(s.apply_msg(&pkt0));
        assert!(!s.art_ready);
        // chunk 1
        let mut pkt1 = vec![b'C', b'B', b'1', b'P'];
        pkt1.extend_from_slice(&7u32.to_le_bytes());
        pkt1.push(1); // idx
        pkt1.push(total);
        pkt1.extend(core::iter::repeat(0xBBu8).take(chunk_size));
        assert!(s.apply_msg(&pkt1));
        assert!(s.art_ready);
        assert_eq!(s.art_buf[0], 0xAA);
        assert_eq!(s.art_buf[chunk_size], 0xBB);
    }

    #[test]
    fn simulator_text_and_widget_format() {
        let mut s = BudsState::new();
        assert!(s.apply_msg(b"!state 1 1 88 92 100"));
        assert_eq!(s.anc, AncMode::Transparency);
        let mut line = [0u8; 32];
        assert_eq!(s.fmt_battery_line(&mut line), "L:88%  R:92%  C:100%");
        let mut wbuf = [0u8; 40];
        assert_eq!(s.fmt_widget_value(&mut wbuf), "Transp\nL:88% R:92% C:100%");
    }

    #[test]
    fn cmd_frames_encode_correctly() {
        assert_eq!(cmd_media(3, media_op::NEXT), [b'C', b'B', b'1', b'M', 3, 4]);
        assert_eq!(cmd_set_volume(5, 10), [b'C', b'B', b'1', b'V', 5, 10]);
        let seek = cmd_seek(1, 90);
        assert_eq!(&seek[..4], b"CB1K");
        assert_eq!(seek[5], 90);
        assert_eq!(seek[6], 0);
        let art = cmd_art_request(2, 42);
        assert_eq!(&art[..4], b"CB1R");
        assert_eq!(u32::from_le_bytes([art[5], art[6], art[7], art[8]]), 42);
    }
}
