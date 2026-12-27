package com.frf.music;

import android.app.Notification;
import android.app.NotificationChannel;
import android.app.NotificationManager;
import android.app.PendingIntent;
import android.app.Service;
import android.content.BroadcastReceiver;
import android.content.Context;
import android.content.Intent;
import android.content.IntentFilter;
import android.content.pm.ServiceInfo;
import android.graphics.Bitmap;
import android.media.AudioAttributes;
import android.media.AudioFocusRequest;
import android.media.AudioManager;
import android.net.wifi.WifiManager;
import android.os.Build;
import android.os.Handler;
import android.os.IBinder;
import android.os.Looper;
import android.os.PowerManager;
import android.support.v4.media.MediaMetadataCompat;
import android.support.v4.media.session.MediaSessionCompat;
import android.support.v4.media.session.PlaybackStateCompat;
import android.util.Log;
import androidx.annotation.Nullable;
import androidx.core.app.NotificationCompat;
import androidx.core.content.ContextCompat;
import org.json.JSONObject;

/**
 * Lean Android foreground media service for the pure-Rust audio engine.
 *
 * Rust owns all decoding, DSP, crossfade, gapless, and AAudio playback.
 * PlaybackService owns:
 * - Foreground mediaPlayback notification + lock-screen MediaStyle controls
 * - MediaSessionCompat metadata, artwork, seekbar, and Bluetooth/headset controls
 * - AudioFocus + ACTION_AUDIO_BECOMING_NOISY
 * - Partial WakeLock & WifiLock while playing
 * - Home-screen widget synchronization
 * - Background Rust command polling while MainActivity is paused
 */
public class PlaybackService extends Service {

    private static final String TAG = "FRFPlayback";

    public static final String CHANNEL_ID = "aura_playback_channel";
    public static final int NOTIFICATION_ID = 9001;

    public static final String ACTION_UPDATE = "com.frf.music.action.UPDATE";
    public static final String ACTION_TOGGLE = "com.frf.music.action.TOGGLE";
    public static final String ACTION_PLAY = "com.frf.music.action.PLAY";
    public static final String ACTION_PAUSE = "com.frf.music.action.PAUSE";
    public static final String ACTION_NEXT = "com.frf.music.action.NEXT";
    public static final String ACTION_PREV = "com.frf.music.action.PREV";
    public static final String ACTION_STOP = "com.frf.music.action.STOP";

    public static final String EXTRA_STATE_JSON = "stateJson";

    private static final long BG_POLL_MS = 400L;

    public static volatile PlaybackService instance;

    private final Handler mainHandler = new Handler(Looper.getMainLooper());
    private MediaSessionCompat mediaSession;
    private AudioManager audioManager;
    private AudioFocusRequest audioFocusRequest;
    private boolean hasAudioFocus = false;

    private PowerManager.WakeLock wakeLock;
    private WifiManager.WifiLock wifiLock;

    private String title = "FRF Music";
    private String artist = "";
    private String album = "";
    private String coverKey = "";
    private Bitmap coverBitmap;
    private boolean playing = false;
    private double positionSec = 0.0;
    private double durationSec = 0.0;
    private float speed = 1.0f;
    private boolean hasNext = true;
    private boolean hasPrev = true;

    private boolean noisyRegistered = false;

    private final AudioManager.OnAudioFocusChangeListener focusListener = focusChange -> {
        switch (focusChange) {
            case AudioManager.AUDIOFOCUS_GAIN:
                hasAudioFocus = true;
                PlatformEvents.deliver(PlatformEvents.audioFocus("gain"));
                break;
            case AudioManager.AUDIOFOCUS_LOSS:
                hasAudioFocus = false;
                PlatformEvents.deliver(PlatformEvents.audioFocus("loss"));
                break;
            case AudioManager.AUDIOFOCUS_LOSS_TRANSIENT:
                PlatformEvents.deliver(PlatformEvents.audioFocus("loss_transient"));
                break;
            case AudioManager.AUDIOFOCUS_LOSS_TRANSIENT_CAN_DUCK:
                PlatformEvents.deliver(PlatformEvents.audioFocus("loss_transient_can_duck"));
                break;
            default:
                break;
        }
    };

    private final BroadcastReceiver noisyReceiver = new BroadcastReceiver() {
        @Override
        public void onReceive(Context context, Intent intent) {
            if (AudioManager.ACTION_AUDIO_BECOMING_NOISY.equals(intent.getAction())) {
                PlatformEvents.deliver(PlatformEvents.becomingNoisy());
            }
        }
    };

    private final Runnable bgPollRunnable = new Runnable() {
        @Override
        public void run() {
            if (instance == null) return;
            if (!MainActivity.isForegroundVisible()) {
                CommandDispatcher.pollAndDispatch(getApplicationContext());
            }
            mainHandler.postDelayed(this, BG_POLL_MS);
        }
    };

    /** Starts or updates the foreground playback service from Rust's update_media_state command. */
    public static void startOrUpdate(Context context, JSONObject stateCmd) {
        if (context == null || stateCmd == null) return;
        PlaybackService svc = instance;
        if (svc != null) {
            svc.mainHandler.post(() -> svc.applyStateJson(stateCmd));
            return;
        }
        Context appCtx = context.getApplicationContext();
        Intent intent = new Intent(appCtx, PlaybackService.class);
        intent.setAction(ACTION_UPDATE);
        intent.putExtra(EXTRA_STATE_JSON, stateCmd.toString());
        try {
            ContextCompat.startForegroundService(appCtx, intent);
        } catch (Throwable t) {
            Log.w(TAG, "startForegroundService refused: " + t);
        }
    }

    public static void stopServiceNow(Context context) {
        PlaybackService svc = instance;
        if (svc != null) {
            svc.mainHandler.post(svc::shutdownNow);
        } else if (context != null) {
            PlayerWidgetProvider.setIdle(context.getApplicationContext());
        }
    }

    public static void requestFocusIfRunning() {
        PlaybackService svc = instance;
        if (svc != null) {
            svc.mainHandler.post(svc::requestAudioFocus);
        }
    }

    public static void abandonFocusIfRunning() {
        PlaybackService svc = instance;
        if (svc != null) {
            svc.mainHandler.post(svc::abandonAudioFocus);
        }
    }

    @Override
    public void onCreate() {
        super.onCreate();
        instance = this;
        audioManager = (AudioManager) getSystemService(Context.AUDIO_SERVICE);
        createChannel();
        setupMediaSession();
        registerNoisyReceiver();
        startForegroundCompat(buildNotification());
        mainHandler.postDelayed(bgPollRunnable, BG_POLL_MS);
    }

    @Override
    public int onStartCommand(Intent intent, int flags, int startId) {
        if (intent != null) {
            String action = intent.getAction();
            if (ACTION_UPDATE.equals(action)) {
                String jsonStr = intent.getStringExtra(EXTRA_STATE_JSON);
                if (jsonStr != null && !jsonStr.isEmpty()) {
                    try {
                        applyStateJson(new JSONObject(jsonStr));
                    } catch (Throwable t) {
                        Log.w(TAG, "Invalid media state JSON", t);
                    }
                }
            } else if (ACTION_TOGGLE.equals(action)) {
                PlatformEvents.deliver(PlatformEvents.mediaAction("toggle"));
            } else if (ACTION_PLAY.equals(action)) {
                PlatformEvents.deliver(PlatformEvents.mediaAction("play"));
            } else if (ACTION_PAUSE.equals(action)) {
                PlatformEvents.deliver(PlatformEvents.mediaAction("pause"));
            } else if (ACTION_NEXT.equals(action)) {
                PlatformEvents.deliver(PlatformEvents.mediaAction("next"));
            } else if (ACTION_PREV.equals(action)) {
                PlatformEvents.deliver(PlatformEvents.mediaAction("prev"));
            } else if (ACTION_STOP.equals(action)) {
                PlatformEvents.deliver(PlatformEvents.mediaAction("stop"));
                shutdownNow();
                return START_NOT_STICKY;
            }
        }
        startForegroundCompat(buildNotification());
        return START_STICKY;
    }

    private void applyStateJson(JSONObject cmd) {
        String newTitle = cmd.optString("title", title);
        if (newTitle == null || newTitle.isEmpty()) newTitle = "FRF Music";
        String newArtist = cmd.optString("artist", "");
        String newAlbum = cmd.optString("album", "");
        boolean newPlaying = cmd.optBoolean("playing", playing);
        double newPos = cmd.optDouble("position_sec", positionSec);
        double newDur = cmd.optDouble("duration_sec", durationSec);
        float newSpeed = (float) cmd.optDouble("speed", 1.0);
        if (newSpeed <= 0f) newSpeed = 1.0f;
        boolean newHasNext = cmd.optBoolean("has_next", true);
        boolean newHasPrev = cmd.optBoolean("has_prev", true);
        String coverPath = cmd.optString("cover_path", "");
        String coverUrl = cmd.optString("cover_url", "");
        String newCoverKey = coverPath + "|" + coverUrl;

        boolean metaChanged = !newTitle.equals(title)
                || !newArtist.equals(artist)
                || !newAlbum.equals(album)
                || Math.abs(newDur - durationSec) > 0.5;
        boolean notifChanged = metaChanged
                || newPlaying != playing
                || newHasNext != hasNext
                || newHasPrev != hasPrev;

        boolean wasPlaying = playing;
        title = newTitle;
        artist = newArtist;
        album = newAlbum;
        playing = newPlaying;
        positionSec = Math.max(0.0, newPos);
        durationSec = Math.max(0.0, newDur);
        speed = newSpeed;
        hasNext = newHasNext;
        hasPrev = newHasPrev;

        if (playing && !wasPlaying) {
            requestAudioFocus();
            acquireLocks();
        } else if (!playing && wasPlaying) {
            releaseLocks();
        }

        if (!newCoverKey.equals(coverKey)) {
            coverKey = newCoverKey;
            if (coverPath.isEmpty() && coverUrl.isEmpty()) {
                coverBitmap = null;
                metaChanged = true;
                notifChanged = true;
            } else {
                loadCoverAsync(newCoverKey, coverPath, coverUrl);
            }
        }

        if (metaChanged) {
            updateMediaSessionMetadata();
        }
        refreshPlaybackState();
        if (notifChanged) {
            refreshNotificationAndWidget();
        }
    }

    private void loadCoverAsync(final String expectedKey, final String coverPath, final String coverUrl) {
        final Context appCtx = getApplicationContext();
        new Thread(() -> {
            final Bitmap bmp = CoverCache.load(appCtx, coverPath, coverUrl);
            mainHandler.post(() -> {
                if (instance == null || !expectedKey.equals(coverKey)) return;
                coverBitmap = bmp;
                updateMediaSessionMetadata();
                refreshNotificationAndWidget();
            });
        }, "frf-media-cover").start();
    }

    private void setupMediaSession() {
        try {
            mediaSession = new MediaSessionCompat(this, "FRFMusicPlayback");
            mediaSession.setCallback(new MediaSessionCompat.Callback() {
                @Override
                public void onPlay() {
                    requestAudioFocus();
                    PlatformEvents.deliver(PlatformEvents.mediaAction("play"));
                }

                @Override
                public void onPause() {
                    PlatformEvents.deliver(PlatformEvents.mediaAction("pause"));
                }

                @Override
                public void onSkipToNext() {
                    PlatformEvents.deliver(PlatformEvents.mediaAction("next"));
                }

                @Override
                public void onSkipToPrevious() {
                    PlatformEvents.deliver(PlatformEvents.mediaAction("prev"));
                }

                @Override
                public void onSeekTo(long posMs) {
                    positionSec = Math.max(0.0, posMs / 1000.0);
                    refreshPlaybackState();
                    PlatformEvents.deliver(PlatformEvents.mediaSeek(positionSec));
                }

                @Override
                public void onStop() {
                    PlatformEvents.deliver(PlatformEvents.mediaAction("stop"));
                }
            });
            mediaSession.setActive(true);
            updateMediaSessionMetadata();
            refreshPlaybackState();
        } catch (Throwable t) {
            Log.w(TAG, "MediaSession setup failed", t);
        }
    }

    private void updateMediaSessionMetadata() {
        if (mediaSession == null) return;
        try {
            long durMs = (long) (durationSec * 1000.0);
            MediaMetadataCompat.Builder builder = new MediaMetadataCompat.Builder()
                    .putString(MediaMetadataCompat.METADATA_KEY_TITLE, title)
                    .putString(MediaMetadataCompat.METADATA_KEY_ARTIST, artist)
                    .putString(MediaMetadataCompat.METADATA_KEY_ALBUM, album)
                    .putLong(MediaMetadataCompat.METADATA_KEY_DURATION, durMs > 0 ? durMs : -1);
            if (coverBitmap != null && !coverBitmap.isRecycled()) {
                builder.putBitmap(MediaMetadataCompat.METADATA_KEY_ALBUM_ART, coverBitmap);
                builder.putBitmap(MediaMetadataCompat.METADATA_KEY_ART, coverBitmap);
            }
            mediaSession.setMetadata(builder.build());
        } catch (Throwable ignored) {}
    }

    private void refreshPlaybackState() {
        if (mediaSession == null) return;
        long actions = PlaybackStateCompat.ACTION_PLAY
                | PlaybackStateCompat.ACTION_PAUSE
                | PlaybackStateCompat.ACTION_PLAY_PAUSE
                | PlaybackStateCompat.ACTION_SEEK_TO
                | PlaybackStateCompat.ACTION_STOP;
        if (hasNext) actions |= PlaybackStateCompat.ACTION_SKIP_TO_NEXT;
        if (hasPrev) actions |= PlaybackStateCompat.ACTION_SKIP_TO_PREVIOUS;

        PlaybackStateCompat state = new PlaybackStateCompat.Builder()
                .setActions(actions)
                .setState(
                        playing ? PlaybackStateCompat.STATE_PLAYING : PlaybackStateCompat.STATE_PAUSED,
                        (long) (positionSec * 1000.0),
                        playing ? speed : 0.0f)
                .build();
        try {
            mediaSession.setPlaybackState(state);
        } catch (Throwable ignored) {}
    }

    private void refreshNotificationAndWidget() {
        try {
            Notification notif = buildNotification();
            NotificationManager nm = (NotificationManager) getSystemService(Context.NOTIFICATION_SERVICE);
            if (nm != null) {
                nm.notify(NOTIFICATION_ID, notif);
            }
        } catch (Throwable ignored) {}
        PlayerWidgetProvider.update(this, title, artist, playing, coverBitmap);
    }

    private Notification buildNotification() {
        PendingIntent contentIntent = null;
        Intent launch = getPackageManager().getLaunchIntentForPackage(getPackageName());
        if (launch != null) {
            launch.setFlags(Intent.FLAG_ACTIVITY_SINGLE_TOP | Intent.FLAG_ACTIVITY_CLEAR_TOP);
            contentIntent = PendingIntent.getActivity(
                    this,
                    0,
                    launch,
                    PendingIntent.FLAG_UPDATE_CURRENT | PendingIntent.FLAG_IMMUTABLE);
        }

        NotificationCompat.Builder builder = new NotificationCompat.Builder(this, CHANNEL_ID)
                .setContentTitle(title)
                .setContentText(artist)
                .setSmallIcon(R.drawable.ic_stat_music)
                .setOngoing(playing)
                .setSilent(true)
                .setCategory(NotificationCompat.CATEGORY_TRANSPORT)
                .setVisibility(NotificationCompat.VISIBILITY_PUBLIC)
                .setContentIntent(contentIntent)
                .setStyle(new androidx.media.app.NotificationCompat.MediaStyle()
                        .setMediaSession(mediaSession != null ? mediaSession.getSessionToken() : null)
                        .setShowActionsInCompactView(0, 1, 2))
                .addAction(android.R.drawable.ic_media_previous, "Previous", actionIntent(ACTION_PREV, 1))
                .addAction(
                        playing ? android.R.drawable.ic_media_pause : android.R.drawable.ic_media_play,
                        playing ? "Pause" : "Play",
                        actionIntent(ACTION_TOGGLE, 2))
                .addAction(android.R.drawable.ic_media_next, "Next", actionIntent(ACTION_NEXT, 3));

        if (coverBitmap != null && !coverBitmap.isRecycled()) {
            builder.setLargeIcon(coverBitmap);
        }
        return builder.build();
    }

    private PendingIntent actionIntent(String action, int requestCode) {
        Intent intent = new Intent(this, PlaybackService.class);
        intent.setAction(action);
        return PendingIntent.getService(
                this,
                requestCode,
                intent,
                PendingIntent.FLAG_UPDATE_CURRENT | PendingIntent.FLAG_IMMUTABLE);
    }

    private void startForegroundCompat(Notification notification) {
        try {
            if (Build.VERSION.SDK_INT >= Build.VERSION_CODES.Q) {
                startForeground(
                        NOTIFICATION_ID,
                        notification,
                        ServiceInfo.FOREGROUND_SERVICE_TYPE_MEDIA_PLAYBACK);
            } else {
                startForeground(NOTIFICATION_ID, notification);
            }
        } catch (Throwable t) {
            Log.w(TAG, "startForeground refused: " + t);
        }
    }

    private void requestAudioFocus() {
        if (audioManager == null || hasAudioFocus) return;
        try {
            AudioAttributes attrs = new AudioAttributes.Builder()
                    .setUsage(AudioAttributes.USAGE_MEDIA)
                    .setContentType(AudioAttributes.CONTENT_TYPE_MUSIC)
                    .build();
            audioFocusRequest = new AudioFocusRequest.Builder(AudioManager.AUDIOFOCUS_GAIN)
                    .setAudioAttributes(attrs)
                    .setAcceptsDelayedFocusGain(true)
                    .setWillPauseWhenDucked(false)
                    .setOnAudioFocusChangeListener(focusListener, mainHandler)
                    .build();
            int res = audioManager.requestAudioFocus(audioFocusRequest);
            hasAudioFocus = (res == AudioManager.AUDIOFOCUS_REQUEST_GRANTED);
        } catch (Throwable t) {
            Log.w(TAG, "requestAudioFocus failed", t);
        }
    }

    private void abandonAudioFocus() {
        if (audioManager == null || audioFocusRequest == null) return;
        try {
            audioManager.abandonAudioFocusRequest(audioFocusRequest);
        } catch (Throwable ignored) {}
        hasAudioFocus = false;
    }

    private void acquireLocks() {
        try {
            if (wakeLock == null) {
                PowerManager pm = (PowerManager) getSystemService(Context.POWER_SERVICE);
                if (pm != null) {
                    wakeLock = pm.newWakeLock(PowerManager.PARTIAL_WAKE_LOCK, "frf:music-playback");
                    wakeLock.setReferenceCounted(false);
                }
            }
            if (wakeLock != null && !wakeLock.isHeld()) {
                wakeLock.acquire(12 * 60 * 60 * 1000L);
            }
        } catch (Throwable ignored) {}

        try {
            if (wifiLock == null) {
                WifiManager wm = (WifiManager) getApplicationContext().getSystemService(Context.WIFI_SERVICE);
                if (wm != null) {
                    int mode = Build.VERSION.SDK_INT >= Build.VERSION_CODES.Q
                            ? WifiManager.WIFI_MODE_FULL_LOW_LATENCY
                            : WifiManager.WIFI_MODE_FULL_HIGH_PERF;
                    wifiLock = wm.createWifiLock(mode, "frf:wifi-lock");
                    wifiLock.setReferenceCounted(false);
                }
            }
            if (wifiLock != null && !wifiLock.isHeld()) {
                wifiLock.acquire();
            }
        } catch (Throwable ignored) {}
    }

    private void releaseLocks() {
        try {
            if (wakeLock != null && wakeLock.isHeld()) wakeLock.release();
        } catch (Throwable ignored) {}
        try {
            if (wifiLock != null && wifiLock.isHeld()) wifiLock.release();
        } catch (Throwable ignored) {}
    }

    private void registerNoisyReceiver() {
        if (noisyRegistered) return;
        try {
            IntentFilter filter = new IntentFilter(AudioManager.ACTION_AUDIO_BECOMING_NOISY);
            ContextCompat.registerReceiver(this, noisyReceiver, filter, ContextCompat.RECEIVER_NOT_EXPORTED);
            noisyRegistered = true;
        } catch (Throwable ignored) {}
    }

    private void unregisterNoisyReceiver() {
        if (!noisyRegistered) return;
        try {
            unregisterReceiver(noisyReceiver);
        } catch (Throwable ignored) {}
        noisyRegistered = false;
    }

    private void createChannel() {
        NotificationChannel channel = new NotificationChannel(
                CHANNEL_ID,
                "FRF Music Playback",
                NotificationManager.IMPORTANCE_LOW);
        channel.setSound(null, null);
        channel.setShowBadge(false);
        NotificationManager nm = (NotificationManager) getSystemService(Context.NOTIFICATION_SERVICE);
        if (nm != null) nm.createNotificationChannel(channel);
    }

    public void shutdownNow() {
        mainHandler.removeCallbacks(bgPollRunnable);
        abandonAudioFocus();
        releaseLocks();
        PlayerWidgetProvider.setIdle(this);
        try {
            stopForeground(STOP_FOREGROUND_REMOVE);
        } catch (Throwable ignored) {}
        stopSelf();
    }

    @Override
    public void onTaskRemoved(Intent rootIntent) {
        PlatformEvents.deliver(PlatformEvents.mediaAction("stop"));
        shutdownNow();
        super.onTaskRemoved(rootIntent);
    }

    @Override
    public void onDestroy() {
        instance = null;
        mainHandler.removeCallbacks(bgPollRunnable);
        PlayerWidgetProvider.setIdle(this);
        unregisterNoisyReceiver();
        abandonAudioFocus();
        releaseLocks();
        if (mediaSession != null) {
            try {
                mediaSession.setActive(false);
                mediaSession.release();
            } catch (Throwable ignored) {}
            mediaSession = null;
        }
        super.onDestroy();
    }

    @Nullable
    @Override
    public IBinder onBind(Intent intent) {
        return null;
    }
}
