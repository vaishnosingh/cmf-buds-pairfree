# CMF Buds 2+ — Watch App & PairFree Android Bridge

Control your **CMF Buds 2 Plus** from your **CMF Watch Pro 2** using a custom watch app and an Android bridge.

## Repo Structure

```
watch-app/          CMF Watch Pro 2 app (Rust, wp2-apps SDK)
  src/
    main.rs         App entry point, event loop, BLE command dispatch
    screen.rs       3-page LVGL UI (Music / Noise Control / Sound & Buds)
    proto.rs        BLE protocol, state machine, unit tests
  build/
    cmf-buds.wp2app Compiled firmware ready to flash (slot 5)

android-bridge/     PairFree Android bridge (Kotlin/Gradle)
  app/src/          Bridge service, media controller, BLE protocol
  build/outputs/    Gradle build outputs

builds/
  PairFree-WatchBridge-debug.apk   Ready-to-install APK (debug)
```

## Watch App — Pages

| Page | Content |
|------|---------|
| **0 — Music** | Album art placeholder, track title/artist, seekbar + time, `<<` / `>` / `>>` transport, `−` volume `+` |
| **1 — Noise Control** | Large `ANC` / `Transp` / `Off` pills; `Adapt/High/Mid/Low` strength row (shown only in ANC mode) |
| **2 — Sound & Buds** | Ultra Bass, EQ preset, Low Latency / Spatial / In-Ear, Find My Buds L/R |

## BLE Protocol (Watch ↔ Phone)

### Phone → Watch
- `CB1=` (22 bytes) — full status: ANC, EQ, bass, battery, volume, seek position, art gen, playing flags
- `CB1T` — track title + artist
- `CB1P` — album art chunk (RGB332, 48×48)

### Watch → Phone
- `CB1?` — hello / re-sync
- `CB1M [seq, op]` — media key (0=toggle, 1=play, 2=pause, 3=prev, 4=next)
- `CB1V [seq, vol]` — set volume
- `CB1K [seq, pos_lo, pos_hi]` — seek
- `CB1A [seq, mode]` — set ANC mode
- `CB1R [seq, art_gen: u32le]` — request artwork

## Building

### Watch App
```bash
# Requires: Rust target thumbv7m-none-eabi, wp2-apps SDK, uv
cd vela-maps-workspace
PATH="/home/user/.cargo/bin:$PATH" uv run --locked --project .sdk/wp2-apps python scripts/store build cmf-buds
```

### Flash to Watch (slot 5)
```python
# Watch must be awake (apps list visible), BLE on
# See flash script in watch-app/build/
```

### Android APK
```bash
cd android-bridge
ANDROID_HOME=/path/to/Android/Sdk ./gradlew :app:assembleDebug
```

## Setup

1. Install `builds/PairFree-WatchBridge-debug.apk` on phone
2. Grant **Notification Listener** access (Settings → Notifications → Notification access → PairFree)
3. Pair watch to phone via Bluetooth
4. Open PairFree — bridge activates automatically
5. Flash `watch-app/build/cmf-buds.wp2app` to watch slot 5
6. Open the app on the watch → play music on phone
