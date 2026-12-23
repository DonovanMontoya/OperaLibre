package com.operalibre.mobile;

import android.app.job.JobParameters;
import android.app.job.JobService;
import android.content.Intent;

/** Downloads while the app is not in front. */
public class Downloads extends JobService {
    @Override public boolean onStartJob(JobParameters p) { return Native.on(30, this, p, null, null, 0) != null; }
    @Override public boolean onStopJob(JobParameters p) { Native.on(31, this, p, null, null, 0); return true; }
    @Override public int onStartCommand(Intent i, int flags, int id) { Native.on(32, this, null, null, null, id); return START_NOT_STICKY; }
    @Override public void onTimeout(int id, int type) { Native.on(33, this, null, null, null, id); }
}
