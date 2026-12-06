package io.github.zakuro.android;

import android.content.Context;
import android.content.pm.PackageInfo;
import android.os.Build;
import java.io.File;
import java.io.FileWriter;
import java.io.IOException;
import java.io.PrintWriter;
import java.io.RandomAccessFile;
import java.io.StringWriter;
import java.nio.charset.StandardCharsets;
import java.text.SimpleDateFormat;
import java.util.Date;
import java.util.Locale;
import java.util.TimeZone;

/** Captures uncaught Java exceptions across processes into eclipse_crash.log for Diagnostics export. */
final class CrashHandler {
    private static volatile boolean installed;

    private CrashHandler() {}

    static synchronized void install(Context context, String processTag) {
        if (installed || context == null) {
            return;
        }
        installed = true;
        final Context appContext = context.getApplicationContext() != null
                ? context.getApplicationContext()
                : context;
        final Thread.UncaughtExceptionHandler previous = Thread.getDefaultUncaughtExceptionHandler();
        Thread.setDefaultUncaughtExceptionHandler((thread, throwable) -> {
            try {
                writeCrash(appContext, processTag, thread, throwable);
            } catch (Throwable ignored) {
            }
            if (previous != null) {
                previous.uncaughtException(thread, throwable);
            }
        });
    }

    private static void writeCrash(Context context, String processTag, Thread thread, Throwable throwable) {
        SimpleDateFormat fmt = new SimpleDateFormat("yyyy-MM-dd'T'HH:mm:ss'Z'", Locale.ROOT);
        fmt.setTimeZone(TimeZone.getTimeZone("UTC"));
        StringWriter trace = new StringWriter();
        throwable.printStackTrace(new PrintWriter(trace));

        String version = "unknown";
        try {
            PackageInfo info = context.getPackageManager().getPackageInfo(context.getPackageName(), 0);
            version = info.versionName + " (" + info.getLongVersionCode() + ")";
        } catch (Exception ignored) {
        }

        StringBuilder entry = new StringBuilder();
        entry.append("=== JAVA UNCAUGHT EXCEPTION (").append(processTag).append(") ===\n");
        entry.append("Time: ").append(fmt.format(new Date())).append('\n');
        entry.append("Version: ").append(version).append('\n');
        entry.append("Device: ").append(Build.MANUFACTURER).append(' ').append(Build.MODEL)
                .append(" (Android ").append(Build.VERSION.RELEASE).append(", API ").append(Build.VERSION.SDK_INT).append(")\n");
        entry.append("Thread: ").append(thread.getName()).append('\n');
        entry.append(trace).append('\n');
        String text = entry.toString();

        appendTo(context.getExternalFilesDir(null), text);
        appendTo(context.getFilesDir(), text);
    }

    private static void appendTo(File dir, String text) {
        if (dir == null) {
            return;
        }
        try {
            if (!dir.isDirectory()) {
                dir.mkdirs();
            }
            try (FileWriter writer = new FileWriter(new File(dir, "eclipse_crash.log"), true)) {
                writer.write(text);
                writer.flush();
            }
        } catch (IOException ignored) {
        }
    }

    static String readRecent(Context context, String fileName, int maxBytes) {
        File ext = context.getExternalFilesDir(null);
        String extText = ext == null ? "" : readTail(new File(ext, fileName), maxBytes);
        if (!extText.isEmpty()) {
            return extText;
        }
        return readTail(new File(context.getFilesDir(), fileName), maxBytes);
    }

    private static String readTail(File file, int maxBytes) {
        if (!file.isFile() || file.length() <= 0) {
            return "";
        }
        try (RandomAccessFile raf = new RandomAccessFile(file, "r")) {
            long len = raf.length();
            long start = Math.max(0L, len - maxBytes);
            raf.seek(start);
            byte[] buf = new byte[(int) (len - start)];
            raf.readFully(buf);
            String raw = new String(buf, StandardCharsets.UTF_8);
            if (start > 0) {
                int nl = raw.indexOf('\n');
                if (nl >= 0 && nl + 1 < raw.length()) {
                    return "[...truncated...]\n" + raw.substring(nl + 1);
                }
            }
            return raw;
        } catch (IOException e) {
            return "";
        }
    }
}
