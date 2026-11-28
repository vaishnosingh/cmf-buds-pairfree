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
    use cmf_wp2_app::lv::Batch;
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
    /// Request artwork refresh interval when art_gen is non-zero but art not ready.
    const ART_REQUEST_INTERVAL_MS: u32 = 3_000;

    fn save_state(api: &Api, s: &BudsState) {
        let blob = s.encode_save();
        let _ = api.save(&blob);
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
        let mut last_art_req: u32 = 0;
        let _ = api.send(MSG_HELLO);

        update_widget(api, &state);
        let mut last_widget_sig = state.widget_sig();

        loop {
            motor.update();
            let mut rx = [0u8; MSG_MAX];
            while let Some(msg) = api.recv(&mut rx) {
                if state.apply_msg(msg) {
                    save_state(api, &state);
                    dirty = true;
                }
            }

            let now = api.now();

            // Periodic hello if bridge has gone offline
            if !state.bridge_online && now.wrapping_sub(last_hello) >= HELLO_RETRY_MS {
                let _ = api.send(MSG_HELLO);
                last_hello = now;
            }

            // Artwork request if we have a gen but art is not ready
            if state.art_gen != 0
                && !state.art_ready
                && state.bridge_online
                && now.wrapping_sub(last_art_req) >= ART_REQUEST_INTERVAL_MS
            {
                seq = seq.wrapping_add(1);
                let _ = api.send(&proto::cmd_art_request(seq, state.art_gen));
                last_art_req = now;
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

            let wait = motor.wait().map_or(250, |m| m.min(250));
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
                    // MEDIA event from watch OS: e.x=1 means playing, e.y=1 means available.
                    // We also track this from the 22-byte CB1= frame; this is a secondary source.
                    state.playing = e.x != 0;
                    state.media_available = e.y != 0;
                    dirty = true;
                }
                LV => {
                    if let Ok(Some(_)) = pager.event(&mut batch, &e) {
                        let _ = flush(&mut batch);
                    }

                    // Volume slider (special: ValueChanged, not Clicked)
                    if e.y == VALUE_CHANGED && scr.is_vol_slider(e.x as u16) {
                        let vol = (e.delta as i32).max(0).min(state.max_volume as i32) as u8;
                        // Send CB1V to bridge so phone sets media volume
                        seq = seq.wrapping_add(1);
                        state.send_rc = api.send(&proto::cmd_set_volume(seq, vol));
                        // Also try native media volume key fallback (some loaders support it)
                        if vol > state.volume {
                            let _ = api.media_key(MEDIA_VOLUME_UP);
                        } else if vol < state.volume {
                            let _ = api.media_key(MEDIA_VOLUME_DOWN);
                        }
                        state.volume = vol;
                        dirty = true;
                        continue;
                    }

                    // Seek slider (ValueChanged)
                    if e.y == VALUE_CHANGED && Obj(e.x as u16) == scr.seek_slider {
                        let slider_val = e.delta as i32; // 0..1000
                        let dur = state.dur_sec as i32;
                        let pos_sec = if dur > 0 { ((slider_val * dur) / 1000) as u16 } else { 0 };
                        seq = seq.wrapping_add(1);
                        state.send_rc = api.send(&proto::cmd_seek(seq, pos_sec));
                        state.pos_sec = pos_sec;
                        dirty = true;
                        continue;
                    }

                    if e.y == CLICKED {
                        if let Some(act) = scr.action_for(e.x as u16, e.delta as i32, &state) {
                            motor.play(TICK);
                            match act {
                                Action::AncMode(mode) => {
                                    state.set_anc(mode);
                                    save_state(api, &state);
                                    seq = seq.wrapping_add(1);
                                    state.send_rc = api.send(&proto::cmd_frame(b'A', seq, mode as u8));
                                    dirty = true;
                                }
                                Action::PlayPause => {
                                    // Send via bridge (CB1M toggle)
                                    seq = seq.wrapping_add(1);
                                    state.send_rc = api.send(&proto::cmd_media(seq, media_op::TOGGLE));
                                    // Also fire native media key as fallback
                                    let cmd = if state.playing { MEDIA_PAUSE } else { MEDIA_PLAY };
                                    let _ = api.media_key(cmd);
                                    // Optimistically flip — confirmed/corrected by next CB1= status frame
                                    state.playing = !state.playing;
                                    dirty = true;
                                }
                                Action::Prev => {
                                    seq = seq.wrapping_add(1);
                                    state.send_rc = api.send(&proto::cmd_media(seq, media_op::PREV));
                                    let _ = api.media_key(MEDIA_PREV);
                                    dirty = true;
                                }
                                Action::Next => {
                                    seq = seq.wrapping_add(1);
                                    state.send_rc = api.send(&proto::cmd_media(seq, media_op::NEXT));
                                    let _ = api.media_key(MEDIA_NEXT);
                                    dirty = true;
                                }
                                Action::VolDown => {
                                    state.media_rc = api.media_key(MEDIA_VOLUME_DOWN);
                                    // Also send via bridge
                                    let new_vol = state.volume.saturating_sub(1);
                                    seq = seq.wrapping_add(1);
                                    state.send_rc = api.send(&proto::cmd_set_volume(seq, new_vol));
                                    dirty = true;
                                }
                                Action::VolUp => {
                                    state.media_rc = api.media_key(MEDIA_VOLUME_UP);
                                    let new_vol = (state.volume + 1).min(state.max_volume);
                                    seq = seq.wrapping_add(1);
                                    state.send_rc = api.send(&proto::cmd_set_volume(seq, new_vol));
                                    dirty = true;
                                }
                                Action::SeekChanged(pos) => {
                                    seq = seq.wrapping_add(1);
                                    state.send_rc = api.send(&proto::cmd_seek(seq, pos));
                                    state.pos_sec = pos;
                                    dirty = true;
                                }
                                Action::BassDown => {
                                    state.bass = state.bass.saturating_sub(1);
                                    save_state(api, &state);
                                    seq = seq.wrapping_add(1);
                                    state.send_rc = api.send(&proto::cmd_frame(b'B', seq, state.bass));
                                    dirty = true;
                                }
                                Action::BassUp => {
                                    state.bass = (state.bass + 1).min(5);
                                    save_state(api, &state);
                                    seq = seq.wrapping_add(1);
                                    state.send_rc = api.send(&proto::cmd_frame(b'B', seq, state.bass));
                                    dirty = true;
                                }
                                Action::NextEq => {
                                    state.eq = state.eq.next();
                                    save_state(api, &state);
                                    seq = seq.wrapping_add(1);
                                    state.send_rc = api.send(&proto::cmd_frame(b'E', seq, state.eq as u8));
                                    dirty = true;
                                }
                                Action::ToggleLowLatency => {
                                    state.low_latency = !state.low_latency;
                                    save_state(api, &state);
                                    seq = seq.wrapping_add(1);
                                    state.send_rc = api.send(&proto::cmd_frame(b'L', seq, state.low_latency as u8));
                                    dirty = true;
                                }
                                Action::ToggleSpatial => {
                                    state.spatial = !state.spatial;
                                    save_state(api, &state);
                                    seq = seq.wrapping_add(1);
                                    state.send_rc = api.send(&proto::cmd_frame(b'S', seq, state.spatial as u8));
                                    dirty = true;
                                }
                                Action::ToggleInEar => {
                                    state.in_ear = !state.in_ear;
                                    save_state(api, &state);
                                    seq = seq.wrapping_add(1);
                                    state.send_rc = api.send(&proto::cmd_frame(b'I', seq, state.in_ear as u8));
                                    dirty = true;
                                }
                                Action::FindLeft => {
                                    state.ring_mask ^= 1;
                                    seq = seq.wrapping_add(1);
                                    state.send_rc = api.send(&proto::cmd_frame(b'F', seq, state.ring_mask));
                                    dirty = true;
                                }
                                Action::FindRight => {
                                    state.ring_mask ^= 2;
                                    seq = seq.wrapping_add(1);
                                    state.send_rc = api.send(&proto::cmd_frame(b'F', seq, state.ring_mask));
                                    dirty = true;
                                }
                                Action::FindStop => {
                                    state.ring_mask = 0;
                                    seq = seq.wrapping_add(1);
                                    state.send_rc = api.send(&proto::cmd_frame(b'F', seq, 0));
                                    dirty = true;
                                }
                            }
                        }
                    }
                }
                _ => {}
            }
        }
    }

    // Allow Obj comparison in main.rs
    use cmf_wp2_app::lv::Obj;
}
