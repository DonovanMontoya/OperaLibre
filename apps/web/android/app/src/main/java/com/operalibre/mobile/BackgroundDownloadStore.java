package com.operalibre.mobile;

import android.content.Context;
import android.content.SharedPreferences;

import org.json.JSONException;
import org.json.JSONObject;

import java.lang.ref.WeakReference;
import java.util.ArrayList;
import java.util.List;
import java.util.Map;

final class BackgroundDownloadStore {
    private static final String PREFERENCES = "operalibre-background-downloads";
    private static final String PREFIX = "job.";

    static final class PendingJob {
        final String jobId;
        final JSONObject job;

        PendingJob(String jobId, JSONObject job) {
            this.jobId = jobId;
            this.job = job;
        }
    }

    // One per runJob. A weak reference avoids retaining a replaced job's file list.
    static final class Progress {
        private WeakReference<String> encoded;
        private String attemptId;

        boolean saveIfPresent(Context context, String jobId, JSONObject job) {
            synchronized (BackgroundDownloadStore.class) {
                String current = preferences(context).getString(PREFIX + jobId, null);
                if (current == null) return false;
                String stored;
                if (encoded != null && current.equals(encoded.get())
                    && job.opt("attemptId") instanceof String id && !id.isEmpty()) {
                    stored = attemptId;
                } else {
                    try {
                        stored = new JSONObject(current).optString("attemptId", "");
                    } catch (JSONException malformed) {
                        return false;
                    }
                }
                if (!DownloadAttemptPolicy.sameAttempt(stored, job.optString("attemptId", ""))) return false;
                save(context, jobId, job);
                return true;
            }
        }

        void save(Context context, String jobId, JSONObject job) {
            synchronized (BackgroundDownloadStore.class) {
                encoded = null;
                attemptId = null;
                SharedPreferences.Editor editor = preferences(context).edit();
                // Capture the ID before apply can run listeners. Only trust the parser's
                // own serialization of a string ID, never an optString coercion.
                Object attempt = job.opt("attemptId");
                String value = job.toString();
                editor.putString(PREFIX + jobId, value).apply();
                if (value != null && job.getClass() == JSONObject.class
                    && attempt instanceof String id && !id.isEmpty()) {
                    encoded = new WeakReference<>(value);
                    attemptId = id;
                }
            }
        }
    }

    private BackgroundDownloadStore() {}

    static synchronized JSONObject load(Context context, String jobId) throws JSONException {
        String value = preferences(context).getString(PREFIX + jobId, null);
        if (value == null) return null;
        return new JSONObject(value);
    }

    static synchronized void save(Context context, String jobId, JSONObject job) {
        preferences(context).edit().putString(PREFIX + jobId, job.toString()).apply();
    }

    static synchronized boolean saveIfPresent(Context context, String jobId, JSONObject job) {
        if (!isCurrent(context, jobId, job)) return false;
        preferences(context).edit().putString(PREFIX + jobId, job.toString()).apply();
        return true;
    }

    static synchronized boolean isCurrent(Context context, String jobId, JSONObject job) {
        try {
            JSONObject current = load(context, jobId);
            return current != null && DownloadAttemptPolicy.sameAttempt(
                current.optString("attemptId", ""), job.optString("attemptId", "")
            );
        } catch (JSONException malformed) {
            return false;
        }
    }

    static synchronized void removeIfCurrent(Context context, String jobId, JSONObject job) {
        if (isCurrent(context, jobId, job)) remove(context, jobId);
    }

    static synchronized void remove(Context context, String jobId) {
        preferences(context).edit().remove(PREFIX + jobId).apply();
    }

    static synchronized List<PendingJob> pendingJobs(Context context) {
        List<PendingJob> pending = new ArrayList<>();
        for (Map.Entry<String, ?> entry : preferences(context).getAll().entrySet()) {
            if (!entry.getKey().startsWith(PREFIX) || !(entry.getValue() instanceof String)) continue;
            JSONObject job;
            try {
                job = new JSONObject((String) entry.getValue());
            } catch (JSONException malformed) {
                continue;
            }
            String state = job.optString("state", "");
            if (!"queued".equals(state) && !"running".equals(state)) continue;
            pending.add(new PendingJob(entry.getKey().substring(PREFIX.length()), job));
        }
        return pending;
    }

    static synchronized PendingJob nextPending(Context context) {
        PendingJob oldest = null;
        long oldestQueuedAt = Long.MAX_VALUE;
        for (PendingJob candidate : pendingJobs(context)) {
            long queuedAt = candidate.job.optLong("queuedAt", 0);
            if (oldest == null
                || queuedAt < oldestQueuedAt
                || (queuedAt == oldestQueuedAt && candidate.jobId.compareTo(oldest.jobId) < 0)) {
                oldest = candidate;
                oldestQueuedAt = queuedAt;
            }
        }
        return oldest;
    }

    private static SharedPreferences preferences(Context context) {
        return context.getSharedPreferences(PREFERENCES, Context.MODE_PRIVATE);
    }
}
