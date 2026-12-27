package com.frf.music;

import android.app.AlarmManager;
import android.app.NotificationManager;
import android.app.PendingIntent;
import android.content.Context;
import android.content.Intent;
import android.content.SharedPreferences;
import android.os.Build;
import java.util.Calendar;

/**
 * Exact music alarm scheduling persisted in SharedPreferences so the alarm is
 * re-registered after reboot, app updates, or clock/timezone changes.
 * Uses AlarmManager.setAlarmClock() which fires reliably in Doze.
 */
public final class AlarmScheduler {
    static final String PREFS = "frf_alarm";
    static final String ACTION_FIRE = "com.frf.music.ALARM_FIRE";
    static final String ACTION_STOP = "com.frf.music.ALARM_STOP";
    static final String ACTION_SNOOZE = "com.frf.music.ALARM_SNOOZE";
    static final String EXTRA_ALARM = "frf_alarm";
    static final String EXTRA_SNOOZE = "frf_snooze";
    static final int REQ_MAIN = 7101;
    static final int REQ_SNOOZE = 7102;
    static final int REQ_SHOW = 7103;
    static final int NOTIF_ID = 7104;
    static final long LAUNCH_VALID_MS = 15 * 60 * 1000L;

    static volatile long pendingLaunchAt = 0;

    private AlarmScheduler() {}

    private static SharedPreferences prefs(Context c) {
        return c.getApplicationContext().getSharedPreferences(PREFS, Context.MODE_PRIVATE);
    }

    static void save(Context c, boolean enabled, int hour, int minute, int daysMask, int snoozeMinutes) {
        prefs(c).edit()
                .putBoolean("enabled", enabled)
                .putInt("hour", Math.max(0, Math.min(23, hour)))
                .putInt("minute", Math.max(0, Math.min(59, minute)))
                .putInt("days", daysMask & 0x7F)
                .putInt("snoozeMinutes", Math.max(1, snoozeMinutes))
                .apply();
    }

    static boolean isEnabled(Context c) {
        return prefs(c).getBoolean("enabled", false);
    }

    static int getSnoozeMinutes(Context c) {
        return prefs(c).getInt("snoozeMinutes", 10);
    }

    /** Pure calculation helper (unit-testable without Context). */
    static long computeNextOccurrence(long fromMs, boolean enabled, int hour, int minute, int daysMask) {
        if (!enabled) return 0;
        for (int add = 0; add <= 7; add++) {
            Calendar cal = Calendar.getInstance();
            cal.setTimeInMillis(fromMs);
            cal.add(Calendar.DAY_OF_YEAR, add);
            cal.set(Calendar.HOUR_OF_DAY, hour);
            cal.set(Calendar.MINUTE, minute);
            cal.set(Calendar.SECOND, 0);
            cal.set(Calendar.MILLISECOND, 0);
            if (cal.getTimeInMillis() <= fromMs) continue;
            int dow = cal.get(Calendar.DAY_OF_WEEK) - 1; // 0 = Sunday .. 6 = Saturday
            if (daysMask == 0 || (daysMask & (1 << dow)) != 0) {
                return cal.getTimeInMillis();
            }
        }
        return 0;
    }

    static long computeNext(Context c, long fromMs) {
        SharedPreferences p = prefs(c);
        return computeNextOccurrence(
                fromMs,
                p.getBoolean("enabled", false),
                p.getInt("hour", 7),
                p.getInt("minute", 0),
                p.getInt("days", 0));
    }

    static boolean canScheduleExact(Context c) {
        if (Build.VERSION.SDK_INT < Build.VERSION_CODES.S) return true;
        AlarmManager am = (AlarmManager) c.getSystemService(Context.ALARM_SERVICE);
        return am != null && am.canScheduleExactAlarms();
    }

    private static PendingIntent fireIntent(Context c, int req, boolean snooze) {
        Intent i = new Intent(c, AlarmReceiver.class);
        i.setAction(ACTION_FIRE);
        i.putExtra(EXTRA_SNOOZE, snooze);
        return PendingIntent.getBroadcast(
                c, req, i, PendingIntent.FLAG_UPDATE_CURRENT | PendingIntent.FLAG_IMMUTABLE);
    }

    static PendingIntent openAppIntent(Context c, int req) {
        Intent i = new Intent(c, MainActivity.class);
        i.setFlags(Intent.FLAG_ACTIVITY_NEW_TASK | Intent.FLAG_ACTIVITY_SINGLE_TOP);
        i.putExtra(EXTRA_ALARM, true);
        i.setAction(ACTION_FIRE);
        return PendingIntent.getActivity(
                c, req, i, PendingIntent.FLAG_UPDATE_CURRENT | PendingIntent.FLAG_IMMUTABLE);
    }

    private static void register(Context c, long at, int req, boolean snooze) {
        AlarmManager am = (AlarmManager) c.getSystemService(Context.ALARM_SERVICE);
        if (am == null) return;
        Intent show = new Intent(c, MainActivity.class);
        show.setFlags(Intent.FLAG_ACTIVITY_NEW_TASK);
        PendingIntent showPi = PendingIntent.getActivity(
                c, REQ_SHOW, show, PendingIntent.FLAG_UPDATE_CURRENT | PendingIntent.FLAG_IMMUTABLE);
        PendingIntent op = fireIntent(c, req, snooze);
        try {
            am.setAlarmClock(new AlarmManager.AlarmClockInfo(at, showPi), op);
        } catch (SecurityException e) {
            try {
                am.setAndAllowWhileIdle(AlarmManager.RTC_WAKEUP, at, op);
            } catch (Exception ignored) {}
        }
    }

    static long schedule(Context c) {
        cancelRegular(c);
        long at = computeNext(c, System.currentTimeMillis());
        if (at > 0) register(c, at, REQ_MAIN, false);
        return at;
    }

    static void scheduleSnooze(Context c, int minutes) {
        long at = System.currentTimeMillis() + Math.max(1, minutes) * 60_000L;
        prefs(c).edit().putLong("snoozeAt", at).apply();
        register(c, at, REQ_SNOOZE, true);
    }

    private static void cancelRegular(Context c) {
        AlarmManager am = (AlarmManager) c.getSystemService(Context.ALARM_SERVICE);
        if (am != null) am.cancel(fireIntent(c, REQ_MAIN, false));
    }

    static void cancelAll(Context c) {
        cancelRegular(c);
        AlarmManager am = (AlarmManager) c.getSystemService(Context.ALARM_SERVICE);
        if (am != null) am.cancel(fireIntent(c, REQ_SNOOZE, true));
        prefs(c).edit().remove("snoozeAt").apply();
        cancelNotification(c);
    }

    static void cancelNotification(Context c) {
        try {
            NotificationManager nm = (NotificationManager) c.getSystemService(Context.NOTIFICATION_SERVICE);
            if (nm != null) nm.cancel(NOTIF_ID);
        } catch (Throwable ignored) {}
    }

    static void restore(Context c) {
        SharedPreferences p = prefs(c);
        if (p.getBoolean("enabled", false)) schedule(c);
        long snoozeAt = p.getLong("snoozeAt", 0);
        if (snoozeAt > System.currentTimeMillis()) register(c, snoozeAt, REQ_SNOOZE, true);
    }

    static void afterFire(Context c, boolean wasSnooze) {
        SharedPreferences p = prefs(c);
        if (wasSnooze) {
            p.edit().remove("snoozeAt").apply();
            return;
        }
        if (p.getInt("days", 0) == 0) {
            p.edit().putBoolean("enabled", false).apply();
        } else {
            schedule(c);
        }
    }

    static void emitState(Context c) {
        PlatformEvents.deliver(PlatformEvents.alarmState(
                isEnabled(c),
                canScheduleExact(c),
                computeNext(c, System.currentTimeMillis())));
    }
}
