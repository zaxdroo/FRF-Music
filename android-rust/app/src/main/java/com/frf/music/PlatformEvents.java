package com.frf.music;

import android.util.Log;
import java.util.ArrayList;
import java.util.List;
import org.json.JSONArray;
import org.json.JSONObject;

/**
 * Formats Java -> Rust JSON platform events and queues early events until
 * RustBridge.ensureInit() has run.
 */
public final class PlatformEvents {
    private static final String TAG = "FRFEvents";
    private static final Object LOCK = new Object();
    private static final List<String> pending = new ArrayList<>();

    private PlatformEvents() {}

    /** Delivers a JSON event to Rust immediately if initialized, else queues it. */
    public static void deliver(JSONObject payload) {
        if (payload == null) return;
        deliverRaw(payload.toString());
    }

    public static void deliverRaw(String json) {
        if (json == null || json.isEmpty()) return;
        if (RustBridge.isLoaded() && RustBridge.isInitialized()) {
            RustBridge.safeDeliverEvent(json);
            MainActivity.requestRenderIfVisible();
        } else {
            synchronized (LOCK) {
                if (pending.size() < 128) {
                    pending.add(json);
                }
            }
        }
    }

    /** Flushes any events captured before RustBridge.ensureInit() completed. */
    public static void flushPending() {
        if (!RustBridge.isLoaded() || !RustBridge.isInitialized()) return;
        List<String> copy;
        synchronized (LOCK) {
            if (pending.isEmpty()) return;
            copy = new ArrayList<>(pending);
            pending.clear();
        }
        for (String ev : copy) {
            RustBridge.safeDeliverEvent(ev);
        }
        MainActivity.requestRenderIfVisible();
    }

    public static JSONObject mediaAction(String action) {
        JSONObject o = new JSONObject();
        try {
            o.put("event", "media_action");
            o.put("action", action);
        } catch (Exception e) {
            Log.w(TAG, "mediaAction json failed", e);
        }
        return o;
    }

    public static JSONObject mediaSeek(double positionSec) {
        JSONObject o = new JSONObject();
        try {
            o.put("event", "media_seek");
            o.put("position_sec", Math.max(0.0, positionSec));
        } catch (Exception e) {
            Log.w(TAG, "mediaSeek json failed", e);
        }
        return o;
    }

    public static JSONObject audioFocus(String state) {
        JSONObject o = new JSONObject();
        try {
            o.put("event", "audio_focus");
            o.put("state", state);
        } catch (Exception e) {
            Log.w(TAG, "audioFocus json failed", e);
        }
        return o;
    }

    public static JSONObject becomingNoisy() {
        JSONObject o = new JSONObject();
        try {
            o.put("event", "becoming_noisy");
        } catch (Exception e) {
            Log.w(TAG, "becomingNoisy json failed", e);
        }
        return o;
    }

    public static JSONObject outputDeviceChanged(String key, String name, String kind) {
        JSONObject o = new JSONObject();
        try {
            o.put("event", "output_device_changed");
            o.put("key", key != null ? key : "speaker");
            o.put("name", name != null ? name : "Phone speaker");
            o.put("kind", kind != null ? kind : "speaker");
        } catch (Exception e) {
            Log.w(TAG, "outputDeviceChanged json failed", e);
        }
        return o;
    }

    public static JSONObject networkState(boolean online, boolean metered, boolean wifi) {
        JSONObject o = new JSONObject();
        try {
            o.put("event", "network_state");
            o.put("online", online);
            o.put("metered", metered);
            o.put("wifi", wifi);
        } catch (Exception e) {
            Log.w(TAG, "networkState json failed", e);
        }
        return o;
    }

    public static JSONObject audioFilesEvent(String eventName, JSONArray files) {
        JSONObject o = new JSONObject();
        try {
            o.put("event", eventName);
            o.put("files", files != null ? files : new JSONArray());
        } catch (Exception e) {
            Log.w(TAG, "audioFilesEvent json failed", e);
        }
        return o;
    }

    public static JSONObject pickedImage(String purpose, String targetId, String path) {
        JSONObject o = new JSONObject();
        try {
            o.put("event", "picked_image");
            o.put("purpose", purpose != null ? purpose : "");
            o.put("target_id", targetId != null ? targetId : "");
            o.put("path", path != null ? path : "");
        } catch (Exception e) {
            Log.w(TAG, "pickedImage json failed", e);
        }
        return o;
    }

    public static JSONObject pickedBackupJson(String json) {
        JSONObject o = new JSONObject();
        try {
            o.put("event", "picked_backup_json");
            o.put("json", json != null ? json : "");
        } catch (Exception e) {
            Log.w(TAG, "pickedBackupJson json failed", e);
        }
        return o;
    }

    public static JSONObject backupSaved(boolean ok, String message) {
        JSONObject o = new JSONObject();
        try {
            o.put("event", "backup_saved");
            o.put("ok", ok);
            o.put("message", message != null ? message : "");
        } catch (Exception e) {
            Log.w(TAG, "backupSaved json failed", e);
        }
        return o;
    }

    public static JSONObject imageSaved(boolean ok, String message) {
        JSONObject o = new JSONObject();
        try {
            o.put("event", "image_saved");
            o.put("ok", ok);
            o.put("message", message != null ? message : "");
        } catch (Exception e) {
            Log.w(TAG, "imageSaved json failed", e);
        }
        return o;
    }

    public static JSONObject pickedLrcFile(String trackId, String text) {
        JSONObject o = new JSONObject();
        try {
            o.put("event", "picked_lrc_file");
            o.put("track_id", trackId != null ? trackId : "");
            o.put("text", text != null ? text : "");
        } catch (Exception e) {
            Log.w(TAG, "pickedLrcFile json failed", e);
        }
        return o;
    }

    public static JSONObject clipboardText(String requestId, String text) {
        JSONObject o = new JSONObject();
        try {
            o.put("event", "clipboard_text");
            o.put("request_id", requestId != null ? requestId : "");
            o.put("text", text != null ? text : "");
        } catch (Exception e) {
            Log.w(TAG, "clipboardText json failed", e);
        }
        return o;
    }

    public static JSONObject permissionResult(String permission, boolean granted) {
        JSONObject o = new JSONObject();
        try {
            o.put("event", "permission_result");
            o.put("permission", permission);
            o.put("granted", granted);
        } catch (Exception e) {
            Log.w(TAG, "permissionResult json failed", e);
        }
        return o;
    }

    public static JSONObject alarmFired(boolean snooze) {
        JSONObject o = new JSONObject();
        try {
            o.put("event", "alarm_fired");
            o.put("snooze", snooze);
        } catch (Exception e) {
            Log.w(TAG, "alarmFired json failed", e);
        }
        return o;
    }

    public static JSONObject alarmAction(String action) {
        JSONObject o = new JSONObject();
        try {
            o.put("event", "alarm_action");
            o.put("action", action);
        } catch (Exception e) {
            Log.w(TAG, "alarmAction json failed", e);
        }
        return o;
    }

    public static JSONObject alarmState(boolean enabled, boolean canScheduleExact, long nextAtMs) {
        JSONObject o = new JSONObject();
        try {
            o.put("event", "alarm_state");
            o.put("enabled", enabled);
            o.put("can_schedule_exact", canScheduleExact);
            o.put("next_at_ms", nextAtMs);
        } catch (Exception e) {
            Log.w(TAG, "alarmState json failed", e);
        }
        return o;
    }
}
