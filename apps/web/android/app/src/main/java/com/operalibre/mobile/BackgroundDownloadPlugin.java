package com.operalibre.mobile;

import androidx.work.BackoffPolicy;
import androidx.work.Constraints;
import androidx.work.NetworkType;
import androidx.work.OneTimeWorkRequest;
import androidx.work.WorkManager;

import com.getcapacitor.JSArray;
import com.getcapacitor.JSObject;
import com.getcapacitor.Plugin;
import com.getcapacitor.PluginCall;
import com.getcapacitor.PluginMethod;
import com.getcapacitor.annotation.CapacitorPlugin;

import org.json.JSONException;
import org.json.JSONObject;

import java.net.MalformedURLException;
import java.net.URL;
import java.util.concurrent.TimeUnit;
import java.util.UUID;

@CapacitorPlugin(name = "BackgroundDownloads")
public class BackgroundDownloadPlugin extends Plugin {
    private static final String DOWNLOAD_QUEUE = "offline-download-queue";

    @PluginMethod
    public void enqueueBook(PluginCall call) {
        String jobId = call.getString("jobId");
        String title = call.getString("title");
        JSArray files = call.getArray("files");
        if (jobId == null || title == null || files == null || files.length() == 0) {
            call.reject("A job ID, title, and at least one file are required.");
            return;
        }
        boolean libro = "libro".equals(call.getString("provider"));
        DownloadSourcePolicy server = DownloadSourcePolicy.forServer(call.getString("serverOrigin"));
        if (!libro && server == null) {
            call.reject("The server address for the download is not valid.");
            return;
        }

        try {
            for (int index = 0; index < files.length(); index++) {
                URL source;
                try {
                    source = new URL(files.getJSONObject(index).getString("url"));
                } catch (MalformedURLException invalid) {
                    source = null;
                }
                if (libro ? source == null || !LibroDevicePlugin.allowedDownload(source) : !server.allows(source)) {
                    call.reject("A download file is not from the connected server.");
                    return;
                }
            }
            synchronized (BackgroundDownloadStore.class) {
                JSONObject existing = BackgroundDownloadStore.load(getContext(), jobId);
                if (existing != null) {
                    String state = existing.optString("state", "");
                    if ("queued".equals(state) || "running".equals(state)) {
                        ensureQueueWorker();
                        call.resolve();
                        return;
                    }
                }
                int requiredTotal = 0;
                for (int index = 0; index < files.length(); index++) {
                    if (files.getJSONObject(index).optBoolean("required", true)) requiredTotal++;
                }
                JSONObject job = new JSONObject()
                    .put("attemptId", UUID.randomUUID().toString())
                    .put("provider", libro ? "libro" : "server")
                    .put("title", title)
                    .put("serverOrigin", libro ? "" : server.serverAddress())
                    .put("state", "queued")
                    .put("files", files)
                    .put("completedFiles", 0)
                    .put("completedRequired", 0)
                    .put("requiredTotal", requiredTotal)
                    .put("attempts", 0)
                    .put("queuedAt", System.currentTimeMillis())
                    .put("fraction", 0.0);
                BackgroundDownloadStore.save(getContext(), jobId, job);
                ensureQueueWorker();
                call.resolve();
            }
        } catch (JSONException error) {
            call.reject("The background download could not be prepared.", error);
        } catch (Exception error) {
            // The job stays queued; enqueueing it again schedules the worker again.
            call.reject("The background download could not be scheduled.", error);
        }
    }

    @PluginMethod
    public void getActiveJobIds(PluginCall call) {
        JSArray ids = new JSArray();
        for (BackgroundDownloadStore.PendingJob pending : BackgroundDownloadStore.pendingJobs(getContext())) {
            ids.put(pending.jobId);
        }
        JSObject result = new JSObject();
        result.put("jobIds", ids);
        call.resolve(result);
    }

    @PluginMethod
    public void getStatus(PluginCall call) {
        String jobId = call.getString("jobId");
        if (jobId == null) {
            call.reject("A job ID is required.");
            return;
        }
        try {
            JSONObject job = BackgroundDownloadStore.load(getContext(), jobId);
            if (job == null) {
                call.reject("The background download was not found.");
                return;
            }
            JSObject result = new JSObject();
            result.put("state", job.optString("state", "queued"));
            result.put("fraction", job.optDouble("fraction", 0.0));
            if (job.has("error")) result.put("error", job.optString("error"));
            call.resolve(result);
        } catch (JSONException error) {
            call.reject("The background download status could not be read.", error);
        }
    }

    @PluginMethod
    public void cancelBook(PluginCall call) {
        String jobId = call.getString("jobId");
        if (jobId == null) {
            call.reject("A job ID is required.");
            return;
        }
        synchronized (BackgroundDownloadStore.class) {
            JSONObject job = null;
            try {
                job = BackgroundDownloadStore.load(getContext(), jobId);
            } catch (Exception ignored) {
            }
            BackgroundDownloadStore.remove(getContext(), jobId);
            if (job != null) {
                try {
                    OfflineDownloadWorker.deleteDownloadFiles(getContext(), job);
                } catch (Exception ignored) {
                }
            }
        }
        call.resolve();
    }

    private void ensureQueueWorker() throws Exception {
        Constraints constraints = new Constraints.Builder()
            .setRequiredNetworkType(NetworkType.CONNECTED)
            .build();
        OneTimeWorkRequest request = new OneTimeWorkRequest.Builder(OfflineDownloadWorker.class)
            .setConstraints(constraints)
            .setBackoffCriteria(BackoffPolicy.EXPONENTIAL, 10, TimeUnit.SECONDS)
            .build();
        // Callers hold the store lock, so a worker either sees this job or has already retired.
        OfflineDownloadWorker.HANDOFF.schedule(policy -> WorkManager.getInstance(getContext())
            .enqueueUniqueWork(DOWNLOAD_QUEUE, policy, request)
            .getResult()
            .get());
    }
}
