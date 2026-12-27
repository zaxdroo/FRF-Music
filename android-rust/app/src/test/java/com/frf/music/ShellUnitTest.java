package com.frf.music;

import static org.junit.Assert.*;

import android.view.Surface;
import java.lang.reflect.Method;
import java.lang.reflect.Modifier;
import java.util.Calendar;
import org.json.JSONArray;
import org.json.JSONObject;
import org.junit.Test;

public class ShellUnitTest {

    @Test
    public void rustBridgeDeclaresExactJniContract() throws Exception {
        Class<?> cls = RustBridge.class;
        assertNative(cls, "nativeInit", void.class, String.class, String.class, String.class, float.class);
        assertNative(cls, "nativeSurfaceCreated", void.class, Surface.class, int.class, int.class);
        assertNative(cls, "nativeSurfaceChanged", void.class, Surface.class, int.class, int.class);
        assertNative(cls, "nativeSurfaceDestroyed", void.class);
        assertNative(cls, "nativeSetInsets", void.class, int.class, int.class, int.class, int.class, int.class);
        assertNative(cls, "nativeTouch", void.class, int.class, int.class, float.class, float.class, long.class);
        assertNative(cls, "nativeTextInput", void.class, String.class);
        assertNative(cls, "nativeKeyEvent", void.class, int.class, boolean.class);
        assertNative(cls, "nativeOnBackPressed", boolean.class);
        assertNative(cls, "nativeOnLifecycle", void.class, int.class);
        assertNative(cls, "nativeRenderFrame", boolean.class);
        assertNative(cls, "nativePollPlatformCommands", String.class);
        assertNative(cls, "nativeDeliverPlatformEvent", void.class, String.class);
    }

    private static void assertNative(
            Class<?> cls, String name, Class<?> ret, Class<?>... params) throws Exception {
        Method m = cls.getDeclaredMethod(name, params);
        int mods = m.getModifiers();
        assertTrue(name + " must be public", Modifier.isPublic(mods));
        assertTrue(name + " must be static", Modifier.isStatic(mods));
        assertTrue(name + " must be native", Modifier.isNative(mods));
        assertEquals(name + " return type", ret, m.getReturnType());
    }

    @Test
    public void platformEventsSchemaMatchesContract() throws Exception {
        JSONObject play = PlatformEvents.mediaAction("play");
        assertEquals("media_action", play.getString("event"));
        assertEquals("play", play.getString("action"));

        JSONObject seek = PlatformEvents.mediaSeek(42.5);
        assertEquals("media_seek", seek.getString("event"));
        assertEquals(42.5, seek.getDouble("position_sec"), 0.001);

        JSONObject focus = PlatformEvents.audioFocus("loss_transient_can_duck");
        assertEquals("audio_focus", focus.getString("event"));
        assertEquals("loss_transient_can_duck", focus.getString("state"));

        JSONObject noisy = PlatformEvents.becomingNoisy();
        assertEquals("becoming_noisy", noisy.getString("event"));

        JSONObject dev = PlatformEvents.outputDeviceChanged("bt:sony", "Sony XM5", "bluetooth");
        assertEquals("output_device_changed", dev.getString("event"));
        assertEquals("bt:sony", dev.getString("key"));
        assertEquals("bluetooth", dev.getString("kind"));

        JSONObject net = PlatformEvents.networkState(true, false, true);
        assertEquals("network_state", net.getString("event"));
        assertTrue(net.getBoolean("online"));
        assertFalse(net.getBoolean("metered"));
        assertTrue(net.getBoolean("wifi"));

        JSONObject alarm = PlatformEvents.alarmState(true, true, 123456789L);
        assertEquals("alarm_state", alarm.getString("event"));
        assertEquals(123456789L, alarm.getLong("next_at_ms"));

        JSONArray files = new JSONArray();
        files.put(new JSONObject().put("path", "/tmp/a.mp3").put("name", "a.mp3").put("mime", "audio/mpeg"));
        JSONObject incoming = PlatformEvents.audioFilesEvent("incoming_audio_files", files);
        assertEquals("incoming_audio_files", incoming.getString("event"));
        assertEquals(1, incoming.getJSONArray("files").length());
    }

    @Test
    public void alarmSchedulerComputesNextOccurrence() {
        Calendar base = Calendar.getInstance();
        base.set(2026, Calendar.NOVEMBER, 21, 8, 0, 0);
        base.set(Calendar.MILLISECOND, 0);
        long now = base.getTimeInMillis();

        // Disabled -> 0
        assertEquals(0L, AlarmScheduler.computeNextOccurrence(now, false, 9, 0, 0));

        // Same day later -> 9:30 today
        long laterToday = AlarmScheduler.computeNextOccurrence(now, true, 9, 30, 0);
        assertTrue(laterToday > now);
        Calendar c1 = Calendar.getInstance();
        c1.setTimeInMillis(laterToday);
        assertEquals(21, c1.get(Calendar.DAY_OF_MONTH));
        assertEquals(9, c1.get(Calendar.HOUR_OF_DAY));
        assertEquals(30, c1.get(Calendar.MINUTE));

        // Earlier time today -> tomorrow 7:00
        long tomorrow = AlarmScheduler.computeNextOccurrence(now, true, 7, 0, 0);
        Calendar c2 = Calendar.getInstance();
        c2.setTimeInMillis(tomorrow);
        assertEquals(22, c2.get(Calendar.DAY_OF_MONTH));
        assertEquals(7, c2.get(Calendar.HOUR_OF_DAY));

        // Specific weekday bitmask (Monday = bit 1)
        long monday = AlarmScheduler.computeNextOccurrence(now, true, 7, 15, 1 << 1);
        Calendar c3 = Calendar.getInstance();
        c3.setTimeInMillis(monday);
        assertEquals(Calendar.MONDAY, c3.get(Calendar.DAY_OF_WEEK));
        assertEquals(7, c3.get(Calendar.HOUR_OF_DAY));
        assertEquals(15, c3.get(Calendar.MINUTE));
    }

    @Test
    public void filenameAndAudioFilterHelpersWork() {
        assertEquals("my_song_1_.mp3", MainActivity.sanitizeFilename("my/song:1?.mp3"));
        assertTrue(MainActivity.isAudioFile("track.flac", null));
        assertTrue(MainActivity.isAudioFile("voice.opus", null));
        assertTrue(MainActivity.isAudioFile("unknown.bin", "audio/mpeg"));
        assertFalse(MainActivity.isAudioFile("cover.png", "image/png"));
    }
}
