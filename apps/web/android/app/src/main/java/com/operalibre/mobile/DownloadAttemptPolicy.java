package com.operalibre.mobile;

import androidx.annotation.Nullable;

import java.io.ByteArrayOutputStream;
import java.io.File;
import java.io.FileInputStream;
import java.io.FileOutputStream;
import java.io.InputStream;
import java.io.OutputStream;
import java.nio.charset.StandardCharsets;
import java.util.regex.Matcher;
import java.util.regex.Pattern;

final class DownloadAttemptPolicy {
    private static final Pattern CONTENT_RANGE = Pattern.compile("bytes ([0-9]+)-([0-9]+)/([0-9]+)", Pattern.CASE_INSENSITIVE);

    private DownloadAttemptPolicy() {}

    static boolean sameAttempt(String stored, String worker) {
        return stored.equals(worker);
    }

    static File partialFile(File destination, String attemptId) {
        return new File(destination.getPath() + ".part" + (attemptId.isEmpty() ? "" : "." + attemptId));
    }

    static boolean usableFile(File file, long expectedBytes) {
        return file.isFile() && file.length() > 0 && (expectedBytes < 0 || file.length() == expectedBytes);
    }

    enum FileAction { PREPARE_AND_DOWNLOAD, DOWNLOAD, REUSE }

    static FileAction prepareDestination(File destination, long expectedBytes, boolean prepared) {
        // The native library treats an existing track path as downloaded, even when empty.
        if (destination.isFile() && destination.length() == 0 && !destination.delete()) {
            throw new IllegalStateException("Could not remove an empty download.");
        }
        if (prepared) return usableFile(destination, expectedBytes) ? FileAction.REUSE : FileAction.DOWNLOAD;
        // A prepared destination found after a restart is evidence of a completed rename
        // only if it was absent before this attempt. Keep any older file until replacement.
        return destination.exists() ? FileAction.DOWNLOAD : FileAction.PREPARE_AND_DOWNLOAD;
    }

    /** The server's ETag for the bytes already in a partial file. A partial
     * is resumed only with this validator, sent as If-Range, so a file that
     * changed on the server restarts from zero instead of being spliced. */
    static File validatorFile(File partial) {
        return new File(partial.getPath() + ".etag");
    }

    static void deletePartial(@Nullable File partial) {
        if (partial == null) return;
        if (partial.exists()) partial.delete();
        File validator = validatorFile(partial);
        if (validator.exists()) validator.delete();
    }

    /** Only a strong entity tag may be sent in If-Range. */
    static boolean isStrongValidator(@Nullable String value) {
        if (value == null) return false;
        String trimmed = value.trim();
        return trimmed.length() >= 2 && trimmed.startsWith("\"") && trimmed.endsWith("\"")
            && trimmed.indexOf('\n') < 0 && trimmed.indexOf('\r') < 0;
    }

    @Nullable
    static String readValidator(File partial) {
        File file = validatorFile(partial);
        if (!file.isFile() || file.length() > 512) return null;
        try (InputStream input = new FileInputStream(file)) {
            ByteArrayOutputStream bytes = new ByteArrayOutputStream();
            byte[] buffer = new byte[512];
            int count;
            while ((count = input.read(buffer)) != -1) bytes.write(buffer, 0, count);
            String value = new String(bytes.toByteArray(), StandardCharsets.UTF_8).trim();
            return isStrongValidator(value) ? value : null;
        } catch (Exception unreadable) {
            return null;
        }
    }

    static void writeValidator(File partial, String value) throws Exception {
        try (OutputStream output = new FileOutputStream(validatorFile(partial), false)) {
            output.write(value.trim().getBytes(StandardCharsets.UTF_8));
        }
    }

    /** Return the complete file size for the requested suffix, or -1 to fetch the whole file. */
    static long resumedFileSize(@Nullable String header, long expectedStart, long contentLength) {
        if (header == null) return -1;
        Matcher range = CONTENT_RANGE.matcher(header.trim());
        if (!range.matches()) return -1;
        try {
            long start = Long.parseLong(range.group(1));
            long end = Long.parseLong(range.group(2));
            long total = Long.parseLong(range.group(3));
            if (start != expectedStart || start >= total || end != total - 1) return -1;
            return contentLength < 0 || contentLength == total - start ? total : -1;
        } catch (NumberFormatException overflow) {
            return -1;
        }
    }
}
