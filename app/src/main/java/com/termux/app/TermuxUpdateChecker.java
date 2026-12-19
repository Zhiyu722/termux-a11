package com.termux.app;

import android.app.Activity;
import android.content.ActivityNotFoundException;
import android.content.Context;
import android.content.Intent;
import android.net.Uri;
import android.widget.Toast;

import com.termux.BuildConfig;
import com.termux.R;
import com.termux.shared.logger.Logger;
import com.termux.shared.termux.TermuxConstants;

import org.json.JSONObject;

import java.io.ByteArrayOutputStream;
import java.io.InputStream;
import java.net.HttpURLConnection;
import java.net.URL;
import java.util.Locale;
import java.util.concurrent.atomic.AtomicBoolean;

/** Checks the public Gitee update manifest without delaying terminal startup. */
final class TermuxUpdateChecker {
    private static final String LOG_TAG = "TermuxUpdateChecker";
    private static final String ENDPOINT =
        "https://gitee.com/Zhiyu722/termux-a11/raw/master/update.json";
    private static final String PREFS = "zhiyu_update_checker";
    private static final String LAST_CHECK = "last_check_ms";
    private static final String LAST_CHECK_SUCCEEDED = "last_check_succeeded";
    private static final String DISMISSED_VERSION = "dismissed_version";
    private static final long SUCCESS_INTERVAL_MS = 24L * 60L * 60L * 1000L;
    private static final long FAILURE_INTERVAL_MS = 60L * 60L * 1000L;
    private static final int MAX_RESPONSE_BYTES = 64 * 1024;
    private static final AtomicBoolean CHECK_IN_FLIGHT = new AtomicBoolean();

    private TermuxUpdateChecker() {}

    static void check(Activity activity) {
        if (activity == null || activity.isFinishing() || activity.isDestroyed() ||
            !(activity instanceof TermuxActivity) || !((TermuxActivity) activity).isVisible() ||
            !TermuxConstants.TERMUX_PREFIX_DIR.isDirectory()) return;

        Context context = activity.getApplicationContext();
        android.content.SharedPreferences preferences =
            context.getSharedPreferences(PREFS, Context.MODE_PRIVATE);
        long now = System.currentTimeMillis();
        long interval = preferences.getBoolean(LAST_CHECK_SUCCEEDED, false) ?
            SUCCESS_INTERVAL_MS : FAILURE_INTERVAL_MS;
        if (now - preferences.getLong(LAST_CHECK, 0L) < interval ||
            !CHECK_IN_FLIGHT.compareAndSet(false, true)) return;
        preferences.edit().putLong(LAST_CHECK, now).putBoolean(LAST_CHECK_SUCCEEDED, false).apply();

        new Thread(() -> {
            try {
                JSONObject update = fetchManifest();
                if (update == null) return;
                preferences.edit().putBoolean(LAST_CHECK_SUCCEEDED, true).apply();
                int versionCode = update.optInt("versionCode", 0);
                String versionName = update.optString("versionName", "");
                String apkUrl = update.optString("apkUrl", "");
                String notes = update.optString("notes", "");
                if (versionCode <= BuildConfig.VERSION_CODE || !isAllowedApkUrl(apkUrl)) return;
                if (versionCode == preferences.getInt(DISMISSED_VERSION, -1)) return;
                activity.runOnUiThread(() -> showUpdateDialog(activity, preferences, versionCode, versionName, apkUrl, notes));
            } catch (Exception e) {
                Logger.logDebug(LOG_TAG, "Update check skipped: " + e.getMessage());
            } finally {
                CHECK_IN_FLIGHT.set(false);
            }
        }, "TermuxUpdateChecker").start();
    }

    private static JSONObject fetchManifest() throws Exception {
        HttpURLConnection connection = (HttpURLConnection) new URL(ENDPOINT).openConnection();
        connection.setConnectTimeout(5000);
        connection.setReadTimeout(5000);
        connection.setInstanceFollowRedirects(true);
        connection.setRequestProperty("Accept", "application/json");
        try {
            if (connection.getResponseCode() != HttpURLConnection.HTTP_OK) return null;
            try (InputStream input = connection.getInputStream();
                 ByteArrayOutputStream output = new ByteArrayOutputStream()) {
                byte[] buffer = new byte[4096];
                int total = 0;
                int count;
                while ((count = input.read(buffer)) != -1) {
                    total += count;
                    if (total > MAX_RESPONSE_BYTES) return null;
                    output.write(buffer, 0, count);
                }
                return new JSONObject(output.toString("UTF-8"));
            }
        } finally {
            connection.disconnect();
        }
    }

    private static boolean isAllowedApkUrl(String value) {
        try {
            Uri uri = Uri.parse(value);
            String path = uri.getPath();
            String host = uri.getHost();
            boolean allowedHost = "gitee.com".equalsIgnoreCase(host) ||
                "github.com".equalsIgnoreCase(host);
            return "https".equalsIgnoreCase(uri.getScheme()) && allowedHost && path != null &&
                path.toLowerCase(Locale.US).startsWith("/zhiyu722/termux-a11/releases/download/");
        } catch (Exception ignored) {
            return false;
        }
    }

    private static void showUpdateDialog(Activity activity, android.content.SharedPreferences preferences,
                                         int versionCode, String versionName, String apkUrl, String notes) {
        if (activity.isFinishing() || activity.isDestroyed() ||
            !(activity instanceof TermuxActivity) || !((TermuxActivity) activity).isVisible()) return;
        String message = activity.getString(R.string.update_available_message,
            versionName.length() == 0 ? Integer.toString(versionCode) : versionName);
        if (notes.length() != 0) message += "\n\n" + notes;
        new android.app.AlertDialog.Builder(activity)
            .setTitle(R.string.update_available_title)
            .setMessage(message)
            .setNegativeButton(R.string.update_available_later, null)
            .setNeutralButton(R.string.update_available_ignore,
                (dialog, which) -> preferences.edit().putInt(DISMISSED_VERSION, versionCode).apply())
            .setPositiveButton(R.string.update_available_download, (dialog, which) -> {
                try {
                    activity.startActivity(new Intent(Intent.ACTION_VIEW, Uri.parse(apkUrl)));
                } catch (ActivityNotFoundException e) {
                    Toast.makeText(activity, R.string.update_available_open_failed, Toast.LENGTH_LONG).show();
                }
            })
            .show();
    }
}
