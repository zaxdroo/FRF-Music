package com.frf.music;

import android.content.Intent;
import android.net.Uri;
import androidx.core.content.FileProvider;
import com.getcapacitor.JSObject;
import com.getcapacitor.Plugin;
import com.getcapacitor.PluginCall;
import com.getcapacitor.PluginMethod;
import com.getcapacitor.annotation.CapacitorPlugin;
import java.io.File;
import java.io.FileOutputStream;
import java.io.InputStream;
import java.net.HttpURLConnection;
import java.net.URL;
import java.security.MessageDigest;

/**
 * In-app updates: downloads a release APK, checks it against the checksum
 * GitHub publishes for it, and hands it to Android's installer. Android asks
 * to allow installs from this app the first time, and only accepts an APK
 * signed with the same key as the installed one.
 */
@CapacitorPlugin(name = "AppUpdate")
public class AppUpdatePlugin extends Plugin {

    private static final String DOWNLOAD_PREFIX =
            "https://github.com/zaxslikesu456-ship-it/FRF-Music/releases/download/";

    @PluginMethod
    public void install(PluginCall call) {
        final String url = call.getString("url", "");
        final String sha256 = call.getString("sha256", "");
        if (url == null || !url.startsWith(DOWNLOAD_PREFIX) || sha256 == null || sha256.length() != 64) {
            call.reject("Not an FRF Music release");
            return;
        }
        new Thread(() -> {
            File folder = new File(getContext().getCacheDir(), "update");
            File part = new File(folder, "update.apk.part");
            File apk = new File(folder, "FRF-Music-update.apk");
            HttpURLConnection connection = null;
            try {
                if (!folder.exists() && !folder.mkdirs()) throw new Exception("No room to download");
                connection = (HttpURLConnection) new URL(url).openConnection();
                connection.setConnectTimeout(15000);
                connection.setReadTimeout(60000);
                connection.setRequestProperty("User-Agent", "FRF-Music-updater");
                if (connection.getResponseCode() != 200) throw new Exception("Could not download");
                long total = connection.getContentLengthLong();
                MessageDigest digest = MessageDigest.getInstance("SHA-256");
                long received = 0;
                int shown = 0;
                try (InputStream in = connection.getInputStream(); FileOutputStream out = new FileOutputStream(part)) {
                    byte[] buffer = new byte[64 * 1024];
                    int n;
                    while ((n = in.read(buffer)) > 0) {
                        out.write(buffer, 0, n);
                        digest.update(buffer, 0, n);
                        received += n;
                        int percent = total > 0 ? (int) (received * 100 / total) : 0;
                        if (percent != shown) {
                            shown = percent;
                            JSObject data = new JSObject();
                            data.put("percent", percent);
                            notifyListeners("progress", data);
                        }
                    }
                }
                StringBuilder found = new StringBuilder();
                for (byte b : digest.digest()) found.append(String.format("%02x", b & 0xff));
                if (!found.toString().equalsIgnoreCase(sha256)) {
                    throw new Exception("The download did not match the release, so it was thrown away");
                }
                if (apk.exists() && !apk.delete()) throw new Exception("Could not replace the old download");
                if (!part.renameTo(apk)) throw new Exception("Could not save the download");

                Uri uri = FileProvider.getUriForFile(
                        getContext(), getContext().getPackageName() + ".fileprovider", apk);
                Intent view = new Intent(Intent.ACTION_VIEW);
                view.setDataAndType(uri, "application/vnd.android.package-archive");
                view.addFlags(Intent.FLAG_GRANT_READ_URI_PERMISSION | Intent.FLAG_ACTIVITY_NEW_TASK);
                getContext().startActivity(view);
                call.resolve();
            } catch (Exception e) {
                //noinspection ResultOfMethodCallIgnored
                part.delete();
                call.reject(e.getMessage() == null ? "Could not download the update" : e.getMessage());
            } finally {
                if (connection != null) connection.disconnect();
            }
        }, "frf-update").start();
    }
}
