package com.operalibre.mobile;

import android.app.Notification;
import android.app.NotificationChannel;
import android.app.NotificationManager;
import android.app.PendingIntent;
import android.app.Service;
import android.content.Context;
import android.content.Intent;
import android.content.pm.ServiceInfo;
import android.net.Uri;
import android.os.Build;

import androidx.annotation.NonNull;
import androidx.annotation.Nullable;
import androidx.core.app.NotificationCompat;
import androidx.work.ForegroundInfo;
import androidx.work.Worker;
import androidx.work.WorkerParameters;

import org.json.JSONArray;
import org.json.JSONObject;

import java.io.BufferedInputStream;
import java.io.BufferedOutputStream;
import java.io.File;
import java.io.FileOutputStream;
import java.net.HttpURLConnection;
import java.net.URI;
import java.net.URL;
import java.util.Locale;

public class OfflineDownloadWorker extends Worker {
    private static final String CHANNEL_ID = "offline-downloads";
    private static final int NOTIFICATION_ID = 0x0F71;
    private static final int MAX_ATTEMPTS = 5;
    private static final int MAX_REDIRECTS = 5;
    static final DownloadQueueHandoff HANDOFF = new DownloadQueueHandoff(BackgroundDownloadStore.class);
    private final NotificationManager notificationManager;

    private static final class DownloadCancelledException extends Exception {}

    public OfflineDownloadWorker(@NonNull Context context, @NonNull WorkerParameters parameters) {
        super(context, parameters);
        notificationManager = (NotificationManager) context.getSystemService(Service.NOTIFICATION_SERVICE);
    }

    @NonNull
    @Override
    public Result doWork() {
        return HANDOFF.drain(new DownloadQueueHandoff.Queue<BackgroundDownloadStore.PendingJob, Result>() {
            @Override public BackgroundDownloadStore.PendingJob nextPending() {
                return BackgroundDownloadStore.nextPending(getApplicationContext());
            }

            @Override public Result run(BackgroundDownloadStore.PendingJob pending) {
                return runJob(pending.jobId, pending.job);
            }

            @Override public boolean isStopped() {
                return OfflineDownloadWorker.this.isStopped();
            }

            @Override public void awaitMore() throws InterruptedException {
                Thread.sleep(1_000);
            }
        }, Result.success(), Result.retry());
    }

    @Nullable
    private Result runJob(String jobId, JSONObject job) {
        File partial = null;
        JSONArray files = job.optJSONArray("files");
        try {
            if (files == null) throw new IllegalStateException("The download is missing its file list.");
            if ("libro".equals(job.optString("provider"))) retainedLibroBytes(files, -1);
            job.put("state", "running");
            job.remove("error");
            BackgroundDownloadStore.Progress progress = new BackgroundDownloadStore.Progress();
            if (!progress.saveIfPresent(getApplicationContext(), jobId, job)) {
                throw new DownloadCancelledException();
            }
            createNotificationChannel();
            setForegroundAsync(
                foregroundInfo(job.optString("title", "Audiobook"), job.optDouble("fraction", 0.0))
            ).get();

            int completedFiles = Math.min(Math.max(0, job.optInt("completedFiles", 0)), files.length());
            int completedRequired = 0;
            for (int index = 0; index < completedFiles; index++) {
                JSONObject item = files.getJSONObject(index);
                if (!item.optBoolean("required", true)) continue;
                if (!DownloadAttemptPolicy.usableFile(validatedDestination(item.getString("path")), item.optLong("downloadedBytes", -1))) {
                    completedFiles = index;
                    job.remove("preparedFileIndex");
                    break;
                }
                completedRequired++;
            }
            int requiredTotal = Math.max(1, job.optInt("requiredTotal", files.length()));

            for (int index = completedFiles; index < files.length(); index++) {
                if (isStopped()) return requeueForLater(jobId, job);
                JSONObject item = files.getJSONObject(index);
                boolean required = item.optBoolean("required", true);
                File destination = validatedDestination(item.getString("path"));
                File parent = destination.getParentFile();
                partial = DownloadAttemptPolicy.partialFile(destination, job.optString("attemptId", ""));
                try {
                    DownloadAttemptPolicy.FileAction action;
                    synchronized (BackgroundDownloadStore.class) {
                        if (!BackgroundDownloadStore.isCurrent(getApplicationContext(), jobId, job)) {
                            throw new DownloadCancelledException();
                        }
                        if (parent == null || (!parent.exists() && !parent.mkdirs())) {
                            throw new IllegalStateException("Could not create the download folder.");
                        }
                        action = DownloadAttemptPolicy.prepareDestination(
                            destination, item.optLong("downloadedBytes", -1), job.optInt("preparedFileIndex", -1) == index
                        );
                        if (action == DownloadAttemptPolicy.FileAction.PREPARE_AND_DOWNLOAD) {
                            job.put("preparedFileIndex", index);
                            // We still hold the store lock from the attempt check above.
                            progress.save(getApplicationContext(), jobId, job);
                        }
                    }
                    if (action != DownloadAttemptPolicy.FileAction.REUSE) {
                        download(jobId, job, progress, index, partial, completedRequired, requiredTotal);
                        synchronized (BackgroundDownloadStore.class) {
                            if (!BackgroundDownloadStore.isCurrent(getApplicationContext(), jobId, job)) {
                                throw new DownloadCancelledException();
                            }
                            if (!partial.renameTo(destination)) {
                                throw new IllegalStateException("Could not finish writing the downloaded file.");
                            }
                            DownloadAttemptPolicy.deletePartial(partial);
                        }
                        item.put("downloadedBytes", destination.length());
                    }
                    partial = null;
                } catch (DownloadCancelledException cancelled) {
                    throw cancelled;
                } catch (Exception error) {
                    if (required || isStopped() || error instanceof BookDownloadBudget.Exceeded) throw error;
                    DownloadAttemptPolicy.deletePartial(partial);
                    partial = null;
                }
                completedFiles++;
                if (required) completedRequired++;
                double fraction = Math.min(1.0, (double) completedRequired / requiredTotal);
                job.put("completedFiles", completedFiles)
                    .put("completedRequired", completedRequired)
                    .put("fraction", fraction);
                if (!progress.saveIfPresent(getApplicationContext(), jobId, job)) {
                    throw new DownloadCancelledException();
                }
                updateNotification(job.optString("title", "Audiobook"), fraction);
            }

            synchronized (BackgroundDownloadStore.class) {
                if (!BackgroundDownloadStore.isCurrent(getApplicationContext(), jobId, job)) {
                    throw new DownloadCancelledException();
                }
                for (int index = 0; index < files.length(); index++) {
                    JSONObject item = files.getJSONObject(index);
                    if (item.optBoolean("required", true) && !DownloadAttemptPolicy.usableFile(
                        validatedDestination(item.getString("path")), item.optLong("downloadedBytes", -1)
                    )) throw new IllegalStateException("The download was incomplete. Retry it.");
                }
                job.remove("files");
                job.put("state", "completed").put("fraction", 1.0);
                BackgroundDownloadStore.saveIfPresent(getApplicationContext(), jobId, job);
            }
            return null;
        } catch (DownloadCancelledException cancelled) {
            DownloadAttemptPolicy.deletePartial(partial);
            return null;
        } catch (Exception error) {
            boolean budgetExceeded = error instanceof BookDownloadBudget.Exceeded;
            if (budgetExceeded) {
                DownloadAttemptPolicy.deletePartial(partial);
                synchronized (BackgroundDownloadStore.class) {
                    if (BackgroundDownloadStore.isCurrent(getApplicationContext(), jobId, job) && files != null) {
                        for (int i = 0; i < files.length(); i++) {
                            try { validatedDestination(files.getJSONObject(i).getString("path")).delete(); }
                            catch (Exception ignored) {  }
                        }
                    }
                }
            }
            Result outcome = recordFailure(jobId, job, error);
            // Keep partial bytes across WorkManager retries/preemptions so the
            // next attempt can resume with If-Range instead of starting at 0.
            if (!budgetExceeded && outcome == null) {
                DownloadAttemptPolicy.deletePartial(partial);
            }
            return outcome;
        }
    }

    @Nullable
    private Result requeueForLater(String jobId, JSONObject job) {
        try {
            job.put("state", "queued");
            BackgroundDownloadStore.saveIfPresent(getApplicationContext(), jobId, job);
        } catch (Exception ignored) {
        }
        return Result.retry();
    }

    @Nullable
    private Result recordFailure(String jobId, JSONObject job, Exception error) {
        if (isStopped()) return requeueForLater(jobId, job);
        try {
            int attempts = job.optInt("attempts", 0) + 1;
            boolean retry = attempts < MAX_ATTEMPTS && !isStopped() && !(error instanceof BookDownloadBudget.Exceeded);
            job.put("attempts", attempts)
                .put("state", retry ? "queued" : "failed")
                .put("error", retry ? "Waiting to retry the download." : safeMessage(error));
            if (!BackgroundDownloadStore.saveIfPresent(getApplicationContext(), jobId, job)) {
                return null;
            }
            if (retry) return Result.retry();
        } catch (Exception unwritable) {
            BackgroundDownloadStore.removeIfCurrent(getApplicationContext(), jobId, job);
        }
        return null;
    }

    private long retainedLibroBytes(JSONArray files, int replacingIndex) throws Exception {
        java.util.ArrayList<File> retained = new java.util.ArrayList<>();
        for (int i = 0; i < files.length(); i++) {
            // The incoming size already counts the part that will replace this file.
            if (i != replacingIndex) retained.add(validatedDestination(files.getJSONObject(i).getString("path")));
        }
        return BookDownloadBudget.retained(retained, BookDownloadBudget.LIMIT);
    }

    private void download(
        String jobId,
        JSONObject job,
        BackgroundDownloadStore.Progress progress,
        int fileIndex,
        File destination,
        int completedRequired,
        int requiredTotal
    ) throws Exception {
        boolean libro = "libro".equals(job.optString("provider"));
        JSONArray files = job.getJSONArray("files");
        long retained = libro ? retainedLibroBytes(files, fileIndex) : 0;
        URL url = new URL(files.getJSONObject(fileIndex).getString("url"));
        DownloadSourcePolicy server = libro ? null : serverPolicy(job, url);
        long existingBytes = destination.isFile() ? Math.max(0L, destination.length()) : 0L;
        String storedValidator = existingBytes > 0 ? DownloadAttemptPolicy.readValidator(destination) : null;
        if (storedValidator == null) {
            // No validator (an older server, or a compressed first fetch): the
            // partial cannot be proven to be the same file, so start over.
            DownloadAttemptPolicy.deletePartial(destination);
            existingBytes = 0;
        }
        boolean compressible = isCompressibleCompanion(destination.getName(), url.getPath());
        boolean compressionAllowed = existingBytes == 0 && compressible;
        HttpURLConnection connection = openWithAllowedRedirects(
            url, server, existingBytes, storedValidator, compressionAllowed
        );
        try {
            int status = connection.getResponseCode();
            long resumedSize = existingBytes > 0 && status == 206
                ? DownloadAttemptPolicy.resumedFileSize(
                    connection.getHeaderField("Content-Range"), existingBytes, connection.getContentLengthLong()
                )
                : -1L;
            boolean resuming = resumedSize > 0;
            if (existingBytes > 0 && !resuming && status != 200) {
                // A 416, or a 206 that does not continue the partial: drop the
                // partial and fetch the whole file again.
                connection.disconnect();
                DownloadAttemptPolicy.deletePartial(destination);
                existingBytes = 0;
                compressionAllowed = compressible;
                connection = openWithAllowedRedirects(url, server, 0L, null, compressionAllowed);
                status = connection.getResponseCode();
            }
            if (!resuming) {
                if (status == 206) throw new IllegalStateException("The server returned part of the file. Retry it.");
                // Clear the old validator and bytes before recording the new
                // one, so a crash never leaves a new validator beside old bytes.
                DownloadAttemptPolicy.deletePartial(destination);
                new FileOutputStream(destination, false).close();
                String validator = connection.getHeaderField("ETag");
                // Offsets in a decompressed body do not match the stored file,
                // so only an uncompressed download can be resumed.
                if (!compressionAllowed && DownloadAttemptPolicy.isStrongValidator(validator)) {
                    DownloadAttemptPolicy.writeValidator(destination, validator);
                }
            }
            long expected = resuming ? resumedSize : connection.getContentLengthLong();
            if (libro && expected >= 0) BookDownloadBudget.check(retained, expected, BookDownloadBudget.LIMIT);
            long received = resuming ? existingBytes : 0L;
            long lastUpdate = 0;
            byte[] buffer = new byte[64 * 1024];
            try (
                BufferedInputStream input = new BufferedInputStream(connection.getInputStream());
                BufferedOutputStream output = new BufferedOutputStream(new FileOutputStream(destination, resuming))
            ) {
                int count;
                while ((count = input.read(buffer)) != -1) {
                    if (isStopped()) throw new InterruptedException("Download stopped.");
                    if (libro) BookDownloadBudget.check(retained, received + count, BookDownloadBudget.LIMIT);
                    if (libro && destination.getUsableSpace() < 256L * 1024 * 1024) {
                        throw new IllegalStateException("Not enough space or download exceeds the 25 GiB limit.");
                    }
                    output.write(buffer, 0, count);
                    received += count;
                    long now = System.currentTimeMillis();
                    if (now - lastUpdate >= 500) {
                        double current = expected > 0 ? Math.min(1.0, (double) received / expected) : 0.0;
                        double fraction = Math.min(0.999, (completedRequired + current) / requiredTotal);
                        job.put("fraction", fraction);
                        if (!progress.saveIfPresent(getApplicationContext(), jobId, job)) {
                            throw new DownloadCancelledException();
                        }
                        updateNotification(job.optString("title", "Audiobook"), fraction);
                        lastUpdate = now;
                    }
                }
            }
            if (received == 0 || (expected >= 0 && expected != received)) {
                throw new IllegalStateException("The download was incomplete. Retry it.");
            }
        } finally {
            connection.disconnect();
        }
    }

    private static boolean isCompressibleCompanion(String fileName, @Nullable String path) {
        String lower = fileName.toLowerCase(Locale.ROOT);
        if (lower.endsWith(".json") || lower.endsWith(".txt") || lower.endsWith(".html")
            || lower.endsWith(".htm") || lower.endsWith(".xml") || lower.endsWith(".svg")) {
            return true;
        }
        return path != null && path.toLowerCase(Locale.ROOT).endsWith("/sync");
    }

    private static DownloadSourcePolicy serverPolicy(JSONObject job, URL source) {
        String address = job.optString("serverOrigin", "");
        DownloadSourcePolicy policy = address.isEmpty()
            ? DownloadSourcePolicy.forSourceOrigin(source)
            : DownloadSourcePolicy.forServer(address);
        if (policy == null) throw new SecurityException("The download is not from the connected server.");
        return policy;
    }

    static HttpURLConnection openWithAllowedRedirects(URL source, @Nullable DownloadSourcePolicy server) throws Exception {
        return openWithAllowedRedirects(source, server, 0L, null, false);
    }

    static HttpURLConnection openWithAllowedRedirects(
        URL source,
        @Nullable DownloadSourcePolicy server,
        long rangeStartBytes,
        @Nullable String ifRange,
        boolean allowCompression
    ) throws Exception {
        URL url = source;
        for (int hop = 0; ; hop++) {
            if (!allowedHop(url, server)) {
                throw new SecurityException(hop == 0
                    ? "The download is not from the connected server."
                    : "The server redirected the download to another address.");
            }
            HttpURLConnection connection = (HttpURLConnection) url.openConnection();
            connection.setConnectTimeout(60_000);
            connection.setReadTimeout(600_000);
            connection.setInstanceFollowRedirects(false);
            if (rangeStartBytes > 0) {
                connection.setRequestProperty("Range", "bytes=" + rangeStartBytes + "-");
                if (ifRange != null) connection.setRequestProperty("If-Range", ifRange);
                connection.setRequestProperty("Accept-Encoding", "identity");
            } else if (!allowCompression) {
                connection.setRequestProperty("Accept-Encoding", "identity");
            }
            int response;
            try {
                response = connection.getResponseCode();
            } catch (Exception error) {
                connection.disconnect();
                throw error;
            }
            if ((response >= 200 && response < 300) || (response == 416 && rangeStartBytes > 0)) {
                return connection;
            }
            String location = connection.getHeaderField("Location");
            connection.disconnect();
            if (!isRedirect(response)) {
                throw new IllegalStateException("The server returned HTTP " + response + ".");
            }
            if (location == null || location.isEmpty()) {
                throw new IllegalStateException("The server redirected the download without a destination.");
            }
            if (hop >= MAX_REDIRECTS) {
                throw new IllegalStateException("The server redirected the download too many times.");
            }
            url = new URL(url, location);
        }
    }

    private static boolean allowedHop(URL url, @Nullable DownloadSourcePolicy server) {
        return server == null ? LibroDevicePlugin.allowedDownload(url) : server.allows(url);
    }

    private static boolean isRedirect(int response) {
        return response == 301 || response == 302 || response == 303 || response == 307 || response == 308;
    }

    static void deleteDownloadFiles(Context context, JSONObject job) throws Exception {
        deleteDownloadFiles(context, job.optJSONArray("files"), job.optString("attemptId", ""));
    }

    private static void deleteDownloadFiles(Context context, @Nullable JSONArray files, String attemptId) throws Exception {
        if (files == null) return;
        for (int index = 0; index < files.length(); index++) {
            File destination = validatedDestination(context, files.getJSONObject(index).getString("path"));
            if (destination.exists()) destination.delete();
            File partial = DownloadAttemptPolicy.partialFile(destination, attemptId);
            DownloadAttemptPolicy.deletePartial(partial);
        }
    }

    private File validatedDestination(String value) throws Exception {
        return validatedDestination(getApplicationContext(), value);
    }

    private static File validatedDestination(Context context, String value) throws Exception {
        Uri uri = Uri.parse(value);
        File file = "file".equals(uri.getScheme()) ? new File(new URI(value)) : new File(value);
        String destination = file.getCanonicalPath();
        String dataRoot = context.getFilesDir().getCanonicalPath() + File.separator;
        String cacheRoot = context.getCacheDir().getCanonicalPath() + File.separator;
        if (!destination.startsWith(dataRoot) && !destination.startsWith(cacheRoot)) {
            throw new SecurityException("The download destination is outside app storage.");
        }
        return file;
    }

    private ForegroundInfo foregroundInfo(String title, double fraction) {
        Intent launchIntent = getApplicationContext().getPackageManager().getLaunchIntentForPackage(getApplicationContext().getPackageName());
        PendingIntent openApp = launchIntent == null ? null : PendingIntent.getActivity(
            getApplicationContext(),
            NOTIFICATION_ID,
            launchIntent,
            PendingIntent.FLAG_UPDATE_CURRENT | PendingIntent.FLAG_IMMUTABLE
        );
        int percent = (int) Math.round(fraction * 100);
        NotificationCompat.Builder builder = new NotificationCompat.Builder(getApplicationContext(), CHANNEL_ID)
            .setSmallIcon(android.R.drawable.stat_sys_download)
            .setContentTitle("Downloading " + title)
            .setContentText(String.format(Locale.US, "%d%% available offline", percent))
            .setProgress(100, percent, false)
            .setOnlyAlertOnce(true)
            .setOngoing(true);
        if (openApp != null) builder.setContentIntent(openApp);
        Notification notification = builder.build();
        int serviceType = Build.VERSION.SDK_INT >= Build.VERSION_CODES.Q ? ServiceInfo.FOREGROUND_SERVICE_TYPE_DATA_SYNC : 0;
        return new ForegroundInfo(NOTIFICATION_ID, notification, serviceType);
    }

    private void updateNotification(String title, double fraction) {
        ForegroundInfo info = foregroundInfo(title, fraction);
        notificationManager.notify(info.getNotificationId(), info.getNotification());
    }

    private void createNotificationChannel() {
        if (Build.VERSION.SDK_INT < Build.VERSION_CODES.O) return;
        NotificationChannel channel = new NotificationChannel(
            CHANNEL_ID,
            "Offline audiobook downloads",
            NotificationManager.IMPORTANCE_LOW
        );
        channel.setDescription("Progress for audiobooks being saved for offline listening");
        notificationManager.createNotificationChannel(channel);
    }

    private String safeMessage(Exception error) {
        String message = error.getMessage();
        return message == null || message.isEmpty() ? "The background download failed." : message;
    }
}
