package com.frf.music;

import android.content.Context;
import android.media.AudioDeviceCallback;
import android.media.AudioDeviceInfo;
import android.media.AudioManager;
import android.os.Build;
import android.os.Handler;
import android.os.Looper;

/**
 * Tracks the active audio output route (Bluetooth headset, USB DAC, wired
 * headphones, or phone speaker) so Rust can switch per-headphone EQ presets
 * automatically. Requires zero Bluetooth permissions.
 */
final class OutputDevices {

    static final class DeviceInfo {
        final String key;
        final String name;
        final String kind;

        DeviceInfo(String key, String name, String kind) {
            this.key = key;
            this.name = name;
            this.kind = kind;
        }
    }

    private final AudioManager audio;
    private AudioDeviceCallback callback;
    private String lastKey = "";

    OutputDevices(Context context) {
        audio = (AudioManager) context.getApplicationContext().getSystemService(Context.AUDIO_SERVICE);
    }

    DeviceInfo current() {
        String key = "speaker";
        String name = "Phone speaker";
        String kind = "speaker";
        if (audio != null) {
            AudioDeviceInfo best = null;
            int bestRank = 0;
            try {
                for (AudioDeviceInfo d : audio.getDevices(AudioManager.GET_DEVICES_OUTPUTS)) {
                    int rank = rankOf(d.getType());
                    if (rank > bestRank) {
                        best = d;
                        bestRank = rank;
                    }
                }
            } catch (Throwable ignored) {}
            if (best != null) {
                int type = best.getType();
                CharSequence product = best.getProductName();
                String label = product == null ? "" : product.toString().trim();
                if (isBluetooth(type)) {
                    kind = "bluetooth";
                    name = label.isEmpty() ? "Bluetooth headphones" : label;
                    key = "bt:" + name.toLowerCase();
                } else if (type == AudioDeviceInfo.TYPE_USB_HEADSET
                        || type == AudioDeviceInfo.TYPE_USB_DEVICE
                        || type == AudioDeviceInfo.TYPE_USB_ACCESSORY) {
                    kind = "usb";
                    name = label.isEmpty() ? "USB audio" : label;
                    key = "usb:" + name.toLowerCase();
                } else if (type == AudioDeviceInfo.TYPE_WIRED_HEADPHONES
                        || type == AudioDeviceInfo.TYPE_WIRED_HEADSET) {
                    kind = "wired";
                    name = "Wired headphones";
                    key = "wired";
                }
            }
        }
        return new DeviceInfo(key, name, kind);
    }

    void emitCurrent() {
        DeviceInfo info = current();
        lastKey = info.key;
        PlatformEvents.deliver(PlatformEvents.outputDeviceChanged(info.key, info.name, info.kind));
    }

    void listen() {
        if (audio == null || callback != null) return;
        lastKey = current().key;
        callback = new AudioDeviceCallback() {
            @Override
            public void onAudioDevicesAdded(AudioDeviceInfo[] added) {
                checkAndEmit();
            }

            @Override
            public void onAudioDevicesRemoved(AudioDeviceInfo[] removed) {
                checkAndEmit();
            }
        };
        try {
            audio.registerAudioDeviceCallback(callback, new Handler(Looper.getMainLooper()));
        } catch (Throwable ignored) {
            callback = null;
        }
    }

    private void checkAndEmit() {
        DeviceInfo info = current();
        if (!info.key.equals(lastKey)) {
            lastKey = info.key;
            PlatformEvents.deliver(PlatformEvents.outputDeviceChanged(info.key, info.name, info.kind));
        }
    }

    void stop() {
        if (audio != null && callback != null) {
            try {
                audio.unregisterAudioDeviceCallback(callback);
            } catch (Throwable ignored) {}
        }
        callback = null;
    }

    private static boolean isBluetooth(int type) {
        if (type == AudioDeviceInfo.TYPE_BLUETOOTH_A2DP || type == AudioDeviceInfo.TYPE_BLUETOOTH_SCO) {
            return true;
        }
        return Build.VERSION.SDK_INT >= Build.VERSION_CODES.S
                && (type == AudioDeviceInfo.TYPE_BLE_HEADSET || type == AudioDeviceInfo.TYPE_BLE_SPEAKER);
    }

    private static int rankOf(int type) {
        if (isBluetooth(type)) return 4;
        if (type == AudioDeviceInfo.TYPE_USB_HEADSET
                || type == AudioDeviceInfo.TYPE_USB_DEVICE
                || type == AudioDeviceInfo.TYPE_USB_ACCESSORY) return 3;
        if (type == AudioDeviceInfo.TYPE_WIRED_HEADPHONES
                || type == AudioDeviceInfo.TYPE_WIRED_HEADSET) return 2;
        return 0;
    }
}
