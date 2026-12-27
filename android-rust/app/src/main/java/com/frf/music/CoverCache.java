package com.frf.music;

import android.content.Context;
import android.graphics.Bitmap;
import android.graphics.BitmapFactory;
import android.util.Base64;
import java.io.ByteArrayOutputStream;
import java.io.File;
import java.io.FileOutputStream;
import java.io.InputStream;
import java.net.HttpURLConnection;
import java.net.URL;
import java.util.Arrays;
import java.util.Comparator;

/**
 * Lightweight on-disk cover art loader for the MediaSession, lock screen,
 * notification and home-screen widget. Prefers local files already cached by
 * Rust, falling back to cached HTTP downloads.
 */
final class CoverCache {
    private static final int MAX_FILES = 600;
    private static final int MAX_BYTES = 4 * 1024 * 1024;
    private static final int MAX_DIM = 512;

    private CoverCache() {}

    /** Loads cover art from a local path, data URI, or cached HTTP(S) URL. Blocking. */
    static Bitmap load(Context context, String coverPath, String coverUrl) {
        if (coverPath != null && !coverPath.isEmpty()) {
            File local = new File(coverPath);
            if (local.exists() && local.isFile() && local.length() > 0) {
                Bitmap bmp = decodeScaledFile(local.getAbsolutePath());
                if (bmp != null) return bmp;
            }
        }
        if (coverUrl == null || coverUrl.isEmpty()) return null;

        if (coverUrl.startsWith("data:image")) {
            try {
                int comma = coverUrl.indexOf(',');
                if (comma > 0) {
                    byte[] bytes = Base64.decode(coverUrl.substring(comma + 1), Base64.DEFAULT);
                    return decodeScaledBytes(bytes);
                }
            } catch (Throwable ignored) {}
            return null;
        }

        if (coverUrl.startsWith("/") || coverUrl.startsWith("file://")) {
            String p = coverUrl.startsWith("file://") ? coverUrl.substring(7) : coverUrl;
            return decodeScaledFile(p);
        }

        File cached = ensureUrlCached(context, coverUrl);
        if (cached == null) return null;
        Bitmap bmp = decodeScaledFile(cached.getAbsolutePath());
        if (bmp == null) {
            cached.delete();
        }
        return bmp;
    }

    private static File fileFor(Context context, String url) {
        File dir = new File(context.getCacheDir(), "media_covers");
        if (!dir.exists()) dir.mkdirs();
        return new File(dir, Integer.toHexString(url.hashCode()) + "_" + url.length() + ".img");
    }

    private static File ensureUrlCached(Context context, String url) {
        File file = fileFor(context, url);
        if (file.exists() && file.length() > 0) {
            file.setLastModified(System.currentTimeMillis());
            return file;
        }
        byte[] data = download(url);
        if (data == null || !looksLikeImage(data)) return null;
        try (FileOutputStream out = new FileOutputStream(file)) {
            out.write(data);
        } catch (Exception e) {
            file.delete();
            return null;
        }
        prune(context);
        return file;
    }

    private static Bitmap decodeScaledFile(String path) {
        try {
            BitmapFactory.Options bounds = new BitmapFactory.Options();
            bounds.inJustDecodeBounds = true;
            BitmapFactory.decodeFile(path, bounds);
            if (bounds.outWidth <= 0 || bounds.outHeight <= 0) return null;

            BitmapFactory.Options opts = new BitmapFactory.Options();
            opts.inSampleSize = computeSampleSize(bounds.outWidth, bounds.outHeight, MAX_DIM);
            return BitmapFactory.decodeFile(path, opts);
        } catch (Throwable t) {
            return null;
        }
    }

    private static Bitmap decodeScaledBytes(byte[] bytes) {
        try {
            BitmapFactory.Options bounds = new BitmapFactory.Options();
            bounds.inJustDecodeBounds = true;
            BitmapFactory.decodeByteArray(bytes, 0, bytes.length, bounds);
            if (bounds.outWidth <= 0 || bounds.outHeight <= 0) return null;

            BitmapFactory.Options opts = new BitmapFactory.Options();
            opts.inSampleSize = computeSampleSize(bounds.outWidth, bounds.outHeight, MAX_DIM);
            return BitmapFactory.decodeByteArray(bytes, 0, bytes.length, opts);
        } catch (Throwable t) {
            return null;
        }
    }

    private static int computeSampleSize(int w, int h, int maxDim) {
        int sample = 1;
        while ((w / sample) > maxDim * 2 || (h / sample) > maxDim * 2) {
            sample *= 2;
        }
        return sample;
    }

    private static boolean looksLikeImage(byte[] data) {
        BitmapFactory.Options opts = new BitmapFactory.Options();
        opts.inJustDecodeBounds = true;
        BitmapFactory.decodeByteArray(data, 0, data.length, opts);
        return opts.outWidth > 0 && opts.outHeight > 0;
    }

    private static byte[] download(String urlStr) {
        HttpURLConnection conn = null;
        try {
            conn = (HttpURLConnection) new URL(urlStr).openConnection();
            conn.setConnectTimeout(8000);
            conn.setReadTimeout(8000);
            conn.setInstanceFollowRedirects(true);
            if (conn.getResponseCode() / 100 != 2) return null;
            try (InputStream in = conn.getInputStream()) {
                ByteArrayOutputStream buf = new ByteArrayOutputStream();
                byte[] chunk = new byte[8192];
                int n;
                while ((n = in.read(chunk)) > 0) {
                    buf.write(chunk, 0, n);
                    if (buf.size() > MAX_BYTES) return null;
                }
                return buf.toByteArray();
            }
        } catch (Exception e) {
            return null;
        } finally {
            if (conn != null) conn.disconnect();
        }
    }

    private static void prune(Context context) {
        File[] files = new File(context.getCacheDir(), "media_covers").listFiles();
        if (files == null || files.length <= MAX_FILES) return;
        Arrays.sort(files, Comparator.comparingLong(File::lastModified));
        for (int i = 0; i < files.length - MAX_FILES; i++) {
            files[i].delete();
        }
    }
}
