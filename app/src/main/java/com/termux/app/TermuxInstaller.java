package com.termux.app;

import android.app.Activity;
import android.app.AlertDialog;
import android.app.ProgressDialog;
import android.content.Context;
import android.os.Build;
import android.os.Environment;
import android.system.Os;
import android.util.Pair;
import android.view.WindowManager;

import com.termux.R;
import com.termux.BuildConfig;
import com.termux.shared.file.FileUtils;
import com.termux.shared.termux.crash.TermuxCrashUtils;
import com.termux.shared.termux.file.TermuxFileUtils;
import com.termux.shared.interact.MessageDialogUtils;
import com.termux.shared.logger.Logger;
import com.termux.shared.markdown.MarkdownUtils;
import com.termux.shared.errors.Error;
import com.termux.shared.android.PackageUtils;
import com.termux.shared.shell.command.ExecutionCommand;
import com.termux.shared.shell.command.ExecutionCommand.Runner;
import com.termux.shared.shell.command.runner.app.AppShell;
import com.termux.shared.termux.TermuxConstants;
import com.termux.shared.termux.TermuxBootstrap;
import com.termux.shared.termux.TermuxUtils;
import com.termux.shared.termux.shell.command.environment.TermuxShellEnvironment;

import java.io.BufferedReader;
import java.io.BufferedOutputStream;
import java.io.ByteArrayOutputStream;
import java.io.File;
import java.io.FileInputStream;
import java.io.FileOutputStream;
import java.io.IOException;
import java.io.InputStream;
import java.io.InputStreamReader;
import java.nio.charset.StandardCharsets;
import java.nio.ByteBuffer;
import java.util.ArrayList;
import java.util.List;
import java.util.zip.ZipEntry;
import java.util.zip.ZipInputStream;

import static com.termux.shared.termux.TermuxConstants.TERMUX_PREFIX_DIR;
import static com.termux.shared.termux.TermuxConstants.TERMUX_PREFIX_DIR_PATH;
import static com.termux.shared.termux.TermuxConstants.TERMUX_STAGING_PREFIX_DIR;
import static com.termux.shared.termux.TermuxConstants.TERMUX_STAGING_PREFIX_DIR_PATH;

/**
 * Install the Termux bootstrap packages if necessary by following the below steps:
 * <p/>
 * (1) If $PREFIX already exist, assume that it is correct and be done. Note that this relies on that we do not create a
 * broken $PREFIX directory below.
 * <p/>
 * (2) A progress dialog is shown with "Installing..." message and a spinner.
 * <p/>
 * (3) A staging directory, $STAGING_PREFIX, is cleared if left over from broken installation below.
 * <p/>
 * (4) The zip file is loaded from a shared library.
 * <p/>
 * (5) The zip, containing entries relative to the $PREFIX, is is downloaded and extracted by a zip input stream
 * continuously encountering zip file entries:
 * <p/>
 * (5.1) If the zip entry encountered is SYMLINKS.txt, go through it and remember all symlinks to setup.
 * <p/>
 * (5.2) For every other zip entry, extract it into $STAGING_PREFIX and set execute permissions if necessary.
 */
final class TermuxInstaller {

    private static final String LOG_TAG = "TermuxInstaller";

    /** The path of the apt sources list file, relative to the termux prefix directory. */
    private static final String APT_SOURCES_LIST_FILE_RELATIVE_PATH = "etc/apt/sources.list";

    /** Standard Termux repositories contain binaries for com.termux, not this private prefix. */
    private static final String DEFAULT_APT_SOURCES_LIST =
        "# com.zhiyu.termux requires packages built for /data/data/com.zhiyu.termux/files/usr.\n" +
        "# The dpkg compatibility wrapper translates official package archive paths.\n";

    /** Install the apt/dpkg path translation used by renamed application builds. */
    private static void installDpkgPrivatePrefixCompatibility(Context context) throws Exception {
        File libexec = new File(TERMUX_PREFIX_DIR, "libexec");
        File aptParts = new File(TERMUX_PREFIX_DIR, "etc/apt/apt.conf.d");
        if (!libexec.exists() && !libexec.mkdirs() && !libexec.isDirectory())
            throw new IOException("Could not create dpkg compatibility directory");
        if (!aptParts.exists() && !aptParts.mkdirs() && !aptParts.isDirectory())
            throw new IOException("Could not create apt configuration directory");

        File wrapper = new File(libexec, "zhiyu-dpkg");
        File config = new File(aptParts, "99zhiyu-private-prefix.conf");
        // Prefer the Rust implementation when the build generated it. Keep the shell
        // implementation as a compatibility fallback for APKs built without Rust.
        String wrapperAsset = assetExists(context, "zhiyu-dpkg")
            ? "zhiyu-dpkg" : "zhiyu-dpkg-wrapper.sh";
        copyAssetAtomically(context, wrapperAsset, wrapper, 0700);
        if (wrapperAsset.equals("zhiyu-dpkg"))
            copyAssetAtomically(context, "zhiyu-guest-enter", new File(libexec, "zhiyu-guest-enter"), 0700);
        copyAssetAtomically(context, "zhiyu-apt-private-prefix.conf", config, 0600);
        File privateTools = new File(libexec, "zhiyu-private-tools");
        if (!privateTools.isDirectory() && !privateTools.mkdirs())
            throw new IOException("Could not create private package tools directory");
        File helpers = new File(libexec, "zhiyu-dpkg-helpers");
        if (!helpers.isDirectory() && !helpers.mkdirs())
            throw new IOException("Could not create private package helpers directory");
        String[] toolNames = {"dpkg", "dpkg-deb", "dpkg-query", "dpkg-divert",
            "dpkg-trigger", "dpkg-split", "update-alternatives", "start-stop-daemon"};
        for (String tool : toolNames) {
            String asset = "zhiyu-private-tools/" + tool;
            copyAssetAtomically(context, asset, new File(privateTools, tool), 0700);
            copyAssetAtomically(context, tool.equals("dpkg") ? wrapperAsset : asset,
                new File(TERMUX_PREFIX_DIR, "bin/" + tool), 0700);
            if (!tool.equals("dpkg"))
                copyAssetAtomically(context, asset, new File(helpers, tool), 0700);
        }
        // Android asset copying is the only bridge here; runtime dispatch and
        // transaction protection are implemented in the Rust wrapper.
        try (BufferedReader input = new BufferedReader(new InputStreamReader(
                context.getAssets().open("zhiyu-private-runtime/manifest"), StandardCharsets.UTF_8))) {
            String relative;
            while ((relative = input.readLine()) != null) {
                if (relative.isEmpty() || relative.startsWith("/") || relative.contains(".."))
                    throw new IOException("Invalid private runtime asset path");
                File saved = new File(libexec, "zhiyu-private-runtime/" + relative);
                File installed = new File(TERMUX_PREFIX_DIR, relative);
                if (!saved.getParentFile().isDirectory() && !saved.getParentFile().mkdirs())
                    throw new IOException("Could not create protected APT directory");
                if (!installed.getParentFile().isDirectory() && !installed.getParentFile().mkdirs())
                    throw new IOException("Could not create APT runtime directory");
                String asset = "zhiyu-private-runtime/" + relative;
                copyAssetAtomically(context, asset, saved, 0700);
                boolean rustEntry = relative.startsWith("bin/") && !relative.equals("bin/apt-key")
                    && wrapperAsset.equals("zhiyu-dpkg");
                copyAssetAtomically(context, rustEntry ? wrapperAsset : asset, installed, 0700);
            }
        }
        copyAssetAtomically(context, "zhiyu-private-runtime/manifest",
            new File(libexec, "zhiyu-private-runtime/manifest"), 0600);
        File profileParts = new File(TERMUX_PREFIX_DIR, "etc/profile.d");
        if (!profileParts.isDirectory() && !profileParts.mkdirs())
            throw new IOException("Could not create shell profile directory");
        copyAssetAtomically(context, "zhiyu-library-path.sh",
            new File(profileParts, "00-zhiyu-library-path.sh"), 0600);
        if (wrapperAsset.equals("zhiyu-dpkg")) {
            ProcessBuilder repair = new ProcessBuilder(wrapper.getAbsolutePath(), "--zhiyu-repair-runtime");
            repair.environment().put("TERMUX_PREFIX", TERMUX_PREFIX_DIR.getAbsolutePath());
            repair.environment().put("LD_LIBRARY_PATH", new File(TERMUX_PREFIX_DIR, "lib").getAbsolutePath());
            repair.redirectErrorStream(true);
            Process process = repair.start();
            StringBuilder details = new StringBuilder();
            try (BufferedReader output = new BufferedReader(new InputStreamReader(process.getInputStream(), StandardCharsets.UTF_8))) {
                String line;
                while ((line = output.readLine()) != null) details.append(line).append('\n');
            }
            if (process.waitFor() != 0) throw new IOException("Runtime migration failed: " + details);
        }
        File marker = new File(TERMUX_PREFIX_DIR, "etc/.zhiyu-dpkg-prefix-v1");
        if (!marker.exists()) {
            try (FileOutputStream output = new FileOutputStream(marker)) {
                output.write("1\n".getBytes(StandardCharsets.UTF_8));
            }
        }
    }

    private static void copyAssetAtomically(Context context, String assetName, File destination, int mode) throws Exception {
        File temporary = new File(destination.getPath() + ".tmp");
        try (InputStream input = context.getAssets().open(assetName);
             FileOutputStream output = new FileOutputStream(temporary)) {
            byte[] buffer = new byte[8192];
            int count;
            while ((count = input.read(buffer)) != -1) output.write(buffer, 0, count);
            output.getFD().sync();
        }
        Os.chmod(temporary.getPath(), mode);
        Os.rename(temporary.getPath(), destination.getPath());
    }

    private static boolean assetExists(Context context, String assetName) {
        try (InputStream input = context.getAssets().open(assetName)) {
            return true;
        } catch (IOException ignored) {
            return false;
        }
    }

    /** Repair only known bootstrap scripts; never rewrite user files or native binaries. */
    private static void repairLegacyBootstrapScripts(Context context) throws Exception {
        File marker = new File(TERMUX_PREFIX_DIR, "etc/.zhiyu-prefix-repair-v3");
        if (marker.exists()) return;
        // Older bootstrap scripts also hardcoded Android's app cache path, outside $PREFIX.
        String oldAppDataDir = "/data/data/com.termux";
        String newAppDataDir = TermuxConstants.TERMUX_INTERNAL_PRIVATE_APP_DATA_DIR_PATH;
        String[][] replacements = {
            {oldAppDataDir, newAppDataDir},
            {"com.termux.app.reload_style", TermuxConstants.TERMUX_PACKAGE_NAME + ".app.reload_style"},
            {"com.termux.service_wake_lock", TermuxConstants.TERMUX_PACKAGE_NAME + ".service_wake_lock"},
            {"com.termux.service_wake_unlock", TermuxConstants.TERMUX_PACKAGE_NAME + ".service_wake_unlock"},
            {"com.termux/com.termux.app.TermuxOpenReceiver", TermuxConstants.TERMUX_PACKAGE_NAME + "/com.termux.app.TermuxOpenReceiver"},
            {"com.termux/com.termux.app.TermuxService", TermuxConstants.TERMUX_PACKAGE_NAME + "/com.termux.app.TermuxService"},
            {"\"com.termux\"", "\"" + TermuxConstants.TERMUX_PACKAGE_NAME + "\""},
            {"(com.termux;", "(" + TermuxConstants.TERMUX_PACKAGE_NAME + ";"}
        };
        String[] paths = {
            "bin/chsh", "bin/dalvikvm", "bin/termux-setup-storage", "bin/termux-reload-settings",
            "bin/termux-open", "bin/termux-wake-lock", "bin/termux-wake-unlock", "bin/pkg",
            "bin/login", "bin/termux-backup", "bin/termux-info", "bin/termux-fix-shebang",
            "bin/termux-reset", "bin/termux-exec-ld-preload-lib", "bin/termux-change-repo",
            "bin/termux-restore", "etc/profile.d/init-termux-properties.sh",
            "etc/termux-login.sh", "etc/motd.sh"
        };
        boolean repaired = new File(TERMUX_PREFIX_DIR, "bin/login.zhiyu-prefix-backup").exists();
        for (String path : paths) {
            File file = new File(TERMUX_PREFIX_DIR, path);
            if (!file.isFile() || file.length() > 1024 * 1024) continue;
            byte[] original;
            try (InputStream input = new FileInputStream(file)) {
                original = readBootstrapText(input);
            }
            String text = new String(original, StandardCharsets.UTF_8);
            if (text.indexOf('\0') >= 0) continue;
            String repairedText = text;
            for (String[] replacement : replacements)
                repairedText = repairedText.replace(replacement[0], replacement[1]);
            if (repairedText.equals(text)) continue;
            replaceBootstrapText(file, repairedText.getBytes(StandardCharsets.UTF_8));
            repaired = true;
        }
        if (repaired) {
            try (InputStream input = context.getAssets().open("zhiyu-motd.txt")) {
                replaceBootstrapText(new File(TERMUX_PREFIX_DIR, "etc/motd"), readBootstrapText(input));
            }
            File motdScript = new File(TERMUX_PREFIX_DIR, "etc/motd.sh");
            if (motdScript.isFile()) {
                replaceBootstrapText(motdScript, ("#!" + TERMUX_PREFIX_DIR_PATH +
                    "/bin/sh\ncat " + TERMUX_PREFIX_DIR_PATH + "/etc/motd\n").getBytes(StandardCharsets.UTF_8));
            }
        }
        try (FileOutputStream output = new FileOutputStream(marker)) {
            output.write("3\n".getBytes(StandardCharsets.UTF_8));
        }
    }

    private static byte[] readBootstrapText(InputStream input) throws IOException {
        ByteArrayOutputStream output = new ByteArrayOutputStream();
        byte[] buffer = new byte[8192];
        int count;
        while ((count = input.read(buffer)) != -1) output.write(buffer, 0, count);
        return output.toByteArray();
    }

    private static void replaceBootstrapText(File file, byte[] data) throws Exception {
        File backup = new File(file.getPath() + ".zhiyu-prefix-backup");
        int mode = file.exists() ? Os.stat(file.getPath()).st_mode & 0777 : 0600;
        if (file.exists() && !backup.exists()) {
            try (InputStream input = new FileInputStream(file);
                 FileOutputStream output = new FileOutputStream(backup)) {
                output.write(readBootstrapText(input));
                output.getFD().sync();
            }
            Os.chmod(backup.getPath(), mode);
        }
        File temporary = new File(file.getPath() + ".zhiyu-repair-tmp");
        try (FileOutputStream output = new FileOutputStream(temporary)) {
            output.write(data);
            output.getFD().sync();
        }
        Os.chmod(temporary.getPath(), mode);
        Os.rename(temporary.getPath(), file.getPath());
    }

    /** Remove optional package-indexing tools from older bootstraps when their clang dependency is absent. */
    private static void repairBrokenDpkgIndexPackages(Activity activity, Runnable whenDone) {
        File marker = new File(TERMUX_PREFIX_DIR, "etc/.zhiyu-dpkg-index-repair-v1");
        if (marker.exists()) {
            whenDone.run();
            return;
        }

        File statusFile = new File(TERMUX_PREFIX_DIR, "var/lib/dpkg/status");
        try {
            String status;
            try (InputStream input = new FileInputStream(statusFile)) {
                status = new String(readBootstrapText(input), StandardCharsets.UTF_8);
            }
            boolean hasDpkgPerl = isPackageInstalled(status, "dpkg-perl");
            boolean hasDpkgScanpackages = isPackageInstalled(status, "dpkg-scanpackages");
            boolean hasClang = isPackageInstalled(status, "clang");
            boolean broken = (hasDpkgPerl && !hasClang) || (hasDpkgScanpackages && !hasDpkgPerl);
            if (!broken) {
                marker.createNewFile();
                whenDone.run();
                return;
            }

            List<String> packagesToRemove = new ArrayList<>(2);
            if (hasDpkgScanpackages) packagesToRemove.add("dpkg-scanpackages");
            if (hasDpkgPerl) packagesToRemove.add("dpkg-perl");
            StringBuilder manualCommand = new StringBuilder("dpkg --force-depends --remove");
            for (String packageName : packagesToRemove) manualCommand.append(' ').append(packageName);
            String manualCommandText = manualCommand.toString();
            Logger.logInfo(LOG_TAG, "Removing optional dpkg index packages with missing dependencies: " + packagesToRemove);
            ProgressDialog progress = ProgressDialog.show(activity, null,
                activity.getString(R.string.bootstrap_repair_optional_packages_body), true, false);
            new Thread(() -> {
                String failure = null;
                try {
                    String[] arguments = new String[packagesToRemove.size() + 2];
                    arguments[0] = "--force-depends";
                    arguments[1] = "--remove";
                    for (int i = 0; i < packagesToRemove.size(); i++)
                        arguments[i + 2] = packagesToRemove.get(i);
                    ExecutionCommand command = new ExecutionCommand(-1,
                        TermuxConstants.TERMUX_BIN_PREFIX_DIR_PATH + "/dpkg", arguments, null,
                        TermuxConstants.TERMUX_HOME_DIR_PATH, Runner.APP_SHELL.getName(), false);
                    command.setShellCommandShellEnvironment = true;
                    AppShell appShell = AppShell.execute(activity, command, null,
                        new TermuxShellEnvironment(), null, true);
                    if (appShell == null || !Integer.valueOf(0).equals(command.resultData.exitCode))
                        throw new IOException("dpkg exited with code " + command.resultData.exitCode);

                    String updatedStatus;
                    try (InputStream input = new FileInputStream(statusFile)) {
                        updatedStatus = new String(readBootstrapText(input), StandardCharsets.UTF_8);
                    }
                    if (isPackageInstalled(updatedStatus, "dpkg-perl") ||
                        isPackageInstalled(updatedStatus, "dpkg-scanpackages"))
                        throw new IOException("dpkg still reports an optional package as installed");
                    if (!marker.createNewFile() && !marker.exists())
                        throw new IOException("could not create package repair marker");
                } catch (Exception e) {
                    failure = e.getMessage() == null ? e.toString() : e.getMessage();
                    Logger.logErrorExtended(LOG_TAG, "Could not repair optional dpkg index packages: " + e);
                }

                final String finalFailure = failure;
                activity.runOnUiThread(() -> {
                    if (activity.isFinishing() || activity.isDestroyed()) return;
                    progress.dismiss();
                    if (finalFailure == null) {
                        whenDone.run();
                    } else {
                        new AlertDialog.Builder(activity)
                            .setTitle(R.string.bootstrap_error_title)
                            .setMessage(activity.getString(R.string.bootstrap_repair_optional_packages_failed,
                                finalFailure, manualCommandText))
                            .setPositiveButton(android.R.string.ok, (dialog, which) -> whenDone.run())
                            .setCancelable(false)
                            .show();
                    }
                });
            }, "zhiyu-dpkg-index-repair").start();
        } catch (Exception e) {
            Logger.logErrorExtended(LOG_TAG, "Could not inspect dpkg package status: " + e);
            whenDone.run();
        }
    }

    private static boolean isPackageInstalled(String status, String packageName) {
        for (String paragraph : status.split("\\n[ \\t]*\\n")) {
            String name = null;
            String state = null;
            for (String line : paragraph.split("\\n")) {
                if (line.startsWith("Package: ")) name = line.substring("Package: ".length()).trim();
                else if (line.startsWith("Status: ")) state = line.substring("Status: ".length()).trim();
            }
            if (packageName.equals(name)) return "install ok installed".equals(state);
        }
        return false;
    }

    /** Performs bootstrap setup if necessary. */
    static void setupBootstrapIfNeeded(final Activity activity, final Runnable whenDone) {
        String bootstrapErrorMessage;
        Error filesDirectoryAccessibleError;

        // This will also call Context.getFilesDir(), which should ensure that termux files directory
        // is created if it does not already exist
        filesDirectoryAccessibleError = TermuxFileUtils.isTermuxFilesDirectoryAccessible(activity, true, true);
        boolean isFilesDirectoryAccessible = filesDirectoryAccessibleError == null;

        // Termux can only be run as the primary user (device owner) since only that
        // account has the expected file system paths. Verify that:
        if (Build.VERSION.SDK_INT >= Build.VERSION_CODES.N && !PackageUtils.isCurrentUserThePrimaryUser(activity)) {
            bootstrapErrorMessage = activity.getString(R.string.bootstrap_error_not_primary_user_message,
                MarkdownUtils.getMarkdownCodeForString(TERMUX_PREFIX_DIR_PATH, false));
            Logger.logError(LOG_TAG, "isFilesDirectoryAccessible: " + isFilesDirectoryAccessible);
            Logger.logError(LOG_TAG, bootstrapErrorMessage);
            sendBootstrapCrashReportNotification(activity, bootstrapErrorMessage);
            MessageDialogUtils.exitAppWithErrorMessage(activity,
                activity.getString(R.string.bootstrap_error_title),
                bootstrapErrorMessage);
            return;
        }

        if (!isFilesDirectoryAccessible) {
            bootstrapErrorMessage = Error.getMinimalErrorString(filesDirectoryAccessibleError);
            //noinspection SdCardPath
            if (PackageUtils.isAppInstalledOnExternalStorage(activity) &&
                !TermuxConstants.TERMUX_FILES_DIR_PATH.equals(activity.getFilesDir().getAbsolutePath().replaceAll("^/data/user/0/", "/data/data/"))) {
                bootstrapErrorMessage += "\n\n" + activity.getString(R.string.bootstrap_error_installed_on_portable_sd,
                    MarkdownUtils.getMarkdownCodeForString(TERMUX_PREFIX_DIR_PATH, false));
            }

            Logger.logError(LOG_TAG, bootstrapErrorMessage);
            sendBootstrapCrashReportNotification(activity, bootstrapErrorMessage);
            MessageDialogUtils.showMessage(activity,
                activity.getString(R.string.bootstrap_error_title),
                bootstrapErrorMessage, null);
            return;
        }

        // Check if the bootstrap variant included in the APK is compatible with the Android version of the
        // device. The bootstrap binaries are compiled for a specific Android version range, so if they are
        // run on a version outside of it, they will fail with hard to debug errors instead of a clear message.
        if (!checkIfMinOrMaxSdkVersionIsIncompatible(activity,
            BuildConfig.TERMUX_APP__BOOTSTRAP_MIN_SDK, BuildConfig.TERMUX_APP__BOOTSTRAP_MIN_RELEASE,
            BuildConfig.TERMUX_APP__BOOTSTRAP_MAX_SDK, BuildConfig.TERMUX_APP__BOOTSTRAP_MAX_RELEASE)) {
            return;
        }

        // If prefix directory exists, even if its a symlink to a valid directory and symlink is not broken/dangling
        if (FileUtils.directoryFileExists(TERMUX_PREFIX_DIR_PATH, true)) {
            if (TermuxFileUtils.isTermuxPrefixDirectoryEmpty()) {
                Logger.logInfo(LOG_TAG, "The termux prefix directory \"" + TERMUX_PREFIX_DIR_PATH + "\" exists but is empty or only contains specific unimportant files.");
            } else {
                try {
                    repairLegacyBootstrapScripts(activity);
                    installDpkgPrivatePrefixCompatibility(activity);
                } catch (Exception e) {
                    showBootstrapErrorDialog(activity, whenDone,
                        "Could not repair bootstrap scripts: " + e);
                    return;
                }
                repairBrokenDpkgIndexPackages(activity, whenDone);
                return;
            }
        } else if (FileUtils.fileExists(TERMUX_PREFIX_DIR_PATH, false)) {
            Logger.logInfo(LOG_TAG, "The termux prefix directory \"" + TERMUX_PREFIX_DIR_PATH + "\" does not exist but another file exists at its destination.");
        }

        final ProgressDialog progress = ProgressDialog.show(activity, null, activity.getString(R.string.bootstrap_installer_body), true, false);
        new Thread() {
            @Override
            public void run() {
                try {
                    Logger.logInfo(LOG_TAG, "Installing " + TermuxConstants.TERMUX_APP_NAME + " bootstrap packages.");

                    Error error;

                    // Delete prefix staging directory or any file at its destination
                    error = FileUtils.deleteFile("termux prefix staging directory", TERMUX_STAGING_PREFIX_DIR_PATH, true);
                    if (error != null) {
                        showBootstrapErrorDialog(activity, whenDone, Error.getErrorMarkdownString(error));
                        return;
                    }

                    // Delete prefix directory or any file at its destination
                    error = FileUtils.deleteFile("termux prefix directory", TERMUX_PREFIX_DIR_PATH, true);
                    if (error != null) {
                        showBootstrapErrorDialog(activity, whenDone, Error.getErrorMarkdownString(error));
                        return;
                    }

                    // Create prefix staging directory if it does not already exist and set required permissions
                    error = TermuxFileUtils.isTermuxPrefixStagingDirectoryAccessible(true, true);
                    if (error != null) {
                        showBootstrapErrorDialog(activity, whenDone, Error.getErrorMarkdownString(error));
                        return;
                    }

                    // Create prefix directory if it does not already exist and set required permissions
                    error = TermuxFileUtils.isTermuxPrefixDirectoryAccessible(true, true);
                    if (error != null) {
                        showBootstrapErrorDialog(activity, whenDone, Error.getErrorMarkdownString(error));
                        return;
                    }

                    Logger.logInfo(LOG_TAG, "Extracting bootstrap zip to prefix staging directory \"" + TERMUX_STAGING_PREFIX_DIR_PATH + "\".");

                    // Keep inflation and disk writes in larger blocks. The archive is embedded in
                    // native memory so it can be streamed without first copying ~110 MB to the heap.
                    final byte[] buffer = new byte[64 * 1024];
                    final List<Pair<String, String>> symlinks = new ArrayList<>(50);

                    try (ZipInputStream zipInput = new ZipInputStream(new BootstrapArchiveInputStream(loadZipBuffer()))) {
                        ZipEntry zipEntry;
                        while ((zipEntry = zipInput.getNextEntry()) != null) {
                            if (zipEntry.getName().equals("SYMLINKS.txt")) {
                                BufferedReader symlinksReader = new BufferedReader(new InputStreamReader(zipInput));
                                String line;
                                while ((line = symlinksReader.readLine()) != null) {
                                    String[] parts = line.split("←");
                                    if (parts.length != 2)
                                        throw new RuntimeException("Malformed symlink line: " + line);
                                    String oldPath = parts[0];
                                    String newPath = TERMUX_STAGING_PREFIX_DIR_PATH + "/" + parts[1];
                                    symlinks.add(Pair.create(oldPath, newPath));

                                    error = ensureDirectoryExists(new File(newPath).getParentFile());
                                    if (error != null) {
                                        showBootstrapErrorDialog(activity, whenDone, Error.getErrorMarkdownString(error));
                                        return;
                                    }
                                }
                            } else {
                                String zipEntryName = zipEntry.getName();
                                File targetFile = new File(TERMUX_STAGING_PREFIX_DIR_PATH, zipEntryName);
                                boolean isDirectory = zipEntry.isDirectory();

                                error = ensureDirectoryExists(isDirectory ? targetFile : targetFile.getParentFile());
                                if (error != null) {
                                    showBootstrapErrorDialog(activity, whenDone, Error.getErrorMarkdownString(error));
                                    return;
                                }

                                if (!isDirectory) {
                                    try (BufferedOutputStream outStream = new BufferedOutputStream(
                                        new FileOutputStream(targetFile), 64 * 1024)) {
                                        int readBytes;
                                        while ((readBytes = zipInput.read(buffer)) != -1)
                                            outStream.write(buffer, 0, readBytes);
                                    }
                                    if (zipEntryName.startsWith("bin/") || zipEntryName.startsWith("libexec") ||
                                        zipEntryName.startsWith("lib/apt/apt-helper") || zipEntryName.startsWith("lib/apt/methods")) {
                                        //noinspection OctalInteger
                                        Os.chmod(targetFile.getAbsolutePath(), 0700);
                                    }
                                }
                            }
                        }
                    }

                    if (symlinks.isEmpty())
                        throw new RuntimeException("No SYMLINKS.txt encountered");
                    for (Pair<String, String> symlink : symlinks) {
                        Os.symlink(symlink.first, symlink.second);
                    }

                    Logger.logInfo(LOG_TAG, "Moving termux prefix staging to prefix directory.");

                    if (!TERMUX_STAGING_PREFIX_DIR.renameTo(TERMUX_PREFIX_DIR)) {
                        throw new RuntimeException("Moving termux prefix staging to prefix directory failed");
                    }

                    Logger.logInfo(LOG_TAG, "Bootstrap packages installed successfully.");

                    // Official repositories contain binaries for the original app's prefix.
                    writeDefaultAptSourcesList();
                    installDpkgPrivatePrefixCompatibility(activity);

                    // Recreate env file since termux prefix was wiped earlier
                    TermuxShellEnvironment.writeEnvironmentToFile(activity);

                    activity.runOnUiThread(whenDone);

                } catch (final Exception e) {
                    showBootstrapErrorDialog(activity, whenDone, Logger.getStackTracesMarkdownString(null, Logger.getStackTracesStringArray(e)));

                } finally {
                    activity.runOnUiThread(() -> {
                        try {
                            progress.dismiss();
                        } catch (RuntimeException e) {
                            // Activity already dismissed - ignore.
                        }
                    });
                }
            }
        }.start();
    }

    /**
     * Write {@link #DEFAULT_APT_SOURCES_LIST} to {@link #APT_SOURCES_LIST_FILE_RELATIVE_PATH} inside
     * the termux prefix directory, overwriting the apt sources list that was extracted from the
     * bootstrap archive. Only new/reinstalled prefixes are changed; later manual custom repository
     * configuration is preserved.
     */
    private static void writeDefaultAptSourcesList() {
        File sourcesListFile = new File(TERMUX_PREFIX_DIR, APT_SOURCES_LIST_FILE_RELATIVE_PATH);

        // The bootstrap archive should already contain the "etc/apt" directory, but create it just in
        // case it does not exist so that the repository configuration can still be written.
        File aptSourcesListDir = sourcesListFile.getParentFile();
        if (aptSourcesListDir != null && !aptSourcesListDir.exists()) {
            if (!aptSourcesListDir.mkdirs() && !aptSourcesListDir.exists()) {
                Logger.logError(LOG_TAG, "Failed to create apt sources list directory \"" + aptSourcesListDir.getAbsolutePath() + "\".");
                return;
            }
        }

        try (FileOutputStream outStream = new FileOutputStream(sourcesListFile)) {
            outStream.write(DEFAULT_APT_SOURCES_LIST.getBytes(StandardCharsets.UTF_8));
            Logger.logInfo(LOG_TAG, "Set default apt sources list to: " + DEFAULT_APT_SOURCES_LIST.trim());
        } catch (IOException e) {
            Logger.logError(LOG_TAG, "Failed to set default apt sources list \"" + sourcesListFile.getAbsolutePath() + "\": " + e.getMessage());
        }
    }

    /**
     * Check if the Android version of the device is outside of the range supported by the bootstrap
     * variant included in the APK. If it is, an error message is shown to the user and the app is exited,
     * since the bootstrap binaries would not work correctly on the device.
     *
     * @return {@code true} if the Android version is compatible, otherwise {@code false}.
     */
    public static boolean checkIfMinOrMaxSdkVersionIsIncompatible(Activity activity,
                                                                  Integer minSdk, String minRelease,
                                                                  Integer maxSdk, String maxRelease) {
        if (minSdk != null && Build.VERSION.SDK_INT < minSdk) {
            String bootstrapErrorMessage = activity.getString(R.string.bootstrap_error_apk_bootstrap_variant_min_sdk_incompatible,
                MarkdownUtils.getMarkdownCodeForString(TermuxBootstrap.TERMUX_APP_PACKAGE_VARIANT.getName(), false),
                MarkdownUtils.getMarkdownCodeForString(Build.VERSION.RELEASE, false),
                Build.VERSION.SDK_INT,
                MarkdownUtils.getMarkdownCodeForString(minRelease, false),
                minSdk);
            Logger.logError(LOG_TAG, bootstrapErrorMessage);
            sendBootstrapCrashReportNotification(activity, bootstrapErrorMessage);
            MessageDialogUtils.exitAppWithErrorMessage(activity,
                activity.getString(R.string.bootstrap_error_title),
                bootstrapErrorMessage);
            return false;
        }

        if (maxSdk != null && Build.VERSION.SDK_INT > maxSdk) {
            String bootstrapErrorMessage = activity.getString(R.string.bootstrap_error_apk_bootstrap_variant_max_sdk_incompatible,
                MarkdownUtils.getMarkdownCodeForString(TermuxBootstrap.TERMUX_APP_PACKAGE_VARIANT.getName(), false),
                MarkdownUtils.getMarkdownCodeForString(Build.VERSION.RELEASE, false),
                Build.VERSION.SDK_INT,
                MarkdownUtils.getMarkdownCodeForString(maxRelease, false),
                maxSdk);
            Logger.logError(LOG_TAG, bootstrapErrorMessage);
            sendBootstrapCrashReportNotification(activity, bootstrapErrorMessage);
            MessageDialogUtils.exitAppWithErrorMessage(activity,
                activity.getString(R.string.bootstrap_error_title),
                bootstrapErrorMessage);
            return false;
        }

        return true;
    }

    public static void showBootstrapErrorDialog(Activity activity, Runnable whenDone, String message) {
        Logger.logErrorExtended(LOG_TAG, "Bootstrap Error:\n" + message);

        // Send a notification with the exception so that the user knows why bootstrap setup failed
        sendBootstrapCrashReportNotification(activity, message);

        activity.runOnUiThread(() -> {
            try {
                new AlertDialog.Builder(activity).setTitle(R.string.bootstrap_error_title).setMessage(R.string.bootstrap_error_body)
                    .setNegativeButton(R.string.bootstrap_error_abort, (dialog, which) -> {
                        dialog.dismiss();
                        activity.finish();
                    })
                    .setPositiveButton(R.string.bootstrap_error_try_again, (dialog, which) -> {
                        dialog.dismiss();
                        FileUtils.deleteFile("termux prefix directory", TERMUX_PREFIX_DIR_PATH, true);
                        TermuxInstaller.setupBootstrapIfNeeded(activity, whenDone);
                    }).show();
            } catch (WindowManager.BadTokenException e1) {
                // Activity already dismissed - ignore.
            }
        });
    }

    private static void sendBootstrapCrashReportNotification(Activity activity, String message) {
        final String title = TermuxConstants.TERMUX_APP_NAME + " Bootstrap Error";

        // Add info of all install Termux plugin apps as well since their target sdk or installation
        // on external/portable sd card can affect Termux app files directory access or exec.
        TermuxCrashUtils.sendCrashReportNotification(activity, LOG_TAG,
            title, null, "## " + title + "\n\n" + message + "\n\n" +
                TermuxUtils.getTermuxDebugMarkdownString(activity),
            true, false, TermuxUtils.AppInfoMode.TERMUX_AND_PLUGIN_PACKAGES, true);
    }

    static void setupStorageSymlinks(final Context context) {
        final String LOG_TAG = "termux-storage";
        final String title = TermuxConstants.TERMUX_APP_NAME + " Setup Storage Error";

        Logger.logInfo(LOG_TAG, "Setting up storage symlinks.");

        new Thread() {
            public void run() {
                try {
                    Error error;
                    File storageDir = TermuxConstants.TERMUX_STORAGE_HOME_DIR;

                    error = FileUtils.clearDirectory("~/storage", storageDir.getAbsolutePath());
                    if (error != null) {
                        Logger.logErrorAndShowToast(context, LOG_TAG, error.getMessage());
                        Logger.logErrorExtended(LOG_TAG, "Setup Storage Error\n" + error.toString());
                        TermuxCrashUtils.sendCrashReportNotification(context, LOG_TAG, title, null,
                            "## " + title + "\n\n" + Error.getErrorMarkdownString(error),
                            true, false, TermuxUtils.AppInfoMode.TERMUX_PACKAGE, true);
                        return;
                    }

                    Logger.logInfo(LOG_TAG, "Setting up storage symlinks at ~/storage/shared, ~/storage/downloads, ~/storage/dcim, ~/storage/pictures, ~/storage/music and ~/storage/movies for directories in \"" + Environment.getExternalStorageDirectory().getAbsolutePath() + "\".");

                    // Get primary storage root "/storage/emulated/0" symlink
                    File sharedDir = Environment.getExternalStorageDirectory();
                    Os.symlink(sharedDir.getAbsolutePath(), new File(storageDir, "shared").getAbsolutePath());

                    File documentsDir = Environment.getExternalStoragePublicDirectory(Environment.DIRECTORY_DOCUMENTS);
                    Os.symlink(documentsDir.getAbsolutePath(), new File(storageDir, "documents").getAbsolutePath());

                    File downloadsDir = Environment.getExternalStoragePublicDirectory(Environment.DIRECTORY_DOWNLOADS);
                    Os.symlink(downloadsDir.getAbsolutePath(), new File(storageDir, "downloads").getAbsolutePath());

                    File dcimDir = Environment.getExternalStoragePublicDirectory(Environment.DIRECTORY_DCIM);
                    Os.symlink(dcimDir.getAbsolutePath(), new File(storageDir, "dcim").getAbsolutePath());

                    File picturesDir = Environment.getExternalStoragePublicDirectory(Environment.DIRECTORY_PICTURES);
                    Os.symlink(picturesDir.getAbsolutePath(), new File(storageDir, "pictures").getAbsolutePath());

                    File musicDir = Environment.getExternalStoragePublicDirectory(Environment.DIRECTORY_MUSIC);
                    Os.symlink(musicDir.getAbsolutePath(), new File(storageDir, "music").getAbsolutePath());

                    File moviesDir = Environment.getExternalStoragePublicDirectory(Environment.DIRECTORY_MOVIES);
                    Os.symlink(moviesDir.getAbsolutePath(), new File(storageDir, "movies").getAbsolutePath());

                    File podcastsDir = Environment.getExternalStoragePublicDirectory(Environment.DIRECTORY_PODCASTS);
                    Os.symlink(podcastsDir.getAbsolutePath(), new File(storageDir, "podcasts").getAbsolutePath());

                    if (android.os.Build.VERSION.SDK_INT >= android.os.Build.VERSION_CODES.Q) {
                        File audiobooksDir = Environment.getExternalStoragePublicDirectory(Environment.DIRECTORY_AUDIOBOOKS);
                        Os.symlink(audiobooksDir.getAbsolutePath(), new File(storageDir, "audiobooks").getAbsolutePath());
                    }

                    // Dir 0 should ideally be for primary storage
                    // https://cs.android.com/android/platform/superproject/+/android-12.0.0_r32:frameworks/base/core/java/android/app/ContextImpl.java;l=818
                    // https://cs.android.com/android/platform/superproject/+/android-12.0.0_r32:frameworks/base/core/java/android/os/Environment.java;l=219
                    // https://cs.android.com/android/platform/superproject/+/android-12.0.0_r32:frameworks/base/core/java/android/os/Environment.java;l=181
                    // https://cs.android.com/android/platform/superproject/+/android-12.0.0_r32:frameworks/base/services/core/java/com/android/server/StorageManagerService.java;l=3796
                    // https://cs.android.com/android/platform/superproject/+/android-7.0.0_r36:frameworks/base/services/core/java/com/android/server/MountService.java;l=3053

                    // Create "Android/data/com.termux" symlinks
                    File[] dirs = context.getExternalFilesDirs(null);
                    if (dirs != null && dirs.length > 0) {
                        for (int i = 0; i < dirs.length; i++) {
                            File dir = dirs[i];
                            if (dir == null) continue;
                            String symlinkName = "external-" + i;
                            Logger.logInfo(LOG_TAG, "Setting up storage symlinks at ~/storage/" + symlinkName + " for \"" + dir.getAbsolutePath() + "\".");
                            Os.symlink(dir.getAbsolutePath(), new File(storageDir, symlinkName).getAbsolutePath());
                        }
                    }

                    // Create "Android/media/com.termux" symlinks
                    dirs = context.getExternalMediaDirs();
                    if (dirs != null && dirs.length > 0) {
                        for (int i = 0; i < dirs.length; i++) {
                            File dir = dirs[i];
                            if (dir == null) continue;
                            String symlinkName = "media-" + i;
                            Logger.logInfo(LOG_TAG, "Setting up storage symlinks at ~/storage/" + symlinkName + " for \"" + dir.getAbsolutePath() + "\".");
                            Os.symlink(dir.getAbsolutePath(), new File(storageDir, symlinkName).getAbsolutePath());
                        }
                    }

                    Logger.logInfo(LOG_TAG, "Storage symlinks created successfully.");
                } catch (Exception e) {
                    Logger.logErrorAndShowToast(context, LOG_TAG, e.getMessage());
                    Logger.logStackTraceWithMessage(LOG_TAG, "Setup Storage Error: Error setting up link", e);
                    TermuxCrashUtils.sendCrashReportNotification(context, LOG_TAG, title, null,
                        "## " + title + "\n\n" + Logger.getStackTracesMarkdownString(null, Logger.getStackTracesStringArray(e)),
                        true, false, TermuxUtils.AppInfoMode.TERMUX_PACKAGE, true);
                }
            }
        }.start();
    }

    private static Error ensureDirectoryExists(File directory) {
        return FileUtils.createDirectoryFile(directory.getAbsolutePath());
    }

    /** Reads the embedded archive directly from native memory without creating a heap-sized byte array. */
    static final class BootstrapArchiveInputStream extends InputStream {
        private final ByteBuffer buffer;

        BootstrapArchiveInputStream(ByteBuffer source) {
            buffer = source;
        }

        @Override
        public int read() {
            if (!buffer.hasRemaining()) return -1;
            return buffer.get() & 0xff;
        }

        @Override
        public int read(byte[] bytes, int offset, int length) {
            if (bytes == null) throw new NullPointerException("bytes");
            if (offset < 0 || length < 0 || offset > bytes.length - length)
                throw new IndexOutOfBoundsException();
            if (length == 0) return 0;
            if (!buffer.hasRemaining()) return -1;
            int count = Math.min(length, buffer.remaining());
            buffer.get(bytes, offset, count);
            return count;
        }

        @Override
        public long skip(long count) {
            if (count <= 0) return 0;
            int skipped = (int) Math.min(count, buffer.remaining());
            buffer.position(buffer.position() + skipped);
            return skipped;
        }

        @Override
        public int available() {
            return buffer.remaining();
        }
    }

    public static ByteBuffer loadZipBuffer() {
        // Only load the shared library when necessary to save memory usage.
        System.loadLibrary("termux-bootstrap");
        ByteBuffer archive = getZipBuffer();
        if (archive == null || !archive.isDirect() || !archive.hasRemaining())
            throw new IllegalStateException("Could not map embedded bootstrap archive");
        return archive.asReadOnlyBuffer();
    }

    public static native ByteBuffer getZipBuffer();

}
