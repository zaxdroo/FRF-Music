package com.frf.music;

import android.view.Surface;

/**
 * Pure JNI bridge between the lean Android Java shell and libfrf_music_android.so.
 *
 * All UI rendering (egui software backend -> ANativeWindow RGBA_8888), audio playback
 * (AAudio + pure-Rust Symphonia/DSP), networking (YouTube Music / LRCLIB / covers),
 * and library persistence live in Rust. Java owns only Android platform integration
 * (Activity/SurfaceView/IME/Insets, PlaybackService/MediaSession/AudioFocus/Widget,
 * AlarmManager, SAF pickers, Share/Clipboard/FileProvider).
 */
public final class RustBridge {

    public static final int TOUCH_DOWN = 0;
    public static final int TOUCH_UP = 1;
    public static final int TOUCH_MOVE = 2;
    public static final int TOUCH_CANCEL = 3;
    public static final int TOUCH_POINTER_DOWN = 4;
    public static final int TOUCH_POINTER_UP = 5;

    public static final int LIFECYCLE_RESUME = 0;
    public static final int LIFECYCLE_PAUSE = 1;
    public static final int LIFECYCLE_LOW_MEMORY = 2;
    public static final int LIFECYCLE_DESTROY = 3;

    private static volatile boolean libraryLoaded = false;
    private static volatile boolean initialized = false;
    private static volatile Throwable loadError = null;

    static {
        try {
            System.loadLibrary("frf_music_android");
            libraryLoaded = true;
        } catch (Throwable t) {
            loadError = t;
            android.util.Log.e("FRFRustBridge", "Failed to load libfrf_music_android.so", t);
        }
    }

    private RustBridge() {}

    public static boolean isLoaded() {
        return libraryLoaded;
    }

    public static Throwable getLoadError() {
        return loadError;
    }

    public static boolean isInitialized() {
        return initialized;
    }

    /** Idempotent native initialization; safe to call from Activity or Service startup. */
    public static synchronized boolean ensureInit(
            String dataDir, String cacheDir, String filesDir, float density) {
        if (!libraryLoaded) return false;
        if (!initialized) {
            nativeInit(
                    dataDir != null ? dataDir : "",
                    cacheDir != null ? cacheDir : "",
                    filesDir != null ? filesDir : "",
                    density > 0f ? density : 1.0f);
            initialized = true;
        }
        return true;
    }

    public static void safeDeliverEvent(String eventJson) {
        if (!libraryLoaded || !initialized || eventJson == null) return;
        try {
            nativeDeliverPlatformEvent(eventJson);
        } catch (Throwable t) {
            android.util.Log.w("FRFRustBridge", "nativeDeliverPlatformEvent failed: " + t);
        }
    }

    public static String safePollCommands() {
        if (!libraryLoaded || !initialized) return null;
        try {
            return nativePollPlatformCommands();
        } catch (Throwable t) {
            android.util.Log.w("FRFRustBridge", "nativePollPlatformCommands failed: " + t);
            return null;
        }
    }

    // ---- Native JNI symbols exported by libfrf_music_android.so ----

    public static native void nativeInit(
            String dataDir, String cacheDir, String filesDir, float density);

    public static native void nativeSurfaceCreated(Surface surface, int width, int height);

    public static native void nativeSurfaceChanged(Surface surface, int width, int height);

    public static native void nativeSurfaceDestroyed();

    public static native void nativeSetInsets(
            int topPx, int bottomPx, int leftPx, int rightPx, int imeBottomPx);

    public static native void nativeTouch(
            int action, int pointerId, float x, float y, long eventTimeMs);

    public static native void nativeTextInput(String text);

    public static native void nativeKeyEvent(int keyCode, boolean pressed);

    public static native boolean nativeOnBackPressed();

    public static native void nativeOnLifecycle(int state);

    public static native boolean nativeRenderFrame();

    public static native boolean nativeNeedsRepaint();

    public static native String nativePollPlatformCommands();

    public static native void nativeDeliverPlatformEvent(String eventJson);
}
