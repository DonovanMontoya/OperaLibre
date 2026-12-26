package com.operalibre.mobile;

import android.app.Notification;
import android.app.job.JobParameters;
import android.app.job.JobService;
import android.content.Intent;

/** Downloads while the app is not in front. */
public class Downloads extends JobService {
    // JobService callbacks run on the main thread. Keep the original parameters with each invocation.
    private static long next;
    private long current;
    @Override public boolean onStartJob(JobParameters p) {
        long run = ++next;
        if (Native.on(30, this, p, null, null, run) == null) return false;
        current = run;
        new Thread(() -> {
            Object retry = Native.on(34, this, null, null, null, run);
            getMainExecutor().execute(() -> Native.on(37, this, p, retry, null, run));
        }, "downloads").start();
        return true;
    }
    void progress(long run, Notification note) {
        getMainExecutor().execute(() -> Native.on(38, this, note, null, null, run));
    }
    @Override public boolean onStopJob(JobParameters p) { Native.on(31, this, p, null, null, current); return true; }
    @Override public int onStartCommand(Intent i, int flags, int id) { Native.on(32, this, id, null, null, current); return START_NOT_STICKY; }
    @Override public void onTimeout(int id, int type) { Native.on(33, this, id, null, null, current); }
}
