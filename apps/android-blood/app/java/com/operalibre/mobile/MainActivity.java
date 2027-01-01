package com.operalibre.mobile;

import android.app.Activity;
import android.content.Intent;
import android.content.res.Configuration;
import android.os.Bundle;

public class MainActivity extends Activity {
    private void on(int what, Object a, Object b, long n) { Native.on(what, this, a, b, null, n); }
    @Override public void onCreate(Bundle b) { super.onCreate(b); on(1, getIntent(), null, 0); }
    @Override protected void onNewIntent(Intent i) { super.onNewIntent(i); on(2, i, null, 0); }
    @Override public void onStart() { super.onStart(); on(3, null, null, 0); }
    @Override public void onResume() { super.onResume(); on(3, null, null, 1); }
    @Override public void onPause() { super.onPause(); on(3, null, null, 2); }
    @Override public void onStop() { super.onStop(); on(3, null, null, 3); }
    @Override public void onDestroy() { super.onDestroy(); on(3, null, null, 4); }
    @Override public void onConfigurationChanged(Configuration c) { super.onConfigurationChanged(c); on(4, c, null, c.orientation); }
    @Override protected void onActivityResult(int request, int result, Intent i) { on(5, i, null, (long) request << 32 | (result & 0xffffffffL)); }
    @Override public void onRequestPermissionsResult(int request, String[] names, int[] results) { on(6, null, null, request); }
}
