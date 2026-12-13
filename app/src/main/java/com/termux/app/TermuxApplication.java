package com.termux.app;

import android.app.Application;
import android.content.Context;
import android.os.Handler;
import android.os.Looper;

import com.termux.BuildConfig;
import com.termux.shared.errors.Error;
import com.termux.shared.logger.Logger;
import com.termux.shared.termux.TermuxBootstrap;
import com.termux.shared.termux.TermuxConstants;
import com.termux.shared.termux.crash.TermuxCrashUtils;
import com.termux.shared.termux.file.TermuxFileUtils;
import com.termux.shared.termux.settings.preferences.TermuxAppSharedPreferences;
import com.termux.shared.termux.settings.properties.TermuxAppSharedProperties;
import com.termux.shared.termux.shell.command.environment.TermuxShellEnvironment;
import com.termux.shared.termux.shell.am.TermuxAmSocketServer;
import com.termux.shared.termux.shell.TermuxShellManager;
import com.termux.shared.termux.theme.TermuxThemeUtils;

import java.util.ArrayList;

public class TermuxApplication extends Application {

    private static final String LOG_TAG = "TermuxApplication";

    // All callbacks and registration run on the main looper. Null means ready.
    private ArrayList<Runnable> waitingForEnvironment = new ArrayList<>();

    void whenEnvironmentReady(Runnable action) {
        if (waitingForEnvironment == null) action.run();
        else waitingForEnvironment.add(action);
    }

    void cancelWhenReady(Runnable action) {
        if (waitingForEnvironment != null) waitingForEnvironment.remove(action);
    }

    private void environmentReady() {
        ArrayList<Runnable> waiting = waitingForEnvironment;
        waitingForEnvironment = null;
        for (Runnable action : waiting) action.run();
    }

    @Override
    public void onCreate() {
        super.onCreate();

        Context context = getApplicationContext();

        // Set crash handler for the app
        TermuxCrashUtils.setDefaultCrashHandler(this);

        // Set log config for the app
        setLogConfig(context);

        Logger.logDebug("Starting Application");

        // Set TermuxBootstrap.TERMUX_APP_PACKAGE_MANAGER and TermuxBootstrap.TERMUX_APP_PACKAGE_VARIANT
        TermuxBootstrap.setTermuxPackageManagerAndVariant(BuildConfig.TERMUX_PACKAGE_VARIANT);

        // Init app wide SharedProperties loaded from termux.properties
        TermuxAppSharedProperties properties = TermuxAppSharedProperties.init(context);

        // Init app wide shell manager
        TermuxShellManager.init(context);

        // Set NightMode.APP_NIGHT_MODE
        TermuxThemeUtils.setAppNightMode(properties.getNightMode());

        // Package metadata, signing digest and termux.env I/O can overlap view inflation.
        // Publish completion before the installer can replace the prefix or start the first shell.
        Handler main = new Handler(Looper.getMainLooper());
        new Thread(() -> {
            try {
                prepareEnvironment(context);
            } catch (RuntimeException e) {
                // Sessions can still obtain their environment on demand.
                Logger.logStackTraceWithMessage(LOG_TAG, "Could not prepare shell environment", e);
            } finally {
                main.post(this::environmentReady);
            }
        }, "TermuxEnvironment").start();
    }

    private static void prepareEnvironment(Context context) {
        // Check and create termux files directory. If failed to access it like in case of secondary
        // user or external sd card installation, then don't run files directory related code
        Error error = TermuxFileUtils.isTermuxFilesDirectoryAccessible(context, true, true);
        boolean isTermuxFilesDirectoryAccessible = error == null;
        if (isTermuxFilesDirectoryAccessible) {
            Logger.logInfo(LOG_TAG, "Termux files directory is accessible");

            error = TermuxFileUtils.isAppsTermuxAppDirectoryAccessible(true, true);
            if (error != null) {
                Logger.logErrorExtended(LOG_TAG, "Create apps/termux-app directory failed\n" + error);
                return;
            }

            // Setup termux-am-socket server
            TermuxAmSocketServer.setupTermuxAmSocketServer(context);
        } else {
            Logger.logErrorExtended(LOG_TAG, "Termux files directory is not accessible\n" + error);
        }

        TermuxShellEnvironment.init(context);
        if (isTermuxFilesDirectoryAccessible) TermuxShellEnvironment.writeEnvironmentToFile(context);
    }

    public static void setLogConfig(Context context) {
        Logger.setDefaultLogTag(TermuxConstants.TERMUX_APP_NAME);

        // Load the log level from shared preferences and set it to the {@link Logger.CURRENT_LOG_LEVEL}
        TermuxAppSharedPreferences preferences = TermuxAppSharedPreferences.build(context);
        if (preferences == null) return;
        Logger.setLogLevel(null, preferences.getLogLevel());
    }

}
