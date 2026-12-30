package com.frf.music;

import android.content.Context;
import android.content.Intent;
import android.net.Uri;
import android.os.Build;
import android.provider.Settings;
import android.util.Log;
import org.json.JSONArray;
import org.json.JSONObject;

/**
 * Polls Rust -> Java platform commands via RustBridge.nativePollPlatformCommands()
 * and executes each command cleanly. Non-UI commands (MediaSession, AlarmManager,
 * AudioFocus, OutputDevices) work even while MainActivity is backgrounded.
 */
final class CommandDispatcher {
    private static final String TAG = "FRFCommands";

    private CommandDispatcher() {}

    static void pollAndDispatch(Context context) {
        if (context == null || !RustBridge.isLoaded() || !RustBridge.isInitialized()) return;
        String raw = RustBridge.safePollCommands();
        if (raw == null || raw.isEmpty() || "[]".equals(raw)) return;
        dispatchJsonArray(context.getApplicationContext(), raw);
    }

    static int dispatchJsonArray(Context appCtx, String jsonArrayStr) {
        int handled = 0;
        try {
            JSONArray arr = new JSONArray(jsonArrayStr);
            for (int i = 0; i < arr.length(); i++) {
                JSONObject cmd = arr.optJSONObject(i);
                if (cmd != null) {
                    dispatchOne(appCtx, cmd);
                    handled++;
                }
            }
        } catch (Throwable t) {
            Log.w(TAG, "Failed to parse platform commands: " + t);
        }
        return handled;
    }

    static void dispatchOne(Context appCtx, JSONObject obj) {
        String cmd = obj.optString("cmd", "");
        if (cmd.isEmpty()) return;
        MainActivity activity = MainActivity.getInstance();

        switch (cmd) {
            // ---- Background-safe Media, Alarm, & Audio Focus commands ----
            case "update_media_state":
                PlaybackService.startOrUpdate(appCtx, obj);
                break;

            case "stop_media_service":
                PlaybackService.stopServiceNow(appCtx);
                break;

            case "request_audio_focus":
                PlaybackService.requestFocusIfRunning();
                break;

            case "abandon_audio_focus":
                PlaybackService.abandonFocusIfRunning();
                break;

            case "schedule_alarm": {
                boolean enabled = obj.optBoolean("enabled", true);
                int hour = obj.optInt("hour", 7);
                int minute = obj.optInt("minute", 0);
                int daysMask = obj.optInt("days_mask", 0);
                int snoozeMin = obj.optInt("snooze_minutes", 10);
                AlarmScheduler.save(appCtx, enabled, hour, minute, daysMask, snoozeMin);
                if (enabled) {
                    AlarmScheduler.schedule(appCtx);
                } else {
                    AlarmScheduler.cancelAll(appCtx);
                }
                AlarmScheduler.emitState(appCtx);
                break;
            }

            case "cancel_alarm":
                AlarmScheduler.save(appCtx, false, 7, 0, 0, AlarmScheduler.getSnoozeMinutes(appCtx));
                AlarmScheduler.cancelAll(appCtx);
                AlarmScheduler.emitState(appCtx);
                break;

            case "snooze_alarm": {
                int mins = obj.optInt("minutes", AlarmScheduler.getSnoozeMinutes(appCtx));
                AlarmScheduler.cancelNotification(appCtx);
                AlarmScheduler.pendingLaunchAt = 0;
                AlarmScheduler.scheduleSnooze(appCtx, mins);
                break;
            }

            case "stop_alarm_ringing":
                AlarmScheduler.cancelNotification(appCtx);
                AlarmScheduler.pendingLaunchAt = 0;
                break;

            case "open_exact_alarm_settings":
                if (Build.VERSION.SDK_INT >= Build.VERSION_CODES.S) {
                    try {
                        Intent i = new Intent(
                                Settings.ACTION_REQUEST_SCHEDULE_EXACT_ALARM,
                                Uri.parse("package:" + appCtx.getPackageName()));
                        i.addFlags(Intent.FLAG_ACTIVITY_NEW_TASK);
                        appCtx.startActivity(i);
                    } catch (Throwable ignored) {}
                }
                break;

            case "query_alarm_state":
                AlarmScheduler.emitState(appCtx);
                break;

            case "query_output_device":
                new OutputDevices(appCtx).emitCurrent();
                break;

            // ---- Activity-bound UI, IME, Picker, Share & System commands ----
            case "show_ime":
                if (activity != null) {
                    activity.showIme(obj.optString("input_type", "text"));
                }
                break;

            case "hide_ime":
                if (activity != null) {
                    activity.hideIme();
                }
                break;

            case "set_clipboard":
                if (activity != null) {
                    activity.setClipboardText(obj.optString("text", ""));
                }
                break;

            case "get_clipboard":
                if (activity != null) {
                    activity.readClipboardText(obj.optString("request_id", ""));
                }
                break;

            case "share_text":
                if (activity != null) {
                    activity.shareText(obj.optString("title", "FRF Music"), obj.optString("text", ""));
                }
                break;

            case "share_image":
                if (activity != null) {
                    activity.shareImage(obj.optString("path", ""), obj.optString("title", "Share Lyric Card"));
                }
                break;

            case "install_apk":
                if (activity != null) {
                    activity.installApk(obj.optString("path", ""));
                }
                break;

            case "share_file":
                if (activity != null) {
                    activity.shareFile(
                            obj.optString("path", ""),
                            obj.optString("mime", "application/octet-stream"),
                            obj.optString("title", "Share"));
                }
                break;

            case "save_image_to_gallery":
                if (activity != null) {
                    activity.saveImageToGallery(
                            obj.optString("path", ""),
                            obj.optString("filename", "frf-lyric-card.png"));
                }
                break;

            case "open_url":
                if (activity != null) {
                    activity.openUrl(obj.optString("url", ""));
                } else {
                    openUrlFromContext(appCtx, obj.optString("url", ""));
                }
                break;

            case "pick_audio_files":
                if (activity != null) {
                    activity.launchPickAudioFiles(obj.optBoolean("multiple", true));
                }
                break;

            case "pick_audio_folder":
                if (activity != null) {
                    activity.launchPickAudioFolder();
                }
                break;

            case "pick_image":
                if (activity != null) {
                    activity.launchPickImage(
                            obj.optString("purpose", "wallpaper"),
                            obj.optString("target_id", ""));
                }
                break;

            case "pick_backup_json":
                if (activity != null) {
                    activity.launchPickBackupJson();
                }
                break;

            case "save_backup_json":
                if (activity != null) {
                    activity.launchSaveBackupJson(
                            obj.optString("filename", "frf-music-backup.json"),
                            obj.optString("json", "{}"));
                }
                break;

            case "pick_lrc_file":
                if (activity != null) {
                    activity.launchPickLrcFile(obj.optString("track_id", ""));
                }
                break;

            case "scan_device_audio":
                if (activity != null) {
                    activity.scanDeviceAudio();
                }
                break;

            case "keep_screen_on":
                if (activity != null) {
                    activity.setKeepScreenOn(obj.optBoolean("enabled", false));
                }
                break;

            case "haptic":
                if (activity != null) {
                    activity.performHaptic(obj.optString("kind", "tick"));
                }
                break;

            case "request_storage_permission":
                if (activity != null) {
                    activity.requestAudioPermission();
                }
                break;

            case "request_notification_permission":
                if (activity != null) {
                    activity.requestNotificationPermission();
                }
                break;

            case "set_status_bar_style":
                if (activity != null) {
                    activity.setStatusBarStyle(obj.optBoolean("light_icons", true));
                }
                break;

            case "minimize_app":
                if (activity != null) {
                    activity.moveTaskToBack(true);
                }
                break;

            default:
                Log.d(TAG, "Unknown platform command: " + cmd);
                break;
        }
    }

    private static void openUrlFromContext(Context ctx, String url) {
        if (url == null || url.isEmpty()) return;
        try {
            Intent i = new Intent(Intent.ACTION_VIEW, Uri.parse(url));
            i.addFlags(Intent.FLAG_ACTIVITY_NEW_TASK);
            ctx.startActivity(i);
        } catch (Throwable ignored) {}
    }
}
