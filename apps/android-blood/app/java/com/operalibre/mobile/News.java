package com.operalibre.mobile;

import android.content.BroadcastReceiver;
import android.content.Context;
import android.content.Intent;

/** Told when the app was updated, and which app a share went to. */
public class News extends BroadcastReceiver {
    @Override public void onReceive(Context c, Intent i) { Native.on(40, this, c, i, null, 0); }
}
