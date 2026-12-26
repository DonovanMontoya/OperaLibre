package com.operalibre.mobile;

import android.graphics.Bitmap;
import android.webkit.RenderProcessGoneDetail;
import android.webkit.WebResourceRequest;
import android.webkit.WebResourceResponse;
import android.webkit.WebView;
import android.webkit.WebViewClient;

final class Page extends WebViewClient {
    @Override public WebResourceResponse shouldInterceptRequest(WebView v, WebResourceRequest r) { return (WebResourceResponse) Native.on(10, this, r, null, null, 0); }
    @Override public boolean shouldOverrideUrlLoading(WebView v, WebResourceRequest r) { return Native.on(11, this, v, r, null, 0) != null; }
    @Override public void onPageStarted(WebView v, String url, Bitmap icon) { Native.on(12, this, v, null, null, 0); }
    @Override public void onPageCommitVisible(WebView v, String url) { Native.on(13, this, v, null, null, 0); }
    @Override public boolean onRenderProcessGone(WebView v, RenderProcessGoneDetail d) { Native.on(12, this, v, null, null, 1); return false; }
}
