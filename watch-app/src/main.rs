#![cfg_attr(
    any(target_os = "none", wp2_sim),
    no_main,
    cfg_attr(target_os = "none", no_std)
)]

#[cfg_attr(not(any(target_os = "none", wp2_sim)), allow(dead_code))]
mod proto;
#[cfg_attr(not(any(target_os = "none", wp2_sim)), allow(dead_code))]
mod screen;

#[cfg(not(any(target_os = "none", wp2_sim)))]
fn main() {}

#[cfg(any(target_os = "none", wp2_sim))]
mod device {
    use crate::proto::{self, BudsState, MSG_HELLO, SAVE_LEN, media_op};
    use crate::screen::{Action, Screen, load_fonts};
    use cmf_wp2_app::lv::{Batch, Obj};
    use cmf_wp2_app::{
        Api, BUTTON, Column, LV, MEDIA, MEDIA_NEXT, MEDIA_PAUSE, MEDIA_PLAY, MEDIA_PREV,
        MEDIA_VOLUME_DOWN, MEDIA_VOLUME_UP, MESSAGE, MSG_MAX, PAUSE, RESUME,
    };
    use cmf_wp2_ui::haptic::{Motor, TICK};

    cmf_wp2_app::entry!(main);
    #[cfg(not(wp2_sim))]
    cmf_wp2_app::app_icon!();
    cmf_wp2_app::app_features!(cmf_wp2_app::WIDGET | cmf_wp2_app::PAGE);

    /// LV_EVENT_CLICKED native LVGL code (not the Ev enum registration value).
    const CLICKED: i16 = 7;
    /// LV_EVENT_VALUE_CHANGED native LVGL code.
    const VALUE_CHANGED: i16 = 28;
    const HELLO_RETRY_MS: u32 = 10_000;
    /// If the phone has been silent this long, send a hello to force a re-sync.
    const STALE_RESYNC_MS: u32 = 45_000;
    const ART_REQUEST_INTERVAL_MS: u32 = 3_000;
    /// Minimum gap between CB1K seek frames while dragging.
    const SEEK_SEND_MS: u32 = 250;
    /// After the last drag event, keep the user's seek position this long so a
    /// status frame carrying the old position does not snap the knob back.
    const SEEK_HOLD_MS: u32 = 2_000;

    fn elapsed(now: u32, since: u32, ms: u32) -> bool {
        now.wrapping_sub(since) >= ms
    }

    /// Persist only when the saved blob really changed. Previously every status frame
    /// (including the once-per-second playback position tick) rewrote NAND.
    fn save_if_changed(api: &Api, s: &BudsState, last: &mut [u8; SAVE_LEN]) {
        let blob = s.encode_save();
        if blob != *last {
            let _ = api.save(&blob);
            *last = blob;
        }
    }

    /// Bump the sequence number, build a frame and send it, storing the return code.
    fn tx<T: AsRef<[u8]>>(api: &Api, seq: &mut u8, rc: &mut i32, build: impl FnOnce(u8) -> T) {
        *seq = seq.wrapping_add(1);
        let frame = build(*seq);
        *rc = api.send(frame.as_ref());
    }

    fn update_widget(api: &Api, s: &BudsState) {
        let mut l_buf = [0u8; 5];
        let mut r_buf = [0u8; 5];
        let l_len = proto::push_pct_opt(&mut l_buf, s.bat_left);
        let r_len = proto::push_pct_opt(&mut r_buf, s.bat_right);
        let l_str = core::str::from_utf8(&l_buf[..l_len]).unwrap_or("--");
        let r_str = core::str::from_utf8(&r_buf[..r_len]).unwrap_or("--");
        let cols = [
            Column {
                caption: "Mode",
                icon: Some(s.anc.widget_icon()),
                value: s.anc.short_label(),
            },
            Column {
                caption: "Left",
                icon: Some(3),
                value: l_str,
            },
            Column {
                caption: "Right",
                icon: Some(3),
                value: r_str,
            },
        ];
        if api.widget_columns(&cols) == -22 {
            let mut val_buf = [0u8; 40];
            let val = s.fmt_widget_value(&mut val_buf);
            let _ = api.widget("CMF Buds 2+", val);
        }
    }

    fn main(api: &'static Api) -> i32 {
        let Some(lv) = api.lv() else { return -95 };
        let Some(mut batch) = Batch::new() else { return 6 };
        if load_fonts(&mut batch).and_then(|_| batch.submit(&lv)).is_err() {
            return 1;
        }

        let mut state = BudsState::new();
        let mut stored = [0u8; SAVE_LEN];
        let n = api.load(&mut stored);
        if n > 0 {
            state.load_save(&stored[..n as usize]);
        }
        let mut last_saved = state.encode_save();

        let mut flush = |b: &mut Batch| b.submit(&lv);
        let scr = match Screen::build(&mut batch, &state, &mut flush) {
            Ok(s) => s,
            Err(_) => return 2,
        };

        let mut motor = Motor::new(api);
        let mut pager = scr.pager;
        let mut seq = 0u8;
        let mut dirty = false;
        let mut last_hello = api.now();
        let mut last_rx = api.now();
        let mut last_art_req: u32 = 0;
        // Seek drag throttling
        let mut pending_seek: Option<u16> = None;
        let mut last_seek_tx = api.now().wrapping_sub(SEEK_SEND_MS);
        let mut last_seek_touch = api.now();
        let _ = api.send(MSG_HELLO);

        update_widget(api, &state);
        let mut last_widget_sig = state.widget_sig();

        loop {
            motor.update();
            let mut rx = [0u8; MSG_MAX];
            while let Some(msg) = api.recv(&mut rx) {
                last_rx = api.now();
                if state.apply_msg(msg) {
                    save_if_changed(api, &state, &mut last_saved);
                    dirty = true;
                }
            }

            let now = api.now();

            // Hello while the bridge is offline, or a re-sync if it has gone quiet.
            let stale = state.bridge_online && elapsed(now, last_rx, STALE_RESYNC_MS);
            if (!state.bridge_online && elapsed(now, last_hello, HELLO_RETRY_MS))
                || (stale && elapsed(now, last_hello, STALE_RESYNC_MS))
            {
                let _ = api.send(MSG_HELLO);
                last_hello = now;
            }

            // Artwork request if we have a gen but art is not ready
            if state.art_gen != 0
                && !state.art_ready
                && state.bridge_online
                && elapsed(now, last_art_req, ART_REQUEST_INTERVAL_MS)
            {
                let gen = state.art_gen;
                tx(api, &mut seq, &mut state.send_rc, |s| proto::cmd_art_request(s, gen));
                last_art_req = now;
            }

            // Flush a trailing seek position (the last drag event may have been throttled).
            if let Some(pos) = pending_seek {
                if elapsed(now, last_seek_tx, SEEK_SEND_MS) {
                    tx(api, &mut seq, &mut state.send_rc, |s| proto::cmd_seek(s, pos));
                    last_seek_tx = now;
                    pending_seek = None;
                }
            }
            // Release the seek lock a moment after the user stops dragging.
            if state.seek_lock && pending_seek.is_none() && elapsed(now, last_seek_touch, SEEK_HOLD_MS) {
                state.seek_lock = false;
                dirty = true;
            }

            if dirty {
                if scr.update(&mut batch, &state, &mut flush).and_then(|_| flush(&mut batch)).is_ok() {
                    dirty = false;
                }
                let sig = state.widget_sig();
                if sig != last_widget_sig {
                    update_widget(api, &state);
                    last_widget_sig = sig;
                }
            }

            let mut wait = motor.wait().map_or(250, |m| m.min(250));
            if pending_seek.is_some() || state.seek_lock {
                wait = wait.min(100);
            }
            let Some(e) = api.event(wait) else {
                continue;
            };
            match e.kind {
                BUTTON => {
                    motor.off();
                    return 0;
                }
                PAUSE => {
                    motor.off();
                    loop {
                        match api.event(u32::MAX).map(|ev| ev.kind) {
                            Some(BUTTON) => return 0,
                            Some(RESUME) => break,
                            _ => {}
                        }
                    }
                    let _ = api.send(MSG_HELLO);
                    last_hello = api.now();
                    dirty = true;
                }
                RESUME => {
                    let _ = api.send(MSG_HELLO);
                    last_hello = api.now();
                    dirty = true;
                }
                MESSAGE => {
                    dirty = true;
                }
                MEDIA => {
                    // Watch-OS media event. The phone's CB1= status frame is authoritative
                    // when the bridge is online, so only use this as the offline fallback.
                    if !state.bridge_online {
                        state.playing = e.x != 0;
                        state.media_available = e.y != 0;
                        dirty = true;
                    }
                }
                LV => {
                    if let Ok(Some(_)) = pager.event(&mut batch, &e) {
                        let _ = flush(&mut batch);
                    }

                    // Volume slider: send only when the integer step actually changes.
                    if e.y == VALUE_CHANGED && scr.is_vol_slider(e.x as u16) {
                        let vol = (e.delta as i32).max(0).min(state.max_volume as i32) as u8;
                        if vol != state.volume {
                            if state.bridge_online {
                                tx(api, &mut seq, &mut state.send_rc, |s| proto::cmd_set_volume(s, vol));
                            } else if vol > state.volume {
                                state.media_rc = api.media_key(MEDIA_VOLUME_UP);
                            } else {
                                state.media_rc = api.media_key(MEDIA_VOLUME_DOWN);
                            }
                            state.volume = vol;
                            dirty = true;
                        }
                        continue;
                    }

                    // Seek slider: throttle BLE frames, keep knob where the user put it.
                    if e.y == VALUE_CHANGED && Obj(e.x as u16) == scr.seek_slider {
                        let slider_val = (e.delta as i32).clamp(0, 1000);
                        let dur = state.dur_sec as i32;
                        let pos_sec = if dur > 0 { ((slider_val * dur) / 1000) as u16 } else { 0 };
                        state.pos_sec = pos_sec;
                        state.seek_lock = true;
                        last_seek_touch = api.now();
                        if elapsed(last_seek_touch, last_seek_tx, SEEK_SEND_MS) {
                            tx(api, &mut seq, &mut state.send_rc, |s| proto::cmd_seek(s, pos_sec));
                            last_seek_tx = last_seek_touch;
                            pending_seek = None;
                        } else {
                            pending_seek = Some(pos_sec);
                        }
                        // The slider already shows the new value; no relayout needed.
                        continue;
                    }

                    if e.y == CLICKED {
                        if let Some(act) = scr.action_for(e.x as u16, e.delta as i32, &state) {
                            motor.play(TICK);
                            // Media actions: when the phone bridge is online it is the single
                            // source of truth. The old code ALSO fired the watch's native media
                            // key, so the phone received two commands (play/pause toggled twice
                            // = nothing happened; next skipped two tracks). The native key is
                            // now used only as an offline fallback.
                            let online = state.bridge_online;
                            match act {
                                Action::AncMode(mode) => {
                                    state.set_anc(mode);
                                    save_if_changed(api, &state, &mut last_saved);
                                    tx(api, &mut seq, &mut state.send_rc, |s| proto::cmd_frame(b'A', s, mode as u8));
                                }
                                Action::PlayPause => {
                                    if online {
                                        tx(api, &mut seq, &mut state.send_rc, |s| proto::cmd_media(s, media_op::TOGGLE));
                                    } else {
                                        let cmd = if state.playing { MEDIA_PAUSE } else { MEDIA_PLAY };
                                        state.media_rc = api.media_key(cmd);
                                    }
                                    // Optimistic flip; the next CB1= status frame corrects it.
                                    state.playing = !state.playing;
                                }
                                Action::Prev => {
                                    if online {
                                        tx(api, &mut seq, &mut state.send_rc, |s| proto::cmd_media(s, media_op::PREV));
                                    } else {
                                        state.media_rc = api.media_key(MEDIA_PREV);
                                    }
                                }
                                Action::Next => {
                                    if online {
                                        tx(api, &mut seq, &mut state.send_rc, |s| proto::cmd_media(s, media_op::NEXT));
                                    } else {
                                        state.media_rc = api.media_key(MEDIA_NEXT);
                                    }
                                }
                                Action::VolDown => {
                                    let new_vol = state.volume.saturating_sub(1);
                                    if online {
                                        tx(api, &mut seq, &mut state.send_rc, |s| proto::cmd_set_volume(s, new_vol));
                                    } else {
                                        state.media_rc = api.media_key(MEDIA_VOLUME_DOWN);
                                    }
                                    state.volume = new_vol;
                                }
                                Action::VolUp => {
                                    let new_vol = state.volume.saturating_add(1).min(state.max_volume);
                                    if online {
                                        tx(api, &mut seq, &mut state.send_rc, |s| proto::cmd_set_volume(s, new_vol));
                                    } else {
                                        state.media_rc = api.media_key(MEDIA_VOLUME_UP);
                                    }
                                    state.volume = new_vol;
                                }
                                Action::SeekChanged(pos) => {
                                    tx(api, &mut seq, &mut state.send_rc, |s| proto::cmd_seek(s, pos));
                                    state.pos_sec = pos;
                                }
                                Action::BassDown => {
                                    state.bass = state.bass.saturating_sub(1);
                                    save_if_changed(api, &state, &mut last_saved);
                                    let v = state.bass;
                                    tx(api, &mut seq, &mut state.send_rc, |s| proto::cmd_frame(b'B', s, v));
                                }
                                Action::BassUp => {
                                    state.bass = (state.bass + 1).min(5);
                                    save_if_changed(api, &state, &mut last_saved);
                                    let v = state.bass;
                                    tx(api, &mut seq, &mut state.send_rc, |s| proto::cmd_frame(b'B', s, v));
                                }
                                Action::NextEq => {
                                    state.eq = state.eq.next();
                                    save_if_changed(api, &state, &mut last_saved);
                                    let v = state.eq as u8;
                                    tx(api, &mut seq, &mut state.send_rc, |s| proto::cmd_frame(b'E', s, v));
                                }
                                Action::ToggleLowLatency => {
                                    state.low_latency = !state.low_latency;
                                    save_if_changed(api, &state, &mut last_saved);
                                    let v = state.low_latency as u8;
                                    tx(api, &mut seq, &mut state.send_rc, |s| proto::cmd_frame(b'L', s, v));
                                }
                                Action::ToggleSpatial => {
                                    state.spatial = !state.spatial;
                                    save_if_changed(api, &state, &mut last_saved);
                                    let v = state.spatial as u8;
                                    tx(api, &mut seq, &mut state.send_rc, |s| proto::cmd_frame(b'S', s, v));
                                }
                                Action::ToggleInEar => {
                                    state.in_ear = !state.in_ear;
                                    save_if_changed(api, &state, &mut last_saved);
                                    let v = state.in_ear as u8;
                                    tx(api, &mut seq, &mut state.send_rc, |s| proto::cmd_frame(b'I', s, v));
                                }
                                Action::FindLeft => {
                                    state.ring_mask ^= 1;
                                    let v = state.ring_mask;
                                    tx(api, &mut seq, &mut state.send_rc, |s| proto::cmd_frame(b'F', s, v));
                                }
                                Action::FindRight => {
                                    state.ring_mask ^= 2;
                                    let v = state.ring_mask;
                                    tx(api, &mut seq, &mut state.send_rc, |s| proto::cmd_frame(b'F', s, v));
                                }
                                Action::FindStop => {
                                    state.ring_mask = 0;
                                    tx(api, &mut seq, &mut state.send_rc, |s| proto::cmd_frame(b'F', s, 0));
                                }
                            }
                            dirty = true;
                        }
                    }
                }
                _ => {}
            }
        }
    }
}
