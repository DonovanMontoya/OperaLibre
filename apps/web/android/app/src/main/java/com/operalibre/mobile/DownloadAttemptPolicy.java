package com.operalibre.mobile;

import androidx.annotation.Nullable;

import java.io.ByteArrayOutputStream;
import java.io.File;
import java.io.FileInputStream;
import java.io.FileOutputStream;
import java.io.InputStream;
import java.io.OutputStream;
import java.nio.charset.StandardCharsets;
import java.util.Locale;

final class DownloadAttemptPolicy {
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

    /** A 206 continues the partial only when it starts where the partial ends. */
    static boolean contentRangeStartsAt(@Nullable String header, long expectedStart) {
        if (header == null) return false;
        String trimmed = header.trim().toLowerCase(Locale.ROOT);
        return trimmed.startsWith("bytes " + expectedStart + "-");
    }
}
