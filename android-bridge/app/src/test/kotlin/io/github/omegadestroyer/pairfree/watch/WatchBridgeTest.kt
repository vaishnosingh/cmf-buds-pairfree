package io.github.omegadestroyer.pairfree.watch

import io.github.omegadestroyer.pairfree.protocol.Command
import io.github.omegadestroyer.pairfree.protocol.EarbudState
import io.github.omegadestroyer.pairfree.protocol.Setting
import io.github.omegadestroyer.pairfree.protocol.SettingGroup
import io.github.omegadestroyer.pairfree.protocol.SettingTab
import io.github.omegadestroyer.pairfree.protocol.Value
import kotlinx.coroutines.test.runTest
import org.junit.jupiter.api.Assertions.assertArrayEquals
import org.junit.jupiter.api.Assertions.assertEquals
import org.junit.jupiter.api.Assertions.assertNotNull
import org.junit.jupiter.api.Assertions.assertNull
import org.junit.jupiter.api.Assertions.assertTrue
import org.junit.jupiter.api.Test

class WatchBridgeTest {

    @Test
    fun frameCodecSealOpenAndChunkedReassembly() {
        val key = WatchFrameCodec.channelKey("00112233445566778899aabbccddeeff")!!
        val payload = byteArrayOf(0x01, 0x02, 0x43, 0x42, 0x31, 0x3D)
        val wire = WatchFrameCodec.frame(WatchCmd.EVENT, payload, key)

        val parser = WatchFrameCodec.FrameParser()
        val parsed = mutableListOf<WatchFrameCodec.RawFrame>()
        // Feed byte-by-byte preceded by garbage bytes (e.g. Nothing X frame fragment)
        parsed += parser.feed(byteArrayOf(0x00, 0x11))
        for (b in wire) {
            parsed += parser.feed(byteArrayOf(b))
        }
        assertEquals(1, parsed.size)
        assertEquals(WatchCmd.SYSTEM, parsed[0].c1)
        assertEquals(WatchCmd.EVENT, parsed[0].c2)
        assertArrayEquals(payload, WatchFrameCodec.open(key, parsed[0].body))

        val wrongKey = WatchFrameCodec.channelKey("ffeeddccbbaa99887766554433221100")!!
        assertNull(WatchFrameCodec.open(wrongKey, parsed[0].body))
    }

    @Test
    fun kSessionOpensReadsSecretAndExchangesMessages() = runTest {
        val secret = "00112233445566778899aabbccddeeff"
        val key = WatchFrameCodec.channelKey(secret)!!
        lateinit var notify: (String, ByteArray) -> Unit

        val fakeLink = object : WatchGattLink {
            val sentToWatch = mutableListOf<ByteArray>()
            override fun onNotify(handler: (String, ByteArray) -> Unit) {
                notify = handler
            }

            override suspend fun write(uuid: String, data: ByteArray) {
                if (uuid == WatchUuid.SHELL_WRITE) {
                    notify(WatchUuid.SHELL_NOTIFY, "GETSECRET:$secret,OK\r\n".toByteArray())
                } else if (uuid == WatchUuid.CMD_WRITE) {
                    val frames = WatchFrameCodec.FrameParser().feed(data)
                    for (f in frames) {
                        val plain = WatchFrameCodec.open(key, f.body)!!
                        when (f.c2) {
                            WatchCmd.PING -> {
                                val reply = WatchFrameCodec.frame(
                                    WatchCmd.PING or 0xA000,
                                    byteArrayOf(0, 1, 1),
                                    key,
                                )
                                notify(WatchUuid.CMD_NOTIFY, reply)
                            }
                            WatchCmd.MSG -> {
                                sentToWatch += plain.copyOfRange(1, plain.size)
                                val reply = WatchFrameCodec.frame(
                                    WatchCmd.MSG or 0xA000,
                                    byteArrayOf(0),
                                    key,
                                )
                                notify(WatchUuid.CMD_NOTIFY, reply)
                            }
                        }
                    }
                }
            }
        }

        val (session, gotSecret) = WatchKSession.open(fakeLink, secretHex = null, pollMs = null)
        assertEquals(secret, gotSecret)

        // Watch sends CB1? event to phone
        val ev = WatchFrameCodec.frame(
            WatchCmd.EVENT,
            byteArrayOf(1, 0) + "CB1?".toByteArray(),
            key,
        )
        notify(WatchUuid.CMD_NOTIFY, ev)
        val (slot, msg) = session.recvFrom(1000)
        assertEquals(0, slot)
        assertArrayEquals("CB1?".toByteArray(), msg)

        // Phone pushes 12-byte status back
        val status = byteArrayOf('C'.code.toByte(), 'B'.code.toByte(), '1'.code.toByte(), '='.code.toByte(), 7, 1, 5, 3, 2, 90, 85, 100)
        session.send(status)
        assertEquals(1, fakeLink.sentToWatch.size)
        assertArrayEquals(status, fakeLink.sentToWatch[0])
    }

    @Test
    fun parseAndEncodeBudsWatchProtocolMatchesRustApp() {
        assertEquals(BudsWatchProtocol.WatchCommand.Sync, BudsWatchProtocol.parseWatchMessage("CB1?".toByteArray()))
        assertEquals(
            BudsWatchProtocol.WatchCommand.SetAnc(9, BudsWatchProtocol.ANC_HIGH),
            BudsWatchProtocol.parseWatchMessage(byteArrayOf('C'.code.toByte(), 'B'.code.toByte(), '1'.code.toByte(), 'A'.code.toByte(), 9, 2)),
        )
        assertEquals(
            BudsWatchProtocol.WatchCommand.SetBass(4, 5),
            BudsWatchProtocol.parseWatchMessage(byteArrayOf('C'.code.toByte(), 'B'.code.toByte(), '1'.code.toByte(), 'B'.code.toByte(), 4, 5)),
        )
        assertEquals(
            BudsWatchProtocol.WatchCommand.SetEq(3, BudsWatchProtocol.EQ_VOCALS),
            BudsWatchProtocol.parseWatchMessage(byteArrayOf('C'.code.toByte(), 'B'.code.toByte(), '1'.code.toByte(), 'E'.code.toByte(), 3, 4)),
        )
        assertEquals(
            BudsWatchProtocol.WatchCommand.SetFindMask(2, 3),
            BudsWatchProtocol.parseWatchMessage(byteArrayOf('C'.code.toByte(), 'B'.code.toByte(), '1'.code.toByte(), 'F'.code.toByte(), 2, 3)),
        )

        val ancVal = Command.ANC_MODE.labels.entries.first { it.value == "anc" }.key
        val state = EarbudState(
            values = mapOf(
                Command.ANC_MODE to Value.Number(ancVal),
                Command.BATTERY_LEFT to Value.Number(88),
                Command.BATTERY_RIGHT to Value.Number(92),
                Command.BATTERY_CASE to Value.Number(100),
                Command.GAME_MODE to Value.Switch(true),
                Command.IN_EAR_DETECTION to Value.Switch(false),
                Command.FIND_LEFT to Value.Switch(true),
                Command.FIND_RIGHT to Value.Switch(false),
            ),
        )
        val groups = listOf(
            SettingGroup(
                "noise",
                SettingTab.HOME,
                listOf(Setting.Choice("noise_strength", "high", listOf("adaptive", "high", "mid", "low"))),
            ),
            SettingGroup(
                "sound",
                SettingTab.SOUND,
                listOf(
                    Setting.Toggle("bass_boost", true),
                    Setting.Level("bass_level", 4, 1, 5),
                    Setting.Toggle("spatial_audio", true),
                    Setting.Choice("dirac_eq", "dirac_rock", listOf("dirac_opteo", "dirac_rock", "dirac_pop")),
                ),
            ),
        )

        val encoded = BudsWatchProtocol.encodeStatus(seq = 17, budsConnected = true, state = state, groups = groups)
        // encodeStatus now emits a 22-byte extended frame (12 legacy + 10 media fields)
        assertEquals(22, encoded.size)
        assertEquals('C'.code.toByte(), encoded[0])
        assertEquals('B'.code.toByte(), encoded[1])
        assertEquals('1'.code.toByte(), encoded[2])
        assertEquals('='.code.toByte(), encoded[3])
        assertEquals(17, encoded[4].toInt() and 0xFF)
        // flags: connected(1) | low_lag(2) | spatial(4) | findL(16) = 23 (in_ear is false, no media)
        assertEquals(23, encoded[5].toInt() and 0xFF)
        assertEquals(BudsWatchProtocol.ANC_HIGH, encoded[6].toInt() and 0xFF)
        assertEquals(BudsWatchProtocol.EQ_ROCK, encoded[7].toInt() and 0xFF)
        assertEquals(4, encoded[8].toInt() and 0xFF)
        assertEquals(88, encoded[9].toInt() and 0xFF)
        assertEquals(92, encoded[10].toInt() and 0xFF)
        assertEquals(100, encoded[11].toInt() and 0xFF)
        // bytes 12-21: media fields (defaults: volume=0, maxVolume=0, pos=0, dur=0, artGen=0)
        for (i in 12..21) assertEquals(0, encoded[i].toInt() and 0xFF)

        assertNotNull(BudsWatchProtocol.describeCommand(BudsWatchProtocol.WatchCommand.Sync))
        assertTrue(BudsWatchProtocol.describeCommand(BudsWatchProtocol.WatchCommand.SetBass(0, 0)).contains("Off"))
    }
}
