package com.frf.music;

import android.Manifest;
import android.content.ClipData;
import android.content.ClipboardManager;
import android.content.ComponentCallbacks2;
import android.content.ContentUris;
import android.content.ContentValues;
import android.content.Context;
import android.content.Intent;
import android.content.pm.PackageManager;
import android.database.Cursor;
import android.net.ConnectivityManager;
import android.net.Network;
import android.net.NetworkCapabilities;
import android.net.Uri;
import android.os.Build;
import android.os.Bundle;
import android.os.Environment;
import android.os.Parcelable;
import android.provider.DocumentsContract;
import android.provider.MediaStore;
import android.provider.OpenableColumns;
import android.util.Log;
import android.view.HapticFeedbackConstants;
import android.view.WindowManager;
import androidx.activity.OnBackPressedCallback;
import androidx.activity.result.ActivityResultLauncher;
import androidx.activity.result.contract.ActivityResultContracts;
import androidx.appcompat.app.AppCompatActivity;
import androidx.core.content.ContextCompat;
import androidx.core.content.FileProvider;
import androidx.core.graphics.Insets;
import androidx.core.splashscreen.SplashScreen;
import androidx.core.view.ViewCompat;
import androidx.core.view.WindowCompat;
import androidx.core.view.WindowInsetsCompat;
import androidx.core.view.WindowInsetsControllerCompat;
import java.io.ByteArrayOutputStream;
import java.io.File;
import java.io.FileOutputStream;
import java.io.InputStream;
import java.io.OutputStream;
import java.nio.charset.StandardCharsets;
import java.util.ArrayList;
import java.util.List;
import java.util.Locale;
import org.json.JSONArray;
import org.json.JSONObject;

/**
 * Pure-Rust FRF Music Android host activity.
 * Zero WebView, zero Capacitor, zero ExoPlayer: hosts a single full-screen
 * RustSurfaceView (ANativeWindow + egui software backend) with full native
 * Android integration (edge-to-edge insets, IME, SAF pickers, MediaStore scan,
 * Share/FileProvider, Clipboard, Haptics, Alarm lock-screen wake, SEND/VIEW
 * audio intents, Connectivity & OutputDevice monitoring).
 */
public class MainActivity extends AppCompatActivity {

    private static final String TAG = "FRFMainActivity";

    private static volatile MainActivity activeInstance;
    private static volatile boolean foregroundVisible = false;

    private RustSurfaceView surfaceView;
    private OutputDevices outputDevices;
    private ConnectivityManager connectivityManager;
    private ConnectivityManager.NetworkCallback networkCallback;

    // Pending picker context
    private String pendingImagePurpose = "wallpaper";
    private String pendingImageTargetId = "";
    private String pendingBackupJsonPayload = "{}";
    private String pendingLrcTrackId = "";

    private ActivityResultLauncher<Intent> audioFilesPicker;
    private ActivityResultLauncher<Intent> audioFolderPicker;
    private ActivityResultLauncher<Intent> imagePicker;
    private ActivityResultLauncher<Intent> backupImportPicker;
    private ActivityResultLauncher<Intent> backupExportPicker;
    private ActivityResultLauncher<Intent> lrcPicker;
    private ActivityResultLauncher<String> audioPermLauncher;
    private ActivityResultLauncher<String> notifPermLauncher;

    public static MainActivity getInstance() {
        return activeInstance;
    }

    public static boolean isForegroundVisible() {
        return foregroundVisible;
    }

    public static void requestRenderIfVisible() {
        MainActivity a = activeInstance;
        if (a != null && foregroundVisible && a.surfaceView != null) {
            a.runOnUiThread(() -> {
                if (a.surfaceView != null) a.surfaceView.requestFrame();
            });
        }
    }

    @Override
    protected void onCreate(Bundle savedInstanceState) {
        SplashScreen.installSplashScreen(this);
        super.onCreate(savedInstanceState);
        activeInstance = this;
        setVolumeControlStream(android.media.AudioManager.STREAM_MUSIC);

        // Edge-to-edge full-screen rendering; Rust receives exact system bar + cutout + IME insets.
        WindowCompat.setDecorFitsSystemWindows(getWindow(), false);
        setStatusBarStyle(true);

        // Initialize Rust runtime once per process.
        float density = getResources().getDisplayMetrics().density;
        RustBridge.ensureInit(
                getApplicationInfo().dataDir,
                getCacheDir().getAbsolutePath(),
                getFilesDir().getAbsolutePath(),
                density);

        registerActivityResultLaunchers();

        surfaceView = new RustSurfaceView(this);
        setContentView(surfaceView);

        ViewCompat.setOnApplyWindowInsetsListener(surfaceView, (v, insets) -> {
            Insets bars = insets.getInsets(
                    WindowInsetsCompat.Type.systemBars() | WindowInsetsCompat.Type.displayCutout());
            Insets ime = insets.getInsets(WindowInsetsCompat.Type.ime());
            int imeBottom = Math.max(0, ime.bottom);
            if (RustBridge.isLoaded() && RustBridge.isInitialized()) {
                RustBridge.nativeSetInsets(bars.top, bars.bottom, bars.left, bars.right, imeBottom);
                surfaceView.requestFrame();
            }
            return WindowInsetsCompat.CONSUMED;
        });
        ViewCompat.requestApplyInsets(surfaceView);

        // Back button delegates to Rust first; at root, minimizes app so music keeps playing.
        getOnBackPressedDispatcher().addCallback(this, new OnBackPressedCallback(true) {
            @Override
            public void handleOnBackPressed() {
                boolean handled = false;
                if (RustBridge.isLoaded() && RustBridge.isInitialized()) {
                    try {
                        handled = RustBridge.nativeOnBackPressed();
                    } catch (Throwable ignored) {}
                }
                if (handled) {
                    if (surfaceView != null) surfaceView.requestFrame();
                } else {
                    moveTaskToBack(true);
                }
            }
        });

        PlatformEvents.flushPending();
        setupConnectivityMonitor();

        outputDevices = new OutputDevices(this);
        outputDevices.emitCurrent();
        outputDevices.listen();

        AlarmScheduler.emitState(this);

        if (savedInstanceState == null) {
            handleAlarmIntent(getIntent());
            handlePendingAlarmLaunch();
            handleSharedAudioIntent(getIntent());
        }
    }

    @Override
    protected void onNewIntent(Intent intent) {
        super.onNewIntent(intent);
        setIntent(intent);
        handleAlarmIntent(intent);
        handleSharedAudioIntent(intent);
    }

    @Override
    protected void onResume() {
        super.onResume();
        activeInstance = this;
        foregroundVisible = true;
        if (RustBridge.isLoaded() && RustBridge.isInitialized()) {
            RustBridge.nativeOnLifecycle(RustBridge.LIFECYCLE_RESUME);
        }
        if (surfaceView != null) {
            surfaceView.onActivityResume();
        }
    }

    @Override
    protected void onPause() {
        foregroundVisible = false;
        if (surfaceView != null) {
            surfaceView.onActivityPause();
        }
        if (RustBridge.isLoaded() && RustBridge.isInitialized()) {
            RustBridge.nativeOnLifecycle(RustBridge.LIFECYCLE_PAUSE);
        }
        super.onPause();
    }

    @Override
    public void onTrimMemory(int level) {
        super.onTrimMemory(level);
        if (level >= ComponentCallbacks2.TRIM_MEMORY_RUNNING_LOW
                && RustBridge.isLoaded()
                && RustBridge.isInitialized()) {
            RustBridge.nativeOnLifecycle(RustBridge.LIFECYCLE_LOW_MEMORY);
        }
    }

    @Override
    public void onLowMemory() {
        super.onLowMemory();
        if (RustBridge.isLoaded() && RustBridge.isInitialized()) {
            RustBridge.nativeOnLifecycle(RustBridge.LIFECYCLE_LOW_MEMORY);
        }
    }

    @Override
    protected void onDestroy() {
        foregroundVisible = false;
        if (activeInstance == this) {
            activeInstance = null;
        }
        if (outputDevices != null) {
            outputDevices.stop();
        }
        teardownConnectivityMonitor();

        final boolean closing = isFinishing();
        if (closing) {
            if (RustBridge.isLoaded() && RustBridge.isInitialized()) {
                RustBridge.nativeOnLifecycle(RustBridge.LIFECYCLE_DESTROY);
            }
            PlaybackService.stopServiceNow(this);
        }
        super.onDestroy();
    }

    // ---- Activity Result Launchers (SAF & Runtime Permissions) ----

    private void registerActivityResultLaunchers() {
        audioFilesPicker = registerForActivityResult(
                new ActivityResultContracts.StartActivityForResult(), result -> {
                    if (result.getResultCode() != RESULT_OK || result.getData() == null) return;
                    Intent data = result.getData();
                    List<Uri> uris = new ArrayList<>();
                    ClipData clip = data.getClipData();
                    if (clip != null) {
                        for (int i = 0; i < clip.getItemCount(); i++) {
                            Uri u = clip.getItemAt(i).getUri();
                            if (u != null) uris.add(u);
                        }
                    } else if (data.getData() != null) {
                        uris.add(data.getData());
                    }
                    if (!uris.isEmpty()) {
                        stageAudioUrisAsync(uris, "picked_audio_files", "local_imports");
                    }
                });

        audioFolderPicker = registerForActivityResult(
                new ActivityResultContracts.StartActivityForResult(), result -> {
                    if (result.getResultCode() != RESULT_OK || result.getData() == null) return;
                    Uri treeUri = result.getData().getData();
                    if (treeUri == null) return;
                    try {
                        getContentResolver().takePersistableUriPermission(
                                treeUri, Intent.FLAG_GRANT_READ_URI_PERMISSION);
                    } catch (Throwable ignored) {}
                    scanDocumentTreeAudioAsync(treeUri);
                });

        imagePicker = registerForActivityResult(
                new ActivityResultContracts.StartActivityForResult(), result -> {
                    if (result.getResultCode() != RESULT_OK || result.getData() == null) return;
                    Uri uri = result.getData().getData();
                    if (uri == null) return;
                    final String purpose = pendingImagePurpose;
                    final String targetId = pendingImageTargetId;
                    stageImageUriAsync(uri, purpose, targetId);
                });

        backupImportPicker = registerForActivityResult(
                new ActivityResultContracts.StartActivityForResult(), result -> {
                    if (result.getResultCode() != RESULT_OK || result.getData() == null) return;
                    Uri uri = result.getData().getData();
                    if (uri == null) return;
                    readTextUriAsync(uri, text ->
                            PlatformEvents.deliver(PlatformEvents.pickedBackupJson(text)));
                });

        backupExportPicker = registerForActivityResult(
                new ActivityResultContracts.StartActivityForResult(), result -> {
                    if (result.getResultCode() != RESULT_OK || result.getData() == null) {
                        PlatformEvents.deliver(PlatformEvents.backupSaved(false, "Cancelled"));
                        return;
                    }
                    Uri uri = result.getData().getData();
                    if (uri == null) {
                        PlatformEvents.deliver(PlatformEvents.backupSaved(false, "No destination chosen"));
                        return;
                    }
                    final String payload = pendingBackupJsonPayload;
                    pendingBackupJsonPayload = "{}";
                    writeTextUriAsync(uri, payload);
                });

        lrcPicker = registerForActivityResult(
                new ActivityResultContracts.StartActivityForResult(), result -> {
                    if (result.getResultCode() != RESULT_OK || result.getData() == null) return;
                    Uri uri = result.getData().getData();
                    if (uri == null) return;
                    final String trackId = pendingLrcTrackId;
                    readTextUriAsync(uri, text ->
                            PlatformEvents.deliver(PlatformEvents.pickedLrcFile(trackId, text)));
                });

        audioPermLauncher = registerForActivityResult(
                new ActivityResultContracts.RequestPermission(),
                granted -> PlatformEvents.deliver(PlatformEvents.permissionResult("audio", Boolean.TRUE.equals(granted))));

        notifPermLauncher = registerForActivityResult(
                new ActivityResultContracts.RequestPermission(),
                granted -> PlatformEvents.deliver(PlatformEvents.permissionResult("notifications", Boolean.TRUE.equals(granted))));
    }

    // ---- Platform Command Handlers invoked by CommandDispatcher ----

    void showIme(String inputType) {
        runOnUiThread(() -> {
            if (surfaceView != null) surfaceView.showSoftKeyboard(inputType);
        });
    }

    void hideIme() {
        runOnUiThread(() -> {
            if (surfaceView != null) surfaceView.hideSoftKeyboard();
        });
    }

    void setKeepScreenOn(boolean enabled) {
        runOnUiThread(() -> {
            if (enabled) {
                getWindow().addFlags(WindowManager.LayoutParams.FLAG_KEEP_SCREEN_ON);
            } else {
                getWindow().clearFlags(WindowManager.LayoutParams.FLAG_KEEP_SCREEN_ON);
            }
        });
    }

    void performHaptic(String kind) {
        runOnUiThread(() -> {
            if (surfaceView == null) return;
            int code;
            if ("heavy".equals(kind)) {
                code = HapticFeedbackConstants.LONG_PRESS;
            } else if ("click".equals(kind)) {
                code = HapticFeedbackConstants.VIRTUAL_KEY;
            } else {
                code = HapticFeedbackConstants.CLOCK_TICK;
            }
            surfaceView.performHapticFeedback(code, HapticFeedbackConstants.FLAG_IGNORE_GLOBAL_SETTING);
        });
    }

    void setStatusBarStyle(boolean lightIcons) {
        runOnUiThread(() -> {
            try {
                WindowInsetsControllerCompat controller =
                        WindowCompat.getInsetsController(getWindow(), getWindow().getDecorView());
                if (controller != null) {
                    // lightIcons == true means white icons on dark app theme (isAppearanceLight == false)
                    controller.setAppearanceLightStatusBars(!lightIcons);
                    controller.setAppearanceLightNavigationBars(!lightIcons);
                }
            } catch (Throwable ignored) {}
        });
    }

    void setClipboardText(String text) {
        runOnUiThread(() -> {
            try {
                ClipboardManager cm = (ClipboardManager) getSystemService(Context.CLIPBOARD_SERVICE);
                if (cm != null) {
                    cm.setPrimaryClip(ClipData.newPlainText("FRF Music", text != null ? text : ""));
                }
            } catch (Throwable ignored) {}
        });
    }

    void readClipboardText(String requestId) {
        runOnUiThread(() -> {
            String out = "";
            try {
                ClipboardManager cm = (ClipboardManager) getSystemService(Context.CLIPBOARD_SERVICE);
                if (cm != null && cm.hasPrimaryClip()) {
                    ClipData clip = cm.getPrimaryClip();
                    if (clip != null && clip.getItemCount() > 0) {
                        CharSequence cs = clip.getItemAt(0).coerceToText(this);
                        if (cs != null) out = cs.toString();
                    }
                }
            } catch (Throwable ignored) {}
            PlatformEvents.deliver(PlatformEvents.clipboardText(requestId, out));
        });
    }

    void shareText(String title, String text) {
        runOnUiThread(() -> {
            try {
                Intent send = new Intent(Intent.ACTION_SEND);
                send.setType("text/plain");
                send.putExtra(Intent.EXTRA_SUBJECT, title);
                send.putExtra(Intent.EXTRA_TEXT, text);
                startActivity(Intent.createChooser(send, title));
            } catch (Throwable t) {
                Log.w(TAG, "shareText failed", t);
            }
        });
    }

    void shareImage(String path, String title) {
        shareFile(path, guessImageMime(path), title);
    }

    // Hands a downloaded update to Android's installer. The first time, Android
    // asks to allow installs from this app; it only accepts an APK signed with
    // the same key as the installed one.
    void installApk(String path) {
        runOnUiThread(() -> {
            try {
                File f = new File(path);
                if (!f.exists()) return;
                Uri uri = FileProvider.getUriForFile(this, getPackageName() + ".fileprovider", f);
                Intent view = new Intent(Intent.ACTION_VIEW);
                view.setDataAndType(uri, "application/vnd.android.package-archive");
                view.addFlags(Intent.FLAG_GRANT_READ_URI_PERMISSION);
                startActivity(view);
            } catch (Throwable t) {
                Log.w(TAG, "installApk failed", t);
            }
        });
    }

    void shareFile(String path, String mime, String title) {
        runOnUiThread(() -> {
            try {
                File f = new File(path);
                if (!f.exists()) return;
                Uri uri = FileProvider.getUriForFile(this, getPackageName() + ".fileprovider", f);
                Intent send = new Intent(Intent.ACTION_SEND);
                send.setType((mime == null || mime.isEmpty()) ? "application/octet-stream" : mime);
                send.putExtra(Intent.EXTRA_STREAM, uri);
                send.addFlags(Intent.FLAG_GRANT_READ_URI_PERMISSION);
                startActivity(Intent.createChooser(send, title));
            } catch (Throwable t) {
                Log.w(TAG, "shareFile failed", t);
            }
        });
    }

    void saveImageToGallery(String path, String filename) {
        final Context appCtx = getApplicationContext();
        new Thread(() -> {
            File src = new File(path);
            if (!src.exists()) {
                PlatformEvents.deliver(PlatformEvents.imageSaved(false, "Image file not found"));
                return;
            }
            String safeName = sanitizeFilename(
                    (filename == null || filename.isEmpty()) ? src.getName() : filename);
            String mime = guessImageMime(safeName);
            try {
                if (Build.VERSION.SDK_INT >= Build.VERSION_CODES.Q) {
                    ContentValues vals = new ContentValues();
                    vals.put(MediaStore.Images.Media.DISPLAY_NAME, safeName);
                    vals.put(MediaStore.Images.Media.MIME_TYPE, mime);
                    vals.put(MediaStore.Images.Media.RELATIVE_PATH, Environment.DIRECTORY_PICTURES + "/FRF Music");
                    vals.put(MediaStore.Images.Media.IS_PENDING, 1);
                    Uri uri = appCtx.getContentResolver().insert(MediaStore.Images.Media.EXTERNAL_CONTENT_URI, vals);
                    if (uri == null) {
                        PlatformEvents.deliver(PlatformEvents.imageSaved(false, "Gallery insert failed"));
                        return;
                    }
                    try (InputStream in = new java.io.FileInputStream(src);
                            OutputStream out = appCtx.getContentResolver().openOutputStream(uri)) {
                        if (out == null) throw new java.io.IOException("Output stream unavailable");
                        byte[] buf = new byte[32768];
                        int n;
                        while ((n = in.read(buf)) != -1) out.write(buf, 0, n);
                    }
                    vals.clear();
                    vals.put(MediaStore.Images.Media.IS_PENDING, 0);
                    appCtx.getContentResolver().update(uri, vals, null, null);
                    PlatformEvents.deliver(PlatformEvents.imageSaved(true, "Saved to Pictures/FRF Music"));
                } else {
                    File dir = new File(appCtx.getExternalFilesDir(Environment.DIRECTORY_PICTURES), "FRF Music");
                    if (!dir.exists()) dir.mkdirs();
                    File dst = new File(dir, safeName);
                    try (InputStream in = new java.io.FileInputStream(src);
                            FileOutputStream out = new FileOutputStream(dst)) {
                        byte[] buf = new byte[32768];
                        int n;
                        while ((n = in.read(buf)) != -1) out.write(buf, 0, n);
                    }
                    PlatformEvents.deliver(PlatformEvents.imageSaved(true, "Saved to " + dst.getAbsolutePath()));
                }
            } catch (Throwable t) {
                PlatformEvents.deliver(PlatformEvents.imageSaved(false, t.getMessage()));
            }
        }, "frf-save-gallery").start();
    }

    void openUrl(String url) {
        if (url == null || url.isEmpty()) return;
        runOnUiThread(() -> {
            try {
                Intent intent = new Intent(Intent.ACTION_VIEW, Uri.parse(url));
                startActivity(intent);
            } catch (Throwable t) {
                Log.w(TAG, "openUrl failed: " + url, t);
            }
        });
    }

    void launchPickAudioFiles(boolean multiple) {
        runOnUiThread(() -> {
            try {
                Intent intent = new Intent(Intent.ACTION_OPEN_DOCUMENT);
                intent.addCategory(Intent.CATEGORY_OPENABLE);
                intent.setType("audio/*");
                intent.putExtra(Intent.EXTRA_ALLOW_MULTIPLE, multiple);
                audioFilesPicker.launch(intent);
            } catch (Throwable t) {
                Log.w(TAG, "launchPickAudioFiles failed", t);
            }
        });
    }

    void launchPickAudioFolder() {
        runOnUiThread(() -> {
            try {
                Intent intent = new Intent(Intent.ACTION_OPEN_DOCUMENT_TREE);
                intent.addFlags(Intent.FLAG_GRANT_READ_URI_PERMISSION
                        | Intent.FLAG_GRANT_PERSISTABLE_URI_PERMISSION);
                audioFolderPicker.launch(intent);
            } catch (Throwable t) {
                Log.w(TAG, "launchPickAudioFolder failed", t);
            }
        });
    }

    void launchPickImage(String purpose, String targetId) {
        runOnUiThread(() -> {
            pendingImagePurpose = purpose != null ? purpose : "wallpaper";
            pendingImageTargetId = targetId != null ? targetId : "";
            try {
                Intent intent = new Intent(Intent.ACTION_OPEN_DOCUMENT);
                intent.addCategory(Intent.CATEGORY_OPENABLE);
                intent.setType("image/*");
                imagePicker.launch(intent);
            } catch (Throwable t) {
                Log.w(TAG, "launchPickImage failed", t);
            }
        });
    }

    void launchPickBackupJson() {
        runOnUiThread(() -> {
            try {
                Intent intent = new Intent(Intent.ACTION_OPEN_DOCUMENT);
                intent.addCategory(Intent.CATEGORY_OPENABLE);
                intent.setType("*/*");
                intent.putExtra(Intent.EXTRA_MIME_TYPES, new String[] {"application/json", "text/plain"});
                backupImportPicker.launch(intent);
            } catch (Throwable t) {
                Log.w(TAG, "launchPickBackupJson failed", t);
            }
        });
    }

    void launchSaveBackupJson(String filename, String jsonPayload) {
        runOnUiThread(() -> {
            pendingBackupJsonPayload = jsonPayload != null ? jsonPayload : "{}";
            try {
                Intent intent = new Intent(Intent.ACTION_CREATE_DOCUMENT);
                intent.addCategory(Intent.CATEGORY_OPENABLE);
                intent.setType("application/json");
                intent.putExtra(
                        Intent.EXTRA_TITLE,
                        (filename == null || filename.isEmpty()) ? "frf-music-backup.json" : filename);
                backupExportPicker.launch(intent);
            } catch (Throwable t) {
                Log.w(TAG, "launchSaveBackupJson failed", t);
                PlatformEvents.deliver(PlatformEvents.backupSaved(false, t.getMessage()));
            }
        });
    }

    void launchPickLrcFile(String trackId) {
        runOnUiThread(() -> {
            pendingLrcTrackId = trackId != null ? trackId : "";
            try {
                Intent intent = new Intent(Intent.ACTION_OPEN_DOCUMENT);
                intent.addCategory(Intent.CATEGORY_OPENABLE);
                intent.setType("*/*");
                intent.putExtra(Intent.EXTRA_MIME_TYPES, new String[] {"text/plain", "application/octet-stream"});
                lrcPicker.launch(intent);
            } catch (Throwable t) {
                Log.w(TAG, "launchPickLrcFile failed", t);
            }
        });
    }

    void requestAudioPermission() {
        runOnUiThread(() -> {
            String perm = Build.VERSION.SDK_INT >= Build.VERSION_CODES.TIRAMISU
                    ? Manifest.permission.READ_MEDIA_AUDIO
                    : Manifest.permission.READ_EXTERNAL_STORAGE;
            if (ContextCompat.checkSelfPermission(this, perm) == PackageManager.PERMISSION_GRANTED) {
                PlatformEvents.deliver(PlatformEvents.permissionResult("audio", true));
            } else {
                audioPermLauncher.launch(perm);
            }
        });
    }

    void requestNotificationPermission() {
        runOnUiThread(() -> {
            if (Build.VERSION.SDK_INT < Build.VERSION_CODES.TIRAMISU) {
                PlatformEvents.deliver(PlatformEvents.permissionResult("notifications", true));
                return;
            }
            if (ContextCompat.checkSelfPermission(this, Manifest.permission.POST_NOTIFICATIONS)
                    == PackageManager.PERMISSION_GRANTED) {
                PlatformEvents.deliver(PlatformEvents.permissionResult("notifications", true));
            } else {
                notifPermLauncher.launch(Manifest.permission.POST_NOTIFICATIONS);
            }
        });
    }

    // ---- MediaStore Local Audio Scan ----

    void scanDeviceAudio() {
        final Context appCtx = getApplicationContext();
        new Thread(() -> {
            JSONArray out = new JSONArray();
            String[] projection = new String[] {
                MediaStore.Audio.Media._ID,
                MediaStore.Audio.Media.DATA,
                MediaStore.Audio.Media.TITLE,
                MediaStore.Audio.Media.ARTIST,
                MediaStore.Audio.Media.ALBUM,
                MediaStore.Audio.Media.DURATION,
                MediaStore.Audio.Media.DISPLAY_NAME
            };
            String selection = MediaStore.Audio.Media.IS_MUSIC + "!= 0";
            try (Cursor c = appCtx.getContentResolver().query(
                    MediaStore.Audio.Media.EXTERNAL_CONTENT_URI,
                    projection,
                    selection,
                    null,
                    MediaStore.Audio.Media.DATE_ADDED + " DESC")) {
                if (c != null) {
                    int colId = c.getColumnIndex(MediaStore.Audio.Media._ID);
                    int colData = c.getColumnIndex(MediaStore.Audio.Media.DATA);
                    int colTitle = c.getColumnIndex(MediaStore.Audio.Media.TITLE);
                    int colArtist = c.getColumnIndex(MediaStore.Audio.Media.ARTIST);
                    int colAlbum = c.getColumnIndex(MediaStore.Audio.Media.ALBUM);
                    int colDur = c.getColumnIndex(MediaStore.Audio.Media.DURATION);
                    int colName = c.getColumnIndex(MediaStore.Audio.Media.DISPLAY_NAME);
                    int count = 0;
                    while (c.moveToNext() && count < 2000) {
                        String path = colData >= 0 ? c.getString(colData) : null;
                        if (path == null || !new File(path).canRead()) {
                            // Scoped storage fallback: stage unreadable content URI into app cache if needed.
                            if (colId >= 0) {
                                long id = c.getLong(colId);
                                Uri itemUri = ContentUris.withAppendedId(
                                        MediaStore.Audio.Media.EXTERNAL_CONTENT_URI, id);
                                String display = colName >= 0 ? c.getString(colName) : ("audio_" + id + ".mp3");
                                File staged = copyUriToDir(
                                        appCtx,
                                        itemUri,
                                        new File(appCtx.getFilesDir(), "local_imports"),
                                        "ms_" + id + "_" + sanitizeFilename(display));
                                path = staged != null ? staged.getAbsolutePath() : null;
                            }
                        }
                        if (path == null || path.isEmpty()) continue;
                        JSONObject item = new JSONObject();
                        item.put("path", path);
                        item.put("title", colTitle >= 0 && c.getString(colTitle) != null ? c.getString(colTitle) : "");
                        item.put("artist", colArtist >= 0 && c.getString(colArtist) != null ? c.getString(colArtist) : "");
                        item.put("album", colAlbum >= 0 && c.getString(colAlbum) != null ? c.getString(colAlbum) : "");
                        long durMs = colDur >= 0 ? c.getLong(colDur) : 0L;
                        item.put("duration_sec", durMs > 0 ? (durMs / 1000.0) : 0.0);
                        out.put(item);
                        count++;
                    }
                }
            } catch (Throwable t) {
                Log.w(TAG, "scanDeviceAudio failed", t);
            }
            PlatformEvents.deliver(PlatformEvents.audioFilesEvent("device_audio_scanned", out));
        }, "frf-mediastore-scan").start();
    }

    // ---- Incoming Intents (Alarm Wake + SEND / VIEW Audio) ----

    private void handleAlarmIntent(Intent intent) {
        if (intent == null || !intent.getBooleanExtra(AlarmScheduler.EXTRA_ALARM, false)) return;
        boolean snooze = intent.getBooleanExtra(AlarmScheduler.EXTRA_SNOOZE, false);
        intent.removeExtra(AlarmScheduler.EXTRA_ALARM);
        if (Build.VERSION.SDK_INT >= Build.VERSION_CODES.O_MR1) {
            setShowWhenLocked(true);
            setTurnScreenOn(true);
        } else {
            getWindow().addFlags(
                    WindowManager.LayoutParams.FLAG_SHOW_WHEN_LOCKED
                            | WindowManager.LayoutParams.FLAG_TURN_SCREEN_ON);
        }
        getWindow().addFlags(WindowManager.LayoutParams.FLAG_KEEP_SCREEN_ON);
        AlarmScheduler.cancelNotification(this);
        AlarmScheduler.pendingLaunchAt = 0;
        PlatformEvents.deliver(PlatformEvents.alarmFired(snooze));
    }

    private void handlePendingAlarmLaunch() {
        long at = AlarmScheduler.pendingLaunchAt;
        if (at > 0 && System.currentTimeMillis() - at < AlarmScheduler.LAUNCH_VALID_MS) {
            AlarmScheduler.pendingLaunchAt = 0;
            AlarmScheduler.cancelNotification(this);
            PlatformEvents.deliver(PlatformEvents.alarmFired(false));
        }
    }

    private void handleSharedAudioIntent(Intent intent) {
        if (intent == null) return;
        String action = intent.getAction();
        List<Uri> uris = new ArrayList<>();
        if (Intent.ACTION_SEND.equals(action)) {
            Uri uri = getParcelableExtraCompat(intent, Intent.EXTRA_STREAM, Uri.class);
            if (uri != null) uris.add(uri);
        } else if (Intent.ACTION_SEND_MULTIPLE.equals(action)) {
            ArrayList<Uri> list = getParcelableArrayListExtraCompat(intent, Intent.EXTRA_STREAM, Uri.class);
            if (list != null) uris.addAll(list);
        } else if (Intent.ACTION_VIEW.equals(action)) {
            Uri uri = intent.getData();
            if (uri != null) uris.add(uri);
        }
        if (!uris.isEmpty()) {
            stageAudioUrisAsync(uris, "incoming_audio_files", "shared");
        }
    }

    // ---- Connectivity Monitoring ----

    private void setupConnectivityMonitor() {
        connectivityManager = (ConnectivityManager) getSystemService(Context.CONNECTIVITY_SERVICE);
        emitCurrentNetworkState();
        if (connectivityManager == null) return;
        networkCallback = new ConnectivityManager.NetworkCallback() {
            @Override
            public void onAvailable(Network network) {
                emitCurrentNetworkState();
            }

            @Override
            public void onLost(Network network) {
                emitCurrentNetworkState();
            }

            @Override
            public void onCapabilitiesChanged(Network network, NetworkCapabilities caps) {
                emitCurrentNetworkState();
            }
        };
        try {
            connectivityManager.registerDefaultNetworkCallback(networkCallback);
        } catch (Throwable ignored) {
            networkCallback = null;
        }
    }

    private void teardownConnectivityMonitor() {
        if (connectivityManager != null && networkCallback != null) {
            try {
                connectivityManager.unregisterNetworkCallback(networkCallback);
            } catch (Throwable ignored) {}
            networkCallback = null;
        }
    }

    private void emitCurrentNetworkState() {
        boolean online = false;
        boolean metered = false;
        boolean wifi = false;
        if (connectivityManager != null) {
            try {
                Network active = connectivityManager.getActiveNetwork();
                NetworkCapabilities caps = active != null ? connectivityManager.getNetworkCapabilities(active) : null;
                if (caps != null) {
                    online = caps.hasCapability(NetworkCapabilities.NET_CAPABILITY_INTERNET);
                    wifi = caps.hasTransport(NetworkCapabilities.TRANSPORT_WIFI);
                    metered = !caps.hasCapability(NetworkCapabilities.NET_CAPABILITY_NOT_METERED);
                }
            } catch (Throwable ignored) {}
        }
        PlatformEvents.deliver(PlatformEvents.networkState(online, metered, wifi));
    }

    // ---- Background File Staging Helpers ----

    private void stageAudioUrisAsync(List<Uri> uris, String eventName, String subDir) {
        final Context appCtx = getApplicationContext();
        new Thread(() -> {
            File baseDir = "shared".equals(subDir)
                    ? new File(appCtx.getCacheDir(), subDir)
                    : new File(appCtx.getFilesDir(), subDir);
            if (!baseDir.exists() && !baseDir.mkdirs()) return;

            JSONArray staged = new JSONArray();
            long stamp = System.currentTimeMillis();
            int idx = 0;
            for (Uri uri : uris) {
                try {
                    String name = queryDisplayName(appCtx, uri);
                    if (name == null || name.trim().isEmpty()) name = "audio-" + idx + ".mp3";
                    String mime = appCtx.getContentResolver().getType(uri);
                    String fileName = "shared".equals(subDir)
                            ? (stamp + "_" + idx + "_" + sanitizeFilename(name))
                            : (Integer.toHexString(uri.toString().hashCode()) + "_" + sanitizeFilename(name));
                    File out = copyUriToDir(appCtx, uri, baseDir, fileName);
                    if (out == null) continue;
                    JSONObject item = new JSONObject();
                    item.put("path", out.getAbsolutePath());
                    item.put("name", name);
                    item.put("mime", mime != null ? mime : "audio/*");
                    staged.put(item);
                    idx++;
                } catch (Throwable ignored) {}
            }
            if (staged.length() > 0) {
                PlatformEvents.deliver(PlatformEvents.audioFilesEvent(eventName, staged));
            }
        }, "frf-stage-audio").start();
    }

    private void scanDocumentTreeAudioAsync(Uri treeUri) {
        final Context appCtx = getApplicationContext();
        new Thread(() -> {
            List<Uri> found = new ArrayList<>();
            try {
                String rootDocId = DocumentsContract.getTreeDocumentId(treeUri);
                collectAudioDocs(appCtx, treeUri, rootDocId, found, 0);
            } catch (Throwable t) {
                Log.w(TAG, "Folder scan failed", t);
            }
            if (!found.isEmpty()) {
                stageAudioUrisAsync(found, "picked_audio_files", "local_imports");
            }
        }, "frf-folder-scan").start();
    }

    private void collectAudioDocs(
            Context ctx, Uri treeUri, String parentDocId, List<Uri> out, int depth) {
        if (depth > 6 || out.size() >= 500) return;
        Uri childrenUri = DocumentsContract.buildChildDocumentsUriUsingTree(treeUri, parentDocId);
        String[] cols = new String[] {
            DocumentsContract.Document.COLUMN_DOCUMENT_ID,
            DocumentsContract.Document.COLUMN_DISPLAY_NAME,
            DocumentsContract.Document.COLUMN_MIME_TYPE
        };
        try (Cursor c = ctx.getContentResolver().query(childrenUri, cols, null, null, null)) {
            if (c == null) return;
            while (c.moveToNext() && out.size() < 500) {
                String docId = c.getString(0);
                String name = c.getString(1);
                String mime = c.getString(2);
                if (DocumentsContract.Document.MIME_TYPE_DIR.equals(mime)) {
                    collectAudioDocs(ctx, treeUri, docId, out, depth + 1);
                } else if (isAudioFile(name, mime)) {
                    out.add(DocumentsContract.buildDocumentUriUsingTree(treeUri, docId));
                }
            }
        } catch (Throwable ignored) {}
    }

    private void stageImageUriAsync(Uri uri, String purpose, String targetId) {
        final Context appCtx = getApplicationContext();
        new Thread(() -> {
            File dir = new File(appCtx.getFilesDir(), "custom_images");
            if (!dir.exists() && !dir.mkdirs()) return;
            String name = queryDisplayName(appCtx, uri);
            if (name == null || name.trim().isEmpty()) name = "image.png";
            String fileName = sanitizeFilename(purpose) + "_" + System.currentTimeMillis() + "_" + sanitizeFilename(name);
            File out = copyUriToDir(appCtx, uri, dir, fileName);
            if (out != null) {
                PlatformEvents.deliver(PlatformEvents.pickedImage(purpose, targetId, out.getAbsolutePath()));
            }
        }, "frf-stage-image").start();
    }

    private interface TextCallback {
        void onText(String text);
    }

    private void readTextUriAsync(Uri uri, TextCallback cb) {
        final Context appCtx = getApplicationContext();
        new Thread(() -> {
            try (InputStream in = appCtx.getContentResolver().openInputStream(uri)) {
                if (in == null) return;
                ByteArrayOutputStream baos = new ByteArrayOutputStream();
                byte[] buf = new byte[16384];
                int n;
                long total = 0;
                while ((n = in.read(buf)) != -1) {
                    total += n;
                    if (total > 32L * 1024L * 1024L) break;
                    baos.write(buf, 0, n);
                }
                cb.onText(new String(baos.toByteArray(), StandardCharsets.UTF_8));
            } catch (Throwable t) {
                Log.w(TAG, "readTextUriAsync failed", t);
            }
        }, "frf-read-text").start();
    }

    private void writeTextUriAsync(Uri uri, String content) {
        final Context appCtx = getApplicationContext();
        new Thread(() -> {
            try (OutputStream out = appCtx.getContentResolver().openOutputStream(uri, "wt")) {
                if (out == null) {
                    PlatformEvents.deliver(PlatformEvents.backupSaved(false, "Cannot open output stream"));
                    return;
                }
                out.write(content.getBytes(StandardCharsets.UTF_8));
                out.flush();
                PlatformEvents.deliver(PlatformEvents.backupSaved(true, "Backup exported"));
            } catch (Throwable t) {
                PlatformEvents.deliver(PlatformEvents.backupSaved(false, t.getMessage()));
            }
        }, "frf-write-text").start();
    }

    private static File copyUriToDir(Context ctx, Uri uri, File dir, String targetFileName) {
        if (!dir.exists() && !dir.mkdirs()) return null;
        File out = new File(dir, targetFileName);
        if (out.exists() && out.length() > 0) {
            return out;
        }
        try (InputStream in = ctx.getContentResolver().openInputStream(uri);
                FileOutputStream fos = new FileOutputStream(out)) {
            if (in == null) return null;
            byte[] buf = new byte[65536];
            int n;
            while ((n = in.read(buf)) != -1) {
                fos.write(buf, 0, n);
            }
            return out;
        } catch (Throwable t) {
            out.delete();
            return null;
        }
    }

    private static String queryDisplayName(Context ctx, Uri uri) {
        try (Cursor c = ctx.getContentResolver().query(
                uri, new String[] {OpenableColumns.DISPLAY_NAME}, null, null, null)) {
            if (c != null && c.moveToFirst()) {
                int i = c.getColumnIndex(OpenableColumns.DISPLAY_NAME);
                if (i >= 0) return c.getString(i);
            }
        } catch (Throwable ignored) {}
        String seg = uri.getLastPathSegment();
        if (seg != null) {
            int slash = seg.lastIndexOf('/');
            return slash >= 0 ? seg.substring(slash + 1) : seg;
        }
        return null;
    }

    static String sanitizeFilename(String name) {
        if (name == null || name.trim().isEmpty()) return "file";
        return name.replaceAll("[^A-Za-z0-9._ -]", "_");
    }

    static boolean isAudioFile(String name, String mime) {
        if (mime != null && mime.toLowerCase(Locale.ROOT).startsWith("audio/")) return true;
        if (name == null) return false;
        String lower = name.toLowerCase(Locale.ROOT);
        return lower.endsWith(".mp3")
                || lower.endsWith(".flac")
                || lower.endsWith(".wav")
                || lower.endsWith(".ogg")
                || lower.endsWith(".opus")
                || lower.endsWith(".m4a")
                || lower.endsWith(".aac")
                || lower.endsWith(".webm")
                || lower.endsWith(".mp4");
    }

    private static String guessImageMime(String path) {
        String lower = path.toLowerCase(Locale.ROOT);
        if (lower.endsWith(".jpg") || lower.endsWith(".jpeg")) return "image/jpeg";
        if (lower.endsWith(".webp")) return "image/webp";
        if (lower.endsWith(".gif")) return "image/gif";
        return "image/png";
    }

    @SuppressWarnings("deprecation")
    private static <T extends Parcelable> T getParcelableExtraCompat(
            Intent intent, String key, Class<T> clazz) {
        if (Build.VERSION.SDK_INT >= Build.VERSION_CODES.TIRAMISU) {
            return intent.getParcelableExtra(key, clazz);
        }
        return intent.getParcelableExtra(key);
    }

    @SuppressWarnings("deprecation")
    private static <T extends Parcelable> ArrayList<T> getParcelableArrayListExtraCompat(
            Intent intent, String key, Class<T> clazz) {
        if (Build.VERSION.SDK_INT >= Build.VERSION_CODES.TIRAMISU) {
            return intent.getParcelableArrayListExtra(key, clazz);
        }
        return intent.getParcelableArrayListExtra(key);
    }
}
