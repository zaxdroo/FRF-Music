package com.frf.music;

import android.content.BroadcastReceiver;
import android.content.Context;
import android.content.Intent;

/** Re-registers the music alarm after reboot, app update, or clock/timezone changes. */
public class AlarmBootReceiver extends BroadcastReceiver {
    @Override
    public void onReceive(Context context, Intent intent) {
        try {
            AlarmScheduler.restore(context);
        } catch (Throwable ignored) {}
    }
}
