package com.frf.music;

import android.app.NotificationChannel;
import android.app.NotificationManager;
import android.app.PendingIntent;
import android.content.BroadcastReceiver;
import android.content.Context;
import android.content.Intent;
import androidx.core.app.NotificationCompat;

/**
 * Handles alarm fire events and notification Stop / Snooze actions.
 * Uses a full-screen-intent notification so the alarm wakes the screen and
 * launches MainActivity over the lock screen on Android 10+.
 */
public class AlarmReceiver extends BroadcastReceiver {
    static final String CHANNEL_ID = "frf_alarm";

    @Override
    public void onReceive(Context context, Intent intent) {
        String action = intent != null ? intent.getAction() : null;
        if (action == null) return;
        NotificationManager nm = (NotificationManager) context.getSystemService(Context.NOTIFICATION_SERVICE);
        switch (action) {
            case AlarmScheduler.ACTION_FIRE:
                fire(context, nm, intent.getBooleanExtra(AlarmScheduler.EXTRA_SNOOZE, false));
                break;
            case AlarmScheduler.ACTION_STOP:
                if (nm != null) nm.cancel(AlarmScheduler.NOTIF_ID);
                AlarmScheduler.pendingLaunchAt = 0;
                PlatformEvents.deliver(PlatformEvents.alarmAction("stop"));
                break;
            case AlarmScheduler.ACTION_SNOOZE:
                if (nm != null) nm.cancel(AlarmScheduler.NOTIF_ID);
                AlarmScheduler.pendingLaunchAt = 0;
                AlarmScheduler.scheduleSnooze(context, AlarmScheduler.getSnoozeMinutes(context));
                PlatformEvents.deliver(PlatformEvents.alarmAction("snooze"));
                break;
            default:
                break;
        }
    }

    private void fire(Context context, NotificationManager nm, boolean snooze) {
        AlarmScheduler.afterFire(context, snooze);
        AlarmScheduler.pendingLaunchAt = System.currentTimeMillis();

        PendingIntent open = AlarmScheduler.openAppIntent(context, AlarmScheduler.REQ_MAIN);
        try {
            if (nm != null) {
                ensureChannel(nm);
                PendingIntent stop = PendingIntent.getBroadcast(
                        context,
                        1,
                        new Intent(context, AlarmReceiver.class).setAction(AlarmScheduler.ACTION_STOP),
                        PendingIntent.FLAG_UPDATE_CURRENT | PendingIntent.FLAG_IMMUTABLE);
                PendingIntent snz = PendingIntent.getBroadcast(
                        context,
                        2,
                        new Intent(context, AlarmReceiver.class).setAction(AlarmScheduler.ACTION_SNOOZE),
                        PendingIntent.FLAG_UPDATE_CURRENT | PendingIntent.FLAG_IMMUTABLE);

                NotificationCompat.Builder b = new NotificationCompat.Builder(context, CHANNEL_ID)
                        .setSmallIcon(R.drawable.ic_stat_music)
                        .setContentTitle("FRF Music Alarm")
                        .setContentText("Tap to open FRF Music")
                        .setCategory(NotificationCompat.CATEGORY_ALARM)
                        .setPriority(NotificationCompat.PRIORITY_MAX)
                        .setVisibility(NotificationCompat.VISIBILITY_PUBLIC)
                        .setOngoing(true)
                        .setAutoCancel(false)
                        .setContentIntent(open)
                        .setFullScreenIntent(open, true)
                        .addAction(0, "Snooze", snz)
                        .addAction(0, "Stop", stop);
                nm.notify(AlarmScheduler.NOTIF_ID, b.build());
            }
        } catch (Throwable ignored) {}

        // Also attempt direct launch when the app is visible or exempt.
        try {
            Intent i = new Intent(context, MainActivity.class);
            i.setFlags(Intent.FLAG_ACTIVITY_NEW_TASK | Intent.FLAG_ACTIVITY_SINGLE_TOP);
            i.putExtra(AlarmScheduler.EXTRA_ALARM, true);
            i.putExtra(AlarmScheduler.EXTRA_SNOOZE, snooze);
            context.startActivity(i);
        } catch (Throwable ignored) {}

        // Notify Rust immediately if the process is already alive.
        PlatformEvents.deliver(PlatformEvents.alarmFired(snooze));
        AlarmScheduler.emitState(context);
    }

    private static void ensureChannel(NotificationManager nm) {
        if (nm.getNotificationChannel(CHANNEL_ID) != null) return;
        NotificationChannel ch = new NotificationChannel(CHANNEL_ID, "Alarm", NotificationManager.IMPORTANCE_HIGH);
        ch.setDescription("Music alarm");
        ch.setSound(null, null); // Music playback provides the alarm sound.
        ch.enableVibration(true);
        ch.setLockscreenVisibility(android.app.Notification.VISIBILITY_PUBLIC);
        nm.createNotificationChannel(ch);
    }
}
