package com.operalibre.mobile;

import android.content.DialogInterface;
import android.view.View;
import android.view.WindowInsets;
import android.webkit.JavascriptInterface;

/** Whatever Android wants an object for: work for another thread, a listener, the page's way in. */
final class Call implements Runnable, View.OnApplyWindowInsetsListener, DialogInterface.OnClickListener, DialogInterface.OnCancelListener {
    private final int what;
    private final Object with;
    Call(int what, Object with) { this.what = what; this.with = with; }
    @Override public void run() { Native.on(what, this, with, null, null, 0); }
    @Override public WindowInsets onApplyWindowInsets(View v, WindowInsets i) { return (WindowInsets) Native.on(what, this, v, i, null, 0); }
    @Override public void onClick(DialogInterface d, int button) { Native.on(what, this, with, d, null, button); }
    @Override public void onCancel(DialogInterface d) { Native.on(what, this, with, d, null, 0); }
    @JavascriptInterface public void post(String key, String message) { Native.on(what, this, key, message, null, 0); }
}
