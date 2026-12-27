# ---- FRF Music Pure-Rust Android ProGuard/R8 rules ----

# Keep all app shell classes and JNI native methods intact.
-keep class com.frf.music.** { *; }

# Keep MediaStyle notification compatibility classes.
-keep class androidx.media.app.NotificationCompat$MediaStyle { *; }
-keep class android.support.v4.media.** { *; }
