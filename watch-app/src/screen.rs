//! 3-page LVGL UI for CMF Buds 2 Plus, laid out for the CMF Watch Pro 2
//! (466 x 466 px *round* AMOLED).
//!
//! Round-screen rule used for every row below: at a vertical distance `d` from the
//! centre (233 px) the visible chord is `2*sqrt(233^2 - d^2)`. Row widths are chosen
//! so that the row's top and bottom edge both fit inside that chord. The old layout
//! used 436-446 px wide rows near the bottom, which were clipped by the circle.
//!
//! - Page 0: Music player (art tile, title/artist, seekbar, transport, volume)
//! - Page 1: Noise control (mode + strength) and connection / battery line
//! - Page 2: Sound & Buds (bass, EQ, toggles, find my buds)

use crate::proto::{AncMode, BudsState};
use cmf_wp2_app::lv::{
    Align, Batch, Class, CONTENT, Ev, Flag, FlexAlign, Flow, LvError, Obj, Prop, ROOT, StockFont,
};
use cmf_wp2_app::stock::{self, Pager};

pub const FONT_LG: u8 = 0;
pub const FONT_MD: u8 = 1;
pub const FONT_SM: u8 = 2;

// Palette (RGB565 values, same format as before)
const BG_CARD: i32 = 0x18E3;
const BG_PILL: i32 = 0x2966;
const BG_PILL_PRESS: i32 = 0x4229;
const ACCENT: i32 = stock::ACCENT;
const ACCENT_BLUE: i32 = 0x2D7F;
const TEXT_MUTED: i32 = stock::GREY;
const WHITE: i32 = stock::WHITE;
const BG_ART: i32 = 0x1082;

// Button captions live in one place. They are plain ASCII on purpose: the stock
// F28M/F24M/F18M fonts are not guaranteed to contain symbol glyphs, and a missing
// glyph renders as an empty box. If you confirm your font has them, swap these.
const TXT_PREV: &str = "|<";
const TXT_NEXT: &str = ">|";
const TXT_PLAY: &str = ">";
const TXT_PAUSE: &str = "||";

/// Actions fired by user interaction.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Action {
    AncMode(AncMode),
    PlayPause,
    Prev,
    Next,
    VolDown,
    VolUp,
    /// Seek to this position in seconds (from slider drag).
    SeekChanged(u16),
    BassDown,
    BassUp,
    NextEq,
    ToggleLowLatency,
    ToggleSpatial,
    ToggleInEar,
    FindLeft,
    FindRight,
    FindStop,
}

pub struct Screen {
    pub pager: Pager<3>,
    // Page 0
    pub art_box: Obj,
    pub lbl_title: Obj,
    pub lbl_artist: Obj,
    pub seek_slider: Obj,
    pub lbl_time: Obj,
    pub btn_prev: Obj,
    pub btn_play: Obj,
    pub lbl_play: Obj,
    pub btn_next: Obj,
    pub btn_vol_down: Obj,
    pub btn_vol_up: Obj,
    pub vol_slider: Obj,
    // Page 1
    btn_anc: Obj,
    btn_transp: Obj,
    btn_off: Obj,
    anc_lvl_row: Obj,
    btn_adapt: Obj,
    btn_high: Obj,
    btn_mid: Obj,
    btn_low: Obj,
    lbl_info: Obj,
    // Page 2
    btn_bass_down: Obj,
    lbl_bass: Obj,
    btn_bass_up: Obj,
    btn_eq: Obj,
    lbl_eq: Obj,
    btn_lag: Obj,
    lbl_lag: Obj,
    btn_spatial: Obj,
    lbl_spatial: Obj,
    btn_inear: Obj,
    lbl_inear: Obj,
    btn_ring_l: Obj,
    btn_ring_r: Obj,
    btn_ring_stop: Obj,
}

pub fn load_fonts(b: &mut Batch) -> Result<(), LvError> {
    b.font(FONT_LG, StockFont::F28M)?;
    b.font(FONT_MD, StockFont::F24M)?;
    b.font(FONT_SM, StockFont::F18M)
}

/// Flush the batch if it is full before retrying a single operation.
fn step<F>(b: &mut Batch, flush: &mut impl FnMut(&mut Batch) -> Result<(), LvError>, mut f: F) -> Result<(), LvError>
where
    F: FnMut(&mut Batch) -> Result<(), LvError>,
{
    match f(b) {
        Err(LvError::Full) => {
            flush(b)?;
            f(b)
        }
        other => other,
    }
}

/// Rounded pill button with a centred label. Returns `(button, label)`.
fn pill(
    b: &mut Batch,
    flush: &mut impl FnMut(&mut Batch) -> Result<(), LvError>,
    parent: Obj,
    w: i32,
    h: i32,
    font: u8,
    text: &str,
) -> Result<(Obj, Obj), LvError> {
    let mut btn = ROOT;
    step(b, flush, |b| {
        btn = b.create(Class::Btn, parent)?;
        b.size(btn, w, h)?;
        b.style(btn, Prop::Radius, 0, h / 2)?; // fully rounded
        b.style(btn, Prop::BgColor, 0, BG_PILL)?;
        b.style(btn, Prop::BgOpa, 0, 255)?;
        b.style(btn, Prop::BgColor, stock::PRESSED, BG_PILL_PRESS)?;
        b.style(btn, Prop::BorderWidth, 0, 0)?;
        for p in [Prop::PadTop, Prop::PadBottom, Prop::PadLeft, Prop::PadRight] {
            b.style(btn, p, 0, 0)?;
        }
        b.flags(btn, &[], &[Flag::Scrollable])?;
        b.events(btn, &[Ev::Clicked])
    })?;
    let mut lbl = ROOT;
    step(b, flush, |b| {
        lbl = b.create(Class::Label, btn)?;
        b.style(lbl, Prop::TextFont, 0, font as i32)?;
        b.style(lbl, Prop::TextColor, 0, WHITE)?;
        b.style(lbl, Prop::TextAlign, 0, 2)?;
        b.text(lbl, text)?;
        b.align(lbl, Align::Center, 0, 0)
    })?;
    Ok((btn, lbl))
}

/// Horizontal flex row. `bg = Some(colour)` draws a rounded card behind it.
fn row_box(
    b: &mut Batch,
    flush: &mut impl FnMut(&mut Batch) -> Result<(), LvError>,
    parent: Obj,
    w: i32,
    h: i32,
    bg: Option<i32>,
) -> Result<Obj, LvError> {
    let mut box_obj = ROOT;
    step(b, flush, |b| {
        box_obj = b.create(Class::Obj, parent)?;
        b.size(box_obj, w, h)?;
        b.style(box_obj, Prop::Radius, 0, h / 2)?;
        if let Some(c) = bg {
            b.style(box_obj, Prop::BgColor, 0, c)?;
            b.style(box_obj, Prop::BgOpa, 0, 255)?;
        } else {
            b.style(box_obj, Prop::BgOpa, 0, 0)?;
        }
        b.style(box_obj, Prop::BorderWidth, 0, 0)?;
        for p in [Prop::PadTop, Prop::PadBottom, Prop::PadLeft, Prop::PadRight] {
            b.style(box_obj, p, 0, 0)?;
        }
        b.flex(box_obj, Flow::Row, FlexAlign::SpaceEvenly, FlexAlign::Center, FlexAlign::Center)?;
        b.flags(box_obj, &[], &[Flag::Scrollable])
    })?;
    Ok(box_obj)
}

/// Centered text label with given font/colour.
fn text_label(
    b: &mut Batch,
    flush: &mut impl FnMut(&mut Batch) -> Result<(), LvError>,
    parent: Obj,
    w: i32,
    font: u8,
    color: i32,
    text: &str,
) -> Result<Obj, LvError> {
    let mut l = ROOT;
    step(b, flush, |b| {
        l = b.create(Class::Label, parent)?;
        b.size(l, w, CONTENT)?;
        b.style(l, Prop::TextFont, 0, font as i32)?;
        b.style(l, Prop::TextColor, 0, color)?;
        b.style(l, Prop::TextAlign, 0, 2)?;
        b.text(l, text)
    })?;
    Ok(l)
}

/// Vertical flex column page with consistent padding.
fn make_col_page(
    b: &mut Batch,
    flush: &mut impl FnMut(&mut Batch) -> Result<(), LvError>,
    page: Obj,
    pad_top: i32,
    pad_row: i32,
) -> Result<(), LvError> {
    step(b, flush, |b| {
        for p in [Prop::PadLeft, Prop::PadRight, Prop::BorderWidth, Prop::Radius, Prop::BgOpa] {
            b.style(page, p, 0, 0)?;
        }
        b.style(page, Prop::PadTop, 0, pad_top)?;
        b.style(page, Prop::PadBottom, 0, 16)?;
        b.style(page, Prop::PadRow, 0, pad_row)?;
        b.flex(page, Flow::Column, FlexAlign::Start, FlexAlign::Center, FlexAlign::Center)
    })
}

/// Format seconds as `M:SS` (capped at 99:59). Returns bytes written.
fn fmt_time(buf: &mut [u8; 8], secs: u16) -> usize {
    let secs = secs.min(99 * 60 + 59);
    let m = secs / 60;
    let s = secs % 60;
    let mut n = 0usize;
    if m >= 10 {
        buf[n] = b'0' + (m / 10) as u8;
        n += 1;
    }
    buf[n] = b'0' + (m % 10) as u8;
    n += 1;
    buf[n] = b':';
    n += 1;
    buf[n] = b'0' + (s / 10) as u8;
    n += 1;
    buf[n] = b'0' + (s % 10) as u8;
    n += 1;
    n
}

/// Shorten `src` to at most `max` characters, adding "..." when cut (labels have no
/// auto-ellipsis here, so long titles used to run off the round screen).
fn ellipsize<'a>(src: &'a str, max: usize, buf: &'a mut [u8; 80]) -> &'a str {
    if src.chars().count() <= max {
        return src;
    }
    let end = src.char_indices().nth(max).map(|(i, _)| i).unwrap_or(src.len());
    let end = end.min(buf.len() - 3);
    buf[..end].copy_from_slice(&src.as_bytes()[..end]);
    buf[end..end + 3].copy_from_slice(b"...");
    core::str::from_utf8(&buf[..end + 3]).unwrap_or("")
}

impl Screen {
    pub fn build(
        b: &mut Batch,
        s: &BudsState,
        flush: &mut impl FnMut(&mut Batch) -> Result<(), LvError>,
    ) -> Result<Self, LvError> {
        step(b, flush, |b| {
            b.style(ROOT, Prop::TextFont, 0, FONT_MD as i32)?;
            b.style(ROOT, Prop::TextColor, 0, WHITE)
        })?;

        let mut pager = Pager {
            root: ROOT,
            obj: ROOT,
            pages: [ROOT; 3],
            dots: [ROOT; 3],
            at: 0,
            n: 3,
        };
        step(b, flush, |b| {
            pager = stock::pager::<3>(b, 3)?;
            Ok(())
        })?;

        // ═══ Page 0 - Music Player ═══════════════════════════════════════════
        // y budget (466 round): pad 28 | art 96 | 8 | title 34 | 8 | artist 28 | 8 |
        // seek 20 | 8 | time 22 | 8 | transport 64 | 8 | volume 48  => ends ~y390.
        // Widest row (transport, 400) sits at y~270-334 where the chord is >= 420.
        // Volume row (330) ends at y390 where the chord is ~344.
        let p0 = pager.pages[0];
        make_col_page(b, flush, p0, 28, 8)?;

        let mut art_box = ROOT;
        step(b, flush, |b| {
            art_box = b.create(Class::Obj, p0)?;
            b.size(art_box, 96, 96)?;
            b.style(art_box, Prop::Radius, 0, 24)?;
            b.style(art_box, Prop::BgColor, 0, BG_ART)?;
            b.style(art_box, Prop::BgOpa, 0, 255)?;
            b.style(art_box, Prop::BorderWidth, 0, 0)?;
            b.flags(art_box, &[], &[Flag::Scrollable])
        })?;

        let lbl_title = text_label(b, flush, p0, 380, FONT_LG, WHITE, "No media")?;
        let lbl_artist = text_label(b, flush, p0, 380, FONT_MD, TEXT_MUTED, "")?;

        let mut seek_slider = ROOT;
        step(b, flush, |b| {
            seek_slider = b.create(Class::Slider, p0)?;
            b.size(seek_slider, 380, 20)?;
            b.style(seek_slider, Prop::BgColor, 0, BG_PILL)?;
            b.style(seek_slider, Prop::BgOpa, 0, 255)?;
            b.style(seek_slider, Prop::Radius, 0, 10)?;
            b.range(seek_slider, 0, 1000)?; // default is 0-100; we need 0-1000
            b.events(seek_slider, &[Ev::ValueChanged])
        })?;

        let lbl_time = text_label(b, flush, p0, 300, FONT_SM, TEXT_MUTED, "0:00 / 0:00")?;

        let r_transport = row_box(b, flush, p0, 400, 64, Some(BG_CARD))?;
        let (btn_prev, _) = pill(b, flush, r_transport, 96, 52, FONT_LG, TXT_PREV)?;
        let (btn_play, lbl_play) = pill(b, flush, r_transport, 132, 52, FONT_LG, TXT_PLAY)?;
        let (btn_next, _) = pill(b, flush, r_transport, 96, 52, FONT_LG, TXT_NEXT)?;

        let r_vol = row_box(b, flush, p0, 330, 48, Some(BG_CARD))?;
        let (btn_vol_down, _) = pill(b, flush, r_vol, 52, 38, FONT_LG, "-")?;
        let mut vol_slider = ROOT;
        step(b, flush, |b| {
            vol_slider = b.create(Class::Slider, r_vol)?;
            b.size(vol_slider, 180, 12)?;
            b.style(vol_slider, Prop::BgColor, 0, BG_PILL)?;
            b.style(vol_slider, Prop::BgOpa, 0, 255)?;
            b.style(vol_slider, Prop::Radius, 0, 6)?;
            b.events(vol_slider, &[Ev::ValueChanged])
        })?;
        let (btn_vol_up, _) = pill(b, flush, r_vol, 52, 38, FONT_LG, "+")?;

        // ═══ Page 1 - Noise Control ══════════════════════════════════════════
        // heading 30 | 18 | modes 96 | 18 | strength 64 | 18 | info 22, starting y92.
        flush(b)?;
        let p1 = pager.pages[1];
        make_col_page(b, flush, p1, 92, 18)?;

        text_label(b, flush, p1, 300, FONT_MD, ACCENT, "Noise Control")?;

        let r_main = row_box(b, flush, p1, 410, 96, Some(BG_CARD))?;
        let (btn_anc, _) = pill(b, flush, r_main, 124, 78, FONT_LG, "ANC")?;
        let (btn_transp, _) = pill(b, flush, r_main, 124, 78, FONT_LG, "Transp")?;
        let (btn_off, _) = pill(b, flush, r_main, 124, 78, FONT_LG, "Off")?;

        let anc_lvl_row = row_box(b, flush, p1, 410, 64, None)?;
        let (btn_adapt, _) = pill(b, flush, anc_lvl_row, 96, 52, FONT_MD, "Adapt")?;
        let (btn_high, _) = pill(b, flush, anc_lvl_row, 96, 52, FONT_MD, "High")?;
        let (btn_mid, _) = pill(b, flush, anc_lvl_row, 96, 52, FONT_MD, "Mid")?;
        let (btn_low, _) = pill(b, flush, anc_lvl_row, 96, 52, FONT_MD, "Low")?;

        let lbl_info = text_label(b, flush, p1, 380, FONT_SM, TEXT_MUTED, "")?;

        // ═══ Page 2 - Sound & Buds ═══════════════════════════════════════════
        // heading 30 | 10 | bass 64 | eq 54 | toggles 58 | find 58, starting y50 (ends ~y354).
        let p2 = pager.pages[2];
        make_col_page(b, flush, p2, 50, 10)?;

        text_label(b, flush, p2, 260, FONT_MD, ACCENT, "Sound & Buds")?;

        let r_bass = row_box(b, flush, p2, 350, 64, Some(BG_CARD))?;
        let (btn_bass_down, _) = pill(b, flush, r_bass, 76, 50, FONT_LG, "-")?;
        let mut lbl_bass = ROOT;
        step(b, flush, |b| {
            lbl_bass = b.create(Class::Label, r_bass)?;
            b.size(lbl_bass, 150, CONTENT)?;
            b.style(lbl_bass, Prop::TextFont, 0, FONT_MD as i32)?;
            b.style(lbl_bass, Prop::TextAlign, 0, 2)?;
            b.text(lbl_bass, "Bass: 2/5")
        })?;
        let (btn_bass_up, _) = pill(b, flush, r_bass, 76, 50, FONT_LG, "+")?;

        let (btn_eq, lbl_eq) = pill(b, flush, p2, 350, 54, FONT_MD, "EQ: Pop")?;

        let r_tog = row_box(b, flush, p2, 400, 58, None)?;
        let (btn_lag, lbl_lag) = pill(b, flush, r_tog, 120, 52, FONT_SM, "Lag Off")?;
        let (btn_spatial, lbl_spatial) = pill(b, flush, r_tog, 120, 52, FONT_SM, "Spat Off")?;
        let (btn_inear, lbl_inear) = pill(b, flush, r_tog, 120, 52, FONT_SM, "Ear On")?;

        let r_find = row_box(b, flush, p2, 360, 58, Some(BG_CARD))?;
        let (btn_ring_l, _) = pill(b, flush, r_find, 104, 44, FONT_SM, "Ring L")?;
        let (btn_ring_r, _) = pill(b, flush, r_find, 104, 44, FONT_SM, "Ring R")?;
        let (btn_ring_stop, _) = pill(b, flush, r_find, 104, 44, FONT_SM, "Stop")?;

        let scr = Self {
            pager,
            art_box,
            lbl_title,
            lbl_artist,
            seek_slider,
            lbl_time,
            btn_prev,
            btn_play,
            lbl_play,
            btn_next,
            btn_vol_down,
            btn_vol_up,
            vol_slider,
            btn_anc,
            btn_transp,
            btn_off,
            anc_lvl_row,
            btn_adapt,
            btn_high,
            btn_mid,
            btn_low,
            lbl_info,
            btn_bass_down,
            lbl_bass,
            btn_bass_up,
            btn_eq,
            lbl_eq,
            btn_lag,
            lbl_lag,
            btn_spatial,
            lbl_spatial,
            btn_inear,
            lbl_inear,
            btn_ring_l,
            btn_ring_r,
            btn_ring_stop,
        };
        scr.update(b, s, flush)?;
        flush(b)?;
        Ok(scr)
    }

    /// Map a fired widget handle to an `Action`.
    pub fn action_for(&self, handle: u16, slider_value: i32, s: &BudsState) -> Option<Action> {
        let h = Obj(handle);
        if h == self.btn_play { return Some(Action::PlayPause); }
        if h == self.btn_prev { return Some(Action::Prev); }
        if h == self.btn_next { return Some(Action::Next); }
        if h == self.btn_vol_down { return Some(Action::VolDown); }
        if h == self.btn_vol_up { return Some(Action::VolUp); }
        if h == self.seek_slider {
            let dur = s.dur_sec as i32;
            let pos = if dur > 0 { ((slider_value * dur) / 1000) as u16 } else { 0 };
            return Some(Action::SeekChanged(pos));
        }
        if h == self.vol_slider {
            return None; // handled in main.rs via is_vol_slider()
        }
        if h == self.btn_anc {
            let mode = if s.last_anc.is_anc() { s.last_anc } else { AncMode::AncAdaptive };
            return Some(Action::AncMode(mode));
        }
        if h == self.btn_transp { return Some(Action::AncMode(AncMode::Transparency)); }
        if h == self.btn_off { return Some(Action::AncMode(AncMode::Off)); }
        if h == self.btn_adapt { return Some(Action::AncMode(AncMode::AncAdaptive)); }
        if h == self.btn_high { return Some(Action::AncMode(AncMode::AncHigh)); }
        if h == self.btn_mid { return Some(Action::AncMode(AncMode::AncMid)); }
        if h == self.btn_low { return Some(Action::AncMode(AncMode::AncLow)); }
        if h == self.btn_bass_down { return Some(Action::BassDown); }
        if h == self.btn_bass_up { return Some(Action::BassUp); }
        if h == self.btn_eq { return Some(Action::NextEq); }
        if h == self.btn_lag { return Some(Action::ToggleLowLatency); }
        if h == self.btn_spatial { return Some(Action::ToggleSpatial); }
        if h == self.btn_inear { return Some(Action::ToggleInEar); }
        if h == self.btn_ring_l { return Some(Action::FindLeft); }
        if h == self.btn_ring_r { return Some(Action::FindRight); }
        if h == self.btn_ring_stop { return Some(Action::FindStop); }
        None
    }

    pub fn is_vol_slider(&self, handle: u16) -> bool {
        Obj(handle) == self.vol_slider
    }

    pub fn update(
        &self,
        b: &mut Batch,
        s: &BudsState,
        flush: &mut impl FnMut(&mut Batch) -> Result<(), LvError>,
    ) -> Result<(), LvError> {
        self.update_music(b, s, flush)?;
        self.update_anc(b, s, flush)?;
        self.update_sound(b, s, flush)
    }

    fn update_music(
        &self,
        b: &mut Batch,
        s: &BudsState,
        flush: &mut impl FnMut(&mut Batch) -> Result<(), LvError>,
    ) -> Result<(), LvError> {
        // Art tile: average cover colour when artwork arrived, accent while playing,
        // dark placeholder otherwise.
        let art_color = if s.art_ready {
            s.art_tint as i32
        } else if s.media_active {
            ACCENT
        } else {
            BG_ART
        };
        step(b, flush, |b| b.style(self.art_box, Prop::BgColor, 0, art_color))?;

        let mut tb = [0u8; 80];
        let title = if s.media_active && s.title_len > 0 {
            ellipsize(s.track_title_str(), 24, &mut tb)
        } else if s.media_active {
            "Playing"
        } else {
            "No media"
        };
        step(b, flush, |b| b.text(self.lbl_title, title))?;

        let mut ab = [0u8; 80];
        let artist = if s.media_active && s.artist_len > 0 {
            ellipsize(s.track_artist_str(), 28, &mut ab)
        } else {
            ""
        };
        step(b, flush, |b| b.text(self.lbl_artist, artist))?;

        // Seek slider (0..1000). While the user is dragging we must not move the knob.
        if !s.seek_lock {
            let seek_val = if s.dur_sec > 0 {
                ((s.pos_sec as u32 * 1000) / s.dur_sec as u32).min(1000) as i32
            } else {
                0
            };
            step(b, flush, |b| {
                b.range(self.seek_slider, 0, 1000)?;
                b.value(self.seek_slider, seek_val, false)
            })?;
        }

        // "1:23 / 3:45"
        let mut tbuf = [0u8; 20];
        let mut tmp = [0u8; 8];
        let pos_n = fmt_time(&mut tmp, s.pos_sec);
        tbuf[..pos_n].copy_from_slice(&tmp[..pos_n]);
        tbuf[pos_n..pos_n + 3].copy_from_slice(b" / ");
        let dur_n = fmt_time(&mut tmp, s.dur_sec);
        tbuf[pos_n + 3..pos_n + 3 + dur_n].copy_from_slice(&tmp[..dur_n]);
        let time_str = core::str::from_utf8(&tbuf[..pos_n + 3 + dur_n]).unwrap_or("0:00 / 0:00");
        step(b, flush, |b| b.text(self.lbl_time, time_str))?;

        // Play button: accent + pause glyph when playing.
        let play_txt = if s.playing { TXT_PAUSE } else { TXT_PLAY };
        step(b, flush, |b| {
            b.text(self.lbl_play, play_txt)?;
            b.style(self.btn_play, Prop::BgColor, 0, if s.playing { ACCENT } else { BG_PILL })
        })?;

        let vol_max = s.max_volume.max(1) as i32;
        let vol_val = s.volume.min(s.max_volume) as i32;
        step(b, flush, |b| {
            b.range(self.vol_slider, 0, vol_max)?;
            b.value(self.vol_slider, vol_val, false)
        })?;

        Ok(())
    }

    fn update_anc(
        &self,
        b: &mut Batch,
        s: &BudsState,
        flush: &mut impl FnMut(&mut Batch) -> Result<(), LvError>,
    ) -> Result<(), LvError> {
        let mode_btns = [
            (self.btn_anc, s.anc.is_anc(), ACCENT),
            (self.btn_transp, s.anc == AncMode::Transparency, ACCENT_BLUE),
            (self.btn_off, s.anc == AncMode::Off, 0x52AB),
        ];
        for (btn, active, on_color) in mode_btns {
            step(b, flush, |b| {
                b.style(btn, Prop::BgColor, 0, if active { on_color } else { BG_PILL })
            })?;
        }

        let show_lvl = s.anc.is_anc();
        step(b, flush, |b| {
            b.flags(
                self.anc_lvl_row,
                if show_lvl { &[] } else { &[Flag::Hidden] },
                if show_lvl { &[Flag::Hidden] } else { &[] },
            )
        })?;

        if show_lvl {
            let lvl_btns = [
                (self.btn_adapt, s.anc == AncMode::AncAdaptive),
                (self.btn_high, s.anc == AncMode::AncHigh),
                (self.btn_mid, s.anc == AncMode::AncMid),
                (self.btn_low, s.anc == AncMode::AncLow),
            ];
            for (btn, active) in lvl_btns {
                step(b, flush, |b| {
                    b.style(btn, Prop::BgColor, 0, if active { ACCENT } else { BG_PILL })
                })?;
            }
        }

        // Connection / battery status line.
        let mut bat = [0u8; 32];
        let info = if !s.bridge_online {
            "Phone bridge offline"
        } else if !s.buds_connected {
            "Buds disconnected"
        } else {
            s.fmt_battery_line(&mut bat)
        };
        step(b, flush, |b| b.text(self.lbl_info, info))?;

        Ok(())
    }

    fn update_sound(
        &self,
        b: &mut Batch,
        s: &BudsState,
        flush: &mut impl FnMut(&mut Batch) -> Result<(), LvError>,
    ) -> Result<(), LvError> {
        let mut bass_buf = *b"Bass: 0/5";
        bass_buf[6] = b'0' + s.bass.min(5);
        let bass_str = core::str::from_utf8(&bass_buf).unwrap_or("Bass");
        step(b, flush, |b| b.text(self.lbl_bass, bass_str))?;

        let mut eq_buf = [0u8; 16];
        eq_buf[..4].copy_from_slice(b"EQ: ");
        let en = s.eq.name().as_bytes();
        let copy = en.len().min(eq_buf.len() - 4);
        eq_buf[4..4 + copy].copy_from_slice(&en[..copy]);
        let eq_str = core::str::from_utf8(&eq_buf[..4 + copy]).unwrap_or("EQ");
        step(b, flush, |b| b.text(self.lbl_eq, eq_str))?;

        let tog = [
            (self.btn_lag, self.lbl_lag, s.low_latency, if s.low_latency { "Lag On" } else { "Lag Off" }),
            (self.btn_spatial, self.lbl_spatial, s.spatial, if s.spatial { "Spat On" } else { "Spat Off" }),
            (self.btn_inear, self.lbl_inear, s.in_ear, if s.in_ear { "Ear On" } else { "Ear Off" }),
        ];
        for (btn, lbl, on, txt) in tog {
            step(b, flush, |b| {
                b.style(btn, Prop::BgColor, 0, if on { ACCENT } else { BG_PILL })?;
                b.text(lbl, txt)
            })?;
        }

        let ring_btns = [
            (self.btn_ring_l, (s.ring_mask & 1) != 0),
            (self.btn_ring_r, (s.ring_mask & 2) != 0),
        ];
        for (btn, on) in ring_btns {
            step(b, flush, |b| {
                b.style(btn, Prop::BgColor, 0, if on { ACCENT } else { BG_PILL })
            })?;
        }

        Ok(())
    }
}

#[cfg(test)]
mod tests {
    extern crate std;
    use super::*;
    use cmf_wp2_app::lv::BUF;
    use std::boxed::Box;
    use wp2_core::lvcmd::{self, Table};

    const FONTS: u8 = (1 << FONT_LG) | (1 << FONT_MD) | (1 << FONT_SM);

    fn validate_and_apply(b: &mut Batch, table: &mut Table) -> Result<(), LvError> {
        lvcmd::validate(b.bytes(), table, FONTS).expect("lvcmd validate");
        for record in lvcmd::records(b.bytes()) {
            lvcmd::apply(table, &record.unwrap());
        }
        b.clear();
        Ok(())
    }

    #[test]
    fn ellipsize_cuts_on_char_boundary() {
        let mut buf = [0u8; 80];
        assert_eq!(ellipsize("short", 24, &mut buf), "short");
        let mut buf = [0u8; 80];
        assert_eq!(ellipsize("abcdefghij", 4, &mut buf), "abcd...");
        let mut buf = [0u8; 80];
        assert_eq!(ellipsize("ééééé", 2, &mut buf), "éé...");
    }

    #[test]
    fn fmt_time_caps_and_formats() {
        let mut t = [0u8; 8];
        let n = fmt_time(&mut t, 83);
        assert_eq!(&t[..n], b"1:23");
        let n = fmt_time(&mut t, u16::MAX);
        assert_eq!(&t[..n], b"99:59");
    }

    #[test]
    fn screen_build_and_update_pass_lvcmd_validator() {
        let mut s = BudsState::new();
        s.apply_msg(b"!state 1 5 95 90 70");
        let mut batch = Batch::with_buf(Box::leak(Box::new([0; BUF])));
        load_fonts(&mut batch).unwrap();
        assert_eq!(lvcmd::validate(batch.bytes(), &Table::new(), FONTS), Ok(()));
        batch.clear();

        let table = core::cell::RefCell::new(Table::new());
        let scr = Screen::build(
            &mut batch,
            &s,
            &mut |b| validate_and_apply(b, &mut table.borrow_mut()),
        )
        .unwrap();

        assert_eq!(scr.action_for(scr.btn_anc.0, 0, &s), Some(Action::AncMode(AncMode::AncAdaptive)));
        assert_eq!(scr.action_for(scr.btn_prev.0, 0, &s), Some(Action::Prev));
        assert_eq!(scr.action_for(scr.btn_next.0, 0, &s), Some(Action::Next));
        assert_eq!(scr.action_for(scr.btn_play.0, 0, &s), Some(Action::PlayPause));
        assert_eq!(scr.action_for(scr.btn_vol_down.0, 0, &s), Some(Action::VolDown));
        assert_eq!(scr.action_for(scr.btn_vol_up.0, 0, &s), Some(Action::VolUp));
        assert_eq!(scr.action_for(scr.btn_ring_l.0, 0, &s), Some(Action::FindLeft));

        s.set_anc(AncMode::AncHigh);
        s.playing = true;
        s.media_active = true;
        s.pos_sec = 42;
        s.dur_sec = 180;
        s.volume = 8;
        s.max_volume = 15;
        scr.update(&mut batch, &s, &mut |b| validate_and_apply(b, &mut table.borrow_mut())).unwrap();
        validate_and_apply(&mut batch, &mut table.borrow_mut()).unwrap();
    }

    #[test]
    fn seek_slider_action_maps_to_seconds() {
        let mut s = BudsState::new();
        s.dur_sec = 200;
        let mut batch = Batch::with_buf(Box::leak(Box::new([0; BUF])));
        load_fonts(&mut batch).unwrap();
        batch.clear();
        let mut table = Table::new();
        let scr = Screen::build(
            &mut batch,
            &s,
            &mut |b| validate_and_apply(b, &mut table),
        )
        .unwrap();
        let act = scr.action_for(scr.seek_slider.0, 500, &s);
        assert_eq!(act, Some(Action::SeekChanged(100)));
    }

    #[test]
    fn anc_strength_row_visibility() {
        let mut s = BudsState::new();
        s.set_anc(AncMode::AncHigh);
        let mut batch = Batch::with_buf(Box::leak(Box::new([0; BUF])));
        load_fonts(&mut batch).unwrap();
        batch.clear();
        let mut table = Table::new();
        let scr = Screen::build(&mut batch, &s, &mut |b| validate_and_apply(b, &mut table)).unwrap();
        s.set_anc(AncMode::Off);
        scr.update(&mut batch, &s, &mut |b| validate_and_apply(b, &mut table)).unwrap();
        validate_and_apply(&mut batch, &mut table).unwrap();
    }

    #[test]
    fn long_title_and_seek_lock_update_ok() {
        let mut s = BudsState::new();
        let mut batch = Batch::with_buf(Box::leak(Box::new([0; BUF])));
        load_fonts(&mut batch).unwrap();
        batch.clear();
        let mut table = Table::new();
        let scr = Screen::build(&mut batch, &s, &mut |b| validate_and_apply(b, &mut table)).unwrap();
        s.media_active = true;
        s.track_title[..TRACK_LONG.len()].copy_from_slice(TRACK_LONG);
        s.title_len = TRACK_LONG.len() as u8;
        s.seek_lock = true;
        scr.update(&mut batch, &s, &mut |b| validate_and_apply(b, &mut table)).unwrap();
        validate_and_apply(&mut batch, &mut table).unwrap();
    }

    const TRACK_LONG: &[u8] = b"A Very Long Track Title That Will Not Fit Here";
}
