package com.operalibre.mobile;

import android.net.Uri;
import android.view.View;
import android.webkit.ConsoleMessage;
import android.webkit.JsPromptResult;
import android.webkit.JsResult;
import android.webkit.PermissionRequest;
import android.webkit.ValueCallback;
import android.webkit.WebChromeClient;
import android.webkit.WebView;

/** What a page asks its browser window for. */
final class Window extends WebChromeClient {
    @Override public void onShowCustomView(View v, CustomViewCallback back) { back.onCustomViewHidden(); }
    @Override public void onPermissionRequest(PermissionRequest r) { Native.on(20, this, r, null, null, 0); }
    @Override public boolean onJsAlert(WebView v, String url, String text, JsResult r) { Native.on(21, this, text, r, null, 0); return true; }
    @Override public boolean onJsConfirm(WebView v, String url, String text, JsResult r) { Native.on(21, this, text, r, null, 1); return true; }
    @Override public boolean onJsPrompt(WebView v, String url, String text, String first, JsPromptResult r) { Native.on(21, this, text, r, null, 2); return true; }
    @Override public boolean onShowFileChooser(WebView v, ValueCallback<Uri[]> back, FileChooserParams p) { Native.on(22, this, back, p, null, 0); return true; }
    /** The page's own words may hold an address with a token, so they never reach the system log. */
    @Override public boolean onConsoleMessage(ConsoleMessage m) { return true; }
}
