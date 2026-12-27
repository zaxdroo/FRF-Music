package com.frf.music;

import android.content.Context;
import android.graphics.PixelFormat;
import android.os.Handler;
import android.os.Looper;
import android.text.InputType;
import android.view.Choreographer;
import android.view.KeyEvent;
import android.view.MotionEvent;
import android.view.SurfaceHolder;
import android.view.SurfaceView;
import android.view.inputmethod.BaseInputConnection;
import android.view.inputmethod.EditorInfo;
import android.view.inputmethod.InputConnection;
import android.view.inputmethod.InputMethodManager;

/**
 * Full-screen native SurfaceView hosting Rust's ANativeWindow egui renderer.
 *
 * Responsibilities:
 * - Passes Surface lifecycle & dimensions to RustBridge (RGBA_8888)
 * - Drives an adaptive Choreographer vsync loop (60fps+ when animating, low-power idle polling when static)
 * - Forwards all multi-touch pointers and key events directly to Rust
 * - Implements Android soft-keyboard IME via InputConnection
 */
public class RustSurfaceView extends SurfaceView
        implements SurfaceHolder.Callback, Choreographer.FrameCallback {

    private static final long IDLE_HOUSEKEEPING_MS = 160L;

    private final Handler mainHandler = new Handler(Looper.getMainLooper());
    private boolean surfaceReady = false;
    private boolean resumed = false;
    private boolean frameScheduled = false;
    private boolean idlePollScheduled = false;
    private String imeInputType = "text";

    private final Runnable idleHousekeepingRunnable = new Runnable() {
        @Override
        public void run() {
            idlePollScheduled = false;
            if (!resumed || !surfaceReady || !RustBridge.isLoaded() || !RustBridge.isInitialized()) return;
            CommandDispatcher.pollAndDispatch(getContext());
            boolean dirty = false;
            try {
                dirty = RustBridge.nativeNeedsRepaint();
            } catch (Throwable ignored) {}
            if (dirty) {
                requestFrame();
            } else {
                scheduleIdlePoll();
            }
        }
    };

    public RustSurfaceView(Context context) {
        super(context);
        setFocusable(true);
        setFocusableInTouchMode(true);
        setClickable(true);
        getHolder().setFormat(PixelFormat.RGBA_8888);
        getHolder().addCallback(this);
    }

    public void onActivityResume() {
        resumed = true;
        requestFrame();
    }

    public void onActivityPause() {
        resumed = false;
        stopFrameLoop();
    }

    public void requestFrame() {
        if (!resumed || !surfaceReady || !RustBridge.isLoaded() || !RustBridge.isInitialized()) {
            return;
        }
        cancelIdlePoll();
        if (!frameScheduled) {
            frameScheduled = true;
            Choreographer.getInstance().postFrameCallback(this);
        }
    }

    private void stopFrameLoop() {
        if (frameScheduled) {
            Choreographer.getInstance().removeFrameCallback(this);
            frameScheduled = false;
        }
        cancelIdlePoll();
    }

    private void scheduleIdlePoll() {
        if (!resumed || !surfaceReady || idlePollScheduled) return;
        idlePollScheduled = true;
        mainHandler.postDelayed(idleHousekeepingRunnable, IDLE_HOUSEKEEPING_MS);
    }

    private void cancelIdlePoll() {
        if (idlePollScheduled) {
            mainHandler.removeCallbacks(idleHousekeepingRunnable);
            idlePollScheduled = false;
        }
    }

    @Override
    public void doFrame(long frameTimeNanos) {
        frameScheduled = false;
        if (!resumed || !surfaceReady || !RustBridge.isLoaded() || !RustBridge.isInitialized()) {
            return;
        }
        boolean keepAnimating = false;
        try {
            keepAnimating = RustBridge.nativeRenderFrame();
        } catch (Throwable t) {
            android.util.Log.e("FRFSurface", "nativeRenderFrame failed", t);
        }

        CommandDispatcher.pollAndDispatch(getContext());

        if (keepAnimating && resumed && surfaceReady) {
            frameScheduled = true;
            Choreographer.getInstance().postFrameCallback(this);
        } else {
            scheduleIdlePoll();
        }
    }

    // ---- SurfaceHolder.Callback ----

    @Override
    public void surfaceCreated(SurfaceHolder holder) {
        surfaceReady = true;
        if (RustBridge.isLoaded() && RustBridge.isInitialized()) {
            int w = getWidth();
            int h = getHeight();
            if (w <= 0) w = holder.getSurfaceFrame().width();
            if (h <= 0) h = holder.getSurfaceFrame().height();
            RustBridge.nativeSurfaceCreated(holder.getSurface(), Math.max(1, w), Math.max(1, h));
            requestFrame();
        }
    }

    @Override
    public void surfaceChanged(SurfaceHolder holder, int format, int width, int height) {
        surfaceReady = true;
        if (RustBridge.isLoaded() && RustBridge.isInitialized()) {
            RustBridge.nativeSurfaceChanged(
                    holder.getSurface(), Math.max(1, width), Math.max(1, height));
            requestFrame();
        }
    }

    @Override
    public void surfaceDestroyed(SurfaceHolder holder) {
        surfaceReady = false;
        stopFrameLoop();
        if (RustBridge.isLoaded() && RustBridge.isInitialized()) {
            RustBridge.nativeSurfaceDestroyed();
        }
    }

    // ---- Multi-Touch Input ----

    @Override
    public boolean onTouchEvent(MotionEvent ev) {
        if (!RustBridge.isLoaded() || !RustBridge.isInitialized()) {
            return super.onTouchEvent(ev);
        }
        final int masked = ev.getActionMasked();
        final long timeMs = ev.getEventTime();

        switch (masked) {
            case MotionEvent.ACTION_DOWN: {
                int idx = ev.getActionIndex();
                RustBridge.nativeTouch(
                        RustBridge.TOUCH_DOWN,
                        ev.getPointerId(idx),
                        ev.getX(idx),
                        ev.getY(idx),
                        timeMs);
                break;
            }
            case MotionEvent.ACTION_POINTER_DOWN: {
                int idx = ev.getActionIndex();
                RustBridge.nativeTouch(
                        RustBridge.TOUCH_POINTER_DOWN,
                        ev.getPointerId(idx),
                        ev.getX(idx),
                        ev.getY(idx),
                        timeMs);
                break;
            }
            case MotionEvent.ACTION_MOVE: {
                int count = ev.getPointerCount();
                for (int i = 0; i < count; i++) {
                    RustBridge.nativeTouch(
                            RustBridge.TOUCH_MOVE,
                            ev.getPointerId(i),
                            ev.getX(i),
                            ev.getY(i),
                            timeMs);
                }
                break;
            }
            case MotionEvent.ACTION_POINTER_UP: {
                int idx = ev.getActionIndex();
                RustBridge.nativeTouch(
                        RustBridge.TOUCH_POINTER_UP,
                        ev.getPointerId(idx),
                        ev.getX(idx),
                        ev.getY(idx),
                        timeMs);
                break;
            }
            case MotionEvent.ACTION_UP: {
                int idx = ev.getActionIndex();
                RustBridge.nativeTouch(
                        RustBridge.TOUCH_UP,
                        ev.getPointerId(idx),
                        ev.getX(idx),
                        ev.getY(idx),
                        timeMs);
                break;
            }
            case MotionEvent.ACTION_CANCEL: {
                int count = ev.getPointerCount();
                if (count > 0) {
                    RustBridge.nativeTouch(
                            RustBridge.TOUCH_CANCEL,
                            ev.getPointerId(0),
                            ev.getX(0),
                            ev.getY(0),
                            timeMs);
                } else {
                    RustBridge.nativeTouch(RustBridge.TOUCH_CANCEL, 0, 0f, 0f, timeMs);
                }
                break;
            }
            default:
                return super.onTouchEvent(ev);
        }

        requestFrame();
        return true;
    }

    // ---- Soft Keyboard IME & Hardware Keys ----

    public void showSoftKeyboard(String inputType) {
        String normalized = (inputType == null || inputType.isEmpty()) ? "text" : inputType;
        imeInputType = normalized;
        requestFocus();
        InputMethodManager imm =
                (InputMethodManager) getContext().getSystemService(Context.INPUT_METHOD_SERVICE);
        if (imm != null) {
            // A fresh connection, so nothing half-typed carries over from another box.
            imm.restartInput(this);
            imm.showSoftInput(this, InputMethodManager.SHOW_IMPLICIT);
        }
    }

    public void hideSoftKeyboard() {
        InputMethodManager imm =
                (InputMethodManager) getContext().getSystemService(Context.INPUT_METHOD_SERVICE);
        if (imm != null) {
            imm.hideSoftInputFromWindow(getWindowToken(), 0);
        }
    }

    @Override
    public boolean onCheckIsTextEditor() {
        return true;
    }

    @Override
    public InputConnection onCreateInputConnection(EditorInfo outAttrs) {
        outAttrs.imeOptions = EditorInfo.IME_FLAG_NO_EXTRACT_UI
                | EditorInfo.IME_FLAG_NO_FULLSCREEN
                | ("search".equals(imeInputType)
                        ? EditorInfo.IME_ACTION_SEARCH
                        : EditorInfo.IME_ACTION_DONE);

        switch (imeInputType) {
            case "number":
                outAttrs.inputType = InputType.TYPE_CLASS_NUMBER;
                break;
            case "url":
                outAttrs.inputType = InputType.TYPE_CLASS_TEXT | InputType.TYPE_TEXT_VARIATION_URI;
                break;
            case "search":
            default:
                outAttrs.inputType = InputType.TYPE_CLASS_TEXT | InputType.TYPE_TEXT_FLAG_NO_SUGGESTIONS;
                break;
        }

        return new BaseInputConnection(this, false) {
            // Keyboards send the word being typed as "composing" text and replace it on every
            // letter; only committing it at the end left the box empty. Rust gets the changes live.
            private String composing = "";

            private void replaceComposing(String next) {
                if (!RustBridge.isLoaded() || !RustBridge.isInitialized()) return;
                int same = 0;
                while (same < composing.length() && same < next.length()
                        && composing.charAt(same) == next.charAt(same)) {
                    same++;
                }
                // Never split a two-part character such as an emoji.
                if (same > 0 && Character.isHighSurrogate(composing.charAt(same - 1))) same--;
                int stale = composing.codePointCount(same, composing.length());
                for (int i = 0; i < stale; i++) {
                    RustBridge.nativeKeyEvent(KeyEvent.KEYCODE_DEL, true);
                    RustBridge.nativeKeyEvent(KeyEvent.KEYCODE_DEL, false);
                }
                if (next.length() > same) {
                    RustBridge.nativeTextInput(next.substring(same));
                }
                requestFrame();
            }

            @Override
            public boolean setComposingText(CharSequence text, int newCursorPosition) {
                String next = text == null ? "" : text.toString();
                replaceComposing(next);
                composing = next;
                return true;
            }

            @Override
            public boolean finishComposingText() {
                composing = "";
                return true;
            }

            @Override
            public boolean commitText(CharSequence text, int newCursorPosition) {
                replaceComposing(text == null ? "" : text.toString());
                composing = "";
                return true;
            }

            @Override
            public boolean deleteSurroundingText(int beforeLength, int afterLength) {
                if (RustBridge.isLoaded() && RustBridge.isInitialized()) {
                    int back = Math.min(beforeLength, 16);
                    for (int i = 0; i < back; i++) {
                        RustBridge.nativeKeyEvent(KeyEvent.KEYCODE_DEL, true);
                        RustBridge.nativeKeyEvent(KeyEvent.KEYCODE_DEL, false);
                    }
                    int fwd = Math.min(afterLength, 16);
                    for (int i = 0; i < fwd; i++) {
                        RustBridge.nativeKeyEvent(KeyEvent.KEYCODE_FORWARD_DEL, true);
                        RustBridge.nativeKeyEvent(KeyEvent.KEYCODE_FORWARD_DEL, false);
                    }
                    requestFrame();
                }
                return true;
            }

            @Override
            public boolean performEditorAction(int editorAction) {
                if (RustBridge.isLoaded() && RustBridge.isInitialized()) {
                    RustBridge.nativeKeyEvent(KeyEvent.KEYCODE_ENTER, true);
                    RustBridge.nativeKeyEvent(KeyEvent.KEYCODE_ENTER, false);
                    requestFrame();
                }
                return true;
            }

            @Override
            public boolean sendKeyEvent(KeyEvent event) {
                if (event != null && handleKey(event.getKeyCode(), event)) {
                    return true;
                }
                return super.sendKeyEvent(event);
            }
        };
    }

    @Override
    public boolean onKeyDown(int keyCode, KeyEvent event) {
        if (handleKey(keyCode, event)) return true;
        return super.onKeyDown(keyCode, event);
    }

    @Override
    public boolean onKeyUp(int keyCode, KeyEvent event) {
        if (handleKey(keyCode, event)) return true;
        return super.onKeyUp(keyCode, event);
    }

    private boolean handleKey(int keyCode, KeyEvent event) {
        if (!RustBridge.isLoaded() || !RustBridge.isInitialized()) return false;
        // Never intercept system volume or Back keys here (Back goes through OnBackPressedDispatcher).
        if (keyCode == KeyEvent.KEYCODE_VOLUME_UP
                || keyCode == KeyEvent.KEYCODE_VOLUME_DOWN
                || keyCode == KeyEvent.KEYCODE_VOLUME_MUTE
                || keyCode == KeyEvent.KEYCODE_BACK
                || keyCode == KeyEvent.KEYCODE_HOME
                || keyCode == KeyEvent.KEYCODE_POWER) {
            return false;
        }
        boolean pressed = event.getAction() == KeyEvent.ACTION_DOWN;
        if (pressed) {
            int uni = event.getUnicodeChar();
            if (uni != 0 && !Character.isISOControl(uni)) {
                RustBridge.nativeTextInput(new String(Character.toChars(uni)));
                requestFrame();
                return true;
            }
        }
        RustBridge.nativeKeyEvent(keyCode, pressed);
        requestFrame();
        return true;
    }
}
