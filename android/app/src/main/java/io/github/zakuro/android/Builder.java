package io.github.zakuro.android;

import android.app.Notification;
import android.app.NotificationChannel;
import android.app.NotificationManager;
import android.app.PendingIntent;
import android.app.Service;
import android.content.ContentValues;
import android.content.Intent;
import android.content.pm.PackageInfo;
import android.content.pm.ServiceInfo;
import android.net.Uri;
import android.os.Build;
import android.os.Bundle;
import android.os.IBinder;
import android.os.ParcelFileDescriptor;
import android.os.PowerManager;
import android.os.ResultReceiver;
import android.os.StatFs;
import android.provider.MediaStore;
import java.io.File;
import java.io.FileInputStream;
import java.io.FileOutputStream;
import java.io.FileWriter;
import java.io.IOException;
import java.io.InputStream;
import java.io.OutputStream;
import java.io.Writer;
import java.nio.charset.StandardCharsets;

/**
 * Foreground service compiling a decrypted .3ds/.cci ROM into native ARM64 title.so
 * on the device using bundled LLVM 18.1.8 and upstream fearkov/3dsrecomp (no fastmem).
 */
public final class Builder extends Service {
    static {
        System.loadLibrary("zakuro_android");
    }

    static native String nativeJudge();
    private static native String nativeBuild(String[] paths, int jobs, Builder listener);

    static final String ACTION_BUILD_ROM = "io.github.zakuro.android.action.BUILD_ROM";
    static final String ACTION_REBUILD_GAME = "io.github.zakuro.android.action.REBUILD_GAME";
    static final String ACTION_CANCEL = "io.github.zakuro.android.action.CANCEL_BUILD";

    static final int PROGRESS = 1;
    static final int DONE = 2;

    private static final String CHANNEL = "build";
    private static final int SHOWN = 1;
    private static final long LOG_LIMIT = 4L << 20;

    private static volatile boolean busy;

    private volatile boolean cancelled;
    private ResultReceiver receiver;
    private Notification.Builder shown;
    private long lastShown;
    private Writer log;
    private long logged;

    @Override
    public void onCreate() {
        CrashHandler.install(this, "build");
        super.onCreate();
    }

    @Override
    public IBinder onBind(Intent intent) {
        return null;
    }

    @Override
    public int onStartCommand(Intent intent, int flags, int startId) {
        String action = intent == null ? null : intent.getAction();
        if (ACTION_CANCEL.equals(action)) {
            cancelled = true;
            note("Cancelling build…");
            return START_NOT_STICKY;
        }
        if (busy || (!ACTION_BUILD_ROM.equals(action) && !ACTION_REBUILD_GAME.equals(action))) {
            return START_NOT_STICKY;
        }

        busy = true;
        cancelled = false;
        receiver = intent.getParcelableExtra("receiver");
        final boolean rebuild = ACTION_REBUILD_GAME.equals(action);
        final String titleIdExtra = intent.getStringExtra("titleId");
        final Uri romUri = intent.getData();
        final String romName = intent.getStringExtra("name");
        final int requestedJobs = intent.getIntExtra("jobs", defaultJobs());

        NotificationManager manager = getSystemService(NotificationManager.class);
        manager.createNotificationChannel(
                new NotificationChannel(CHANNEL, "On-device ROM builder", NotificationManager.IMPORTANCE_LOW));
        PendingIntent open = PendingIntent.getActivity(
                this, 0, new Intent(this, Launcher.class), PendingIntent.FLAG_IMMUTABLE);
        shown = new Notification.Builder(this, CHANNEL)
                .setSmallIcon(android.R.drawable.stat_sys_download)
                .setContentTitle(rebuild ? "Rebuilding native code" : "Building ROM on device")
                .setContentText("Preparing build environment…")
                .setContentIntent(open)
                .setOngoing(true)
                .setOnlyAlertOnce(true);
        if (Build.VERSION.SDK_INT >= 34) {
            startForeground(SHOWN, shown.build(), ServiceInfo.FOREGROUND_SERVICE_TYPE_DATA_SYNC);
        } else {
            startForeground(SHOWN, shown.build());
        }

        PowerManager.WakeLock awake = getSystemService(PowerManager.class)
                .newWakeLock(PowerManager.PARTIAL_WAKE_LOCK, "pokemoneclipse:build");
        awake.acquire(12 * 60 * 60 * 1000L);

        new Thread(() -> {
            String outTitleId = titleIdExtra;
            String error = null;
            File logFile = resolveLogFile();
            File workDir = new File(getNoBackupFilesDir(), "eclipse-build");
            try {
                if (logFile.getParentFile() != null) {
                    logFile.getParentFile().mkdirs();
                }
                log = new FileWriter(logFile, false);
            } catch (IOException ignored) {
            }

            try {
                deleteAll(workDir);
                if (!workDir.mkdirs()) {
                    throw new IOException("Cannot create build work directory");
                }

                File llvmBin = new File(getApplicationInfo().nativeLibraryDir, "libeclipse_llvm.so");
                if (!llvmBin.isFile()) {
                    throw new IOException("Bundled ARM64 LLVM compiler (libeclipse_llvm.so) is missing from this APK.");
                }
                File includeDir = unpackIncludes();
                File outSo = new File(workDir, "out/title.so");
                File romFile;
                String modsDataDir = "";

                if (rebuild) {
                    if (titleIdExtra == null || !titleIdExtra.matches("[0-9A-F]{16}")) {
                        throw new IOException("Invalid title ID for rebuild");
                    }
                    File active = GameImport.active(this, titleIdExtra);
                    romFile = new File(active, "game/game.3ds");
                    if (!romFile.isFile()) {
                        throw new IOException("Imported ROM copy is missing for " + titleIdExtra);
                    }
                    modsDataDir = new File(active, "data").getAbsolutePath();
                    if (new StatFs(workDir.getPath()).getAvailableBytes() < (2L << 30)) {
                        throw new IOException("At least 2 GB of free internal storage is recommended to rebuild on device.");
                    }
                } else {
                    if (romUri == null) {
                        throw new IOException("No ROM file selected");
                    }
                    String safeName = sanitizeRomName(romName);
                    romFile = new File(workDir, "input/" + safeName);
                    if (romFile.getParentFile() != null) {
                        romFile.getParentFile().mkdirs();
                    }
                    copyUriToFile(romUri, romFile, workDir);
                }

                note("== Starting native build (jobs=" + requestedJobs + ")");
                String[] paths = new String[] {
                    romFile.getAbsolutePath(),
                    workDir.getAbsolutePath(),
                    outSo.getAbsolutePath(),
                    llvmBin.getAbsolutePath(),
                    includeDir.getAbsolutePath(),
                    modsDataDir
                };
                String buildError = nativeBuild(paths, requestedJobs, this);
                if (buildError != null) {
                    note("BUILD ERROR: " + buildError);
                    error = buildError;
                } else {
                    note("== Installing compiled title.so");
                    show("Installing game & title.so…", 0, 0);
                    if (rebuild) {
                        outTitleId = GameImport.replaceCodeFromFile(this, titleIdExtra, outSo);
                    } else {
                        outTitleId = GameImport.installBuilt(this, romFile, outSo, romName);
                    }
                    note("== Finished (" + outTitleId + ")");
                }
            } catch (Exception e) {
                error = e.getMessage() == null ? e.getClass().getSimpleName() : e.getMessage();
                note("BUILD FAILED: " + error);
            } finally {
                deleteAll(workDir);
                try {
                    if (log != null) {
                        log.close();
                    }
                } catch (IOException ignored) {
                }
                if (error != null && !cancelled) {
                    shareLog(logFile);
                }
                String title = error == null
                        ? (rebuild ? "Rebuilt native code" : "ROM built & imported")
                        : (cancelled ? "Build cancelled" : "On-device build failed");
                String detail = error == null
                        ? "Ready to play in Pokémon Eclipse"
                        : error + (cancelled ? "" : "\nLog saved to Downloads/pokemon-eclipse-build.log");
                shown.setOngoing(false)
                        .setProgress(0, 0, false)
                        .setSmallIcon(android.R.drawable.stat_sys_download_done)
                        .setContentTitle(title)
                        .setContentText(detail)
                        .setStyle(new Notification.BigTextStyle().bigText(detail));
                stopForeground(STOP_FOREGROUND_DETACH);
                manager.notify(SHOWN, shown.build());

                Bundle done = new Bundle();
                done.putString("titleId", outTitleId);
                done.putString("error", error);
                done.putBoolean("rebuilt", rebuild);
                tell(DONE, done);

                if (awake.isHeld()) {
                    awake.release();
                }
                busy = false;
                stopSelf();
            }
        }, "eclipse-builder").start();

        return START_NOT_STICKY;
    }

    private static int defaultJobs() {
        try {
            String[] lines = nativeJudge().split("\n");
            if (lines.length >= 2) {
                return Math.max(1, Integer.parseInt(lines[1].trim()));
            }
        } catch (Throwable ignored) {
        }
        return 2;
    }

    private File resolveLogFile() {
        File ext = getExternalFilesDir(null);
        return new File(ext != null ? ext : getFilesDir(), "eclipse_build.log");
    }

    private static String sanitizeRomName(String name) {
        String lower = name == null ? "" : name.toLowerCase(java.util.Locale.ROOT);
        if (lower.endsWith(".cci")) return "game.cci";
        if (lower.endsWith(".cxi")) return "game.cxi";
        return "game.3ds";
    }

    private void copyUriToFile(Uri uri, File dst, File workDir) throws IOException {
        try (ParcelFileDescriptor fd = getContentResolver().openFileDescriptor(uri, "r")) {
            if (fd == null) {
                throw new IOException("Cannot open the selected ROM file.");
            }
            long size = fd.getStatSize();
            long free = new StatFs(workDir.getPath()).getAvailableBytes();
            if (size > 0 && free < 2 * size + (2L << 30)) {
                throw new IOException("Not enough free internal storage to build this ROM.");
            }
            try (InputStream in = new FileInputStream(fd.getFileDescriptor());
                 OutputStream out = new FileOutputStream(dst)) {
                byte[] buf = new byte[4 << 20];
                long copied = 0;
                int n;
                while ((n = in.read(buf)) > 0) {
                    if (cancelled) {
                        throw new IOException("Build cancelled");
                    }
                    out.write(buf, 0, n);
                    copied += n;
                    if (size > 0) {
                        show("Copying ROM into build workspace…", (int) (copied >> 20), (int) Math.max(1, size >> 20));
                    } else {
                        show("Copying ROM (" + (copied >> 20) + " MB)…", 0, 0);
                    }
                }
            }
        }
    }

    private File unpackIncludes() throws IOException {
        File dir = new File(getFilesDir(), "llvm-include");
        File stamp = new File(dir, ".version");
        String want = "unknown";
        try {
            PackageInfo info = getPackageManager().getPackageInfo(getPackageName(), 0);
            want = info.versionName + ":" + info.getLongVersionCode();
        } catch (Exception ignored) {
        }
        if (dir.isDirectory() && stamp.isFile()) {
            try {
                String current = new String(java.nio.file.Files.readAllBytes(stamp.toPath()), StandardCharsets.UTF_8).trim();
                if (want.equals(current) && new File(dir, "math.h").isFile() && new File(dir, "string.h").isFile()) {
                    return dir;
                }
            } catch (IOException ignored) {
            }
        }
        File part = new File(getFilesDir(), "llvm-include.part");
        deleteAll(part);
        if (!part.mkdirs()) {
            throw new IOException("Cannot prepare LLVM include directory");
        }
        String[] headers = getAssets().list("llvm-include");
        if (headers == null || headers.length == 0) {
            throw new IOException("Bundled LLVM headers are missing from APK assets.");
        }
        byte[] buf = new byte[16384];
        for (String name : headers) {
            if (name.contains("/") || name.contains("..")) {
                continue;
            }
            try (InputStream in = getAssets().open("llvm-include/" + name);
                 OutputStream out = new FileOutputStream(new File(part, name))) {
                int n;
                while ((n = in.read(buf)) > 0) {
                    out.write(buf, 0, n);
                }
            }
        }
        try (OutputStream out = new FileOutputStream(new File(part, ".version"))) {
            out.write(want.getBytes(StandardCharsets.UTF_8));
        }
        deleteAll(dir);
        if (!part.renameTo(dir)) {
            throw new IOException("Cannot activate LLVM include directory");
        }
        return dir;
    }

    private void shareLog(File built) {
        if (!built.isFile()) {
            return;
        }
        try {
            android.content.ContentResolver resolver = getContentResolver();
            Uri downloads = MediaStore.Downloads.EXTERNAL_CONTENT_URI;
            try {
                resolver.delete(downloads, MediaStore.MediaColumns.DISPLAY_NAME + "=?",
                        new String[] {"pokemon-eclipse-build.log"});
            } catch (SecurityException ignored) {
            }
            ContentValues values = new ContentValues();
            values.put(MediaStore.MediaColumns.DISPLAY_NAME, "pokemon-eclipse-build.log");
            values.put(MediaStore.MediaColumns.MIME_TYPE, "text/plain");
            Uri copy = resolver.insert(downloads, values);
            if (copy == null) {
                return;
            }
            try (InputStream in = new FileInputStream(built); OutputStream out = resolver.openOutputStream(copy)) {
                if (out == null) return;
                byte[] buf = new byte[65536];
                int n;
                while ((n = in.read(buf)) > 0) {
                    out.write(buf, 0, n);
                }
            }
        } catch (Exception ignored) {
        }
    }

    private static void deleteAll(File file) {
        if (file == null || !file.exists()) {
            return;
        }
        if (file.isDirectory() && !java.nio.file.Files.isSymbolicLink(file.toPath())) {
            File[] children = file.listFiles();
            if (children != null) {
                for (File child : children) {
                    deleteAll(child);
                }
            }
        }
        file.delete();
    }

    boolean isCancelled() {
        return cancelled;
    }

    synchronized void note(String line) {
        if (line == null) return;
        try {
            if (log != null && logged < LOG_LIMIT) {
                log.write(line);
                log.write('\n');
                log.flush();
                logged += line.length() + 1;
            }
        } catch (IOException ignored) {
        }
        if (line.startsWith("== ")) {
            show(line.substring(3), 0, 0);
        }
    }

    synchronized void compiled(int done, int total) {
        show("Compiling C -> ARM64 (" + done + " / " + total + ")", done, total);
    }

    private void show(String text, int done, int total) {
        long now = System.currentTimeMillis();
        if (shown == null || (now - lastShown < 500 && done != total && total != 0)) {
            return;
        }
        lastShown = now;
        shown.setContentText(text).setProgress(total, done, total == 0);
        getSystemService(NotificationManager.class).notify(SHOWN, shown.build());
        Bundle data = new Bundle();
        data.putInt("done", done);
        data.putInt("of", total);
        data.putString("note", text);
        tell(PROGRESS, data);
    }

    private void tell(int code, Bundle data) {
        if (receiver != null) {
            receiver.send(code, data);
        }
    }
}
