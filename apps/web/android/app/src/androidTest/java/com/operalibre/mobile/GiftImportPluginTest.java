package com.operalibre.mobile;

import androidx.test.core.app.ActivityScenario;
import androidx.test.ext.junit.runners.AndroidJUnit4;
import com.getcapacitor.JSObject;
import com.getcapacitor.PluginCall;
import java.util.UUID;
import java.util.concurrent.CompletableFuture;
import java.util.concurrent.TimeUnit;
import java.util.function.Consumer;
import org.junit.Test;
import org.junit.runner.RunWith;
import static org.junit.Assert.*;

@RunWith(AndroidJUnit4.class)
public final class GiftImportPluginTest {
    private static JSObject invoke(Consumer<PluginCall> method, JSObject input) throws Exception {
        CompletableFuture<JSObject> result = new CompletableFuture<>();
        method.accept(new PluginCall(null, "GiftImport", "test", "test", input) {
            @Override public void resolve(JSObject data) { result.complete(data); }
            @Override public void resolve() { result.complete(null); }
            @Override public void reject(String message) { result.completeExceptionally(new AssertionError(message)); }
        });
        return result.get(10, TimeUnit.SECONDS);
    }

    @Test public void registeredBridgeCanStartAndVerifyAFreshGift() throws Exception {
        try (ActivityScenario<MainActivity> activity = ActivityScenario.launch(MainActivity.class)) {
            CompletableFuture<GiftImportPlugin> ready = new CompletableFuture<>();
            activity.onActivity(app -> ready.complete((GiftImportPlugin) app.getBridge().getPlugin("GiftImport").getInstance()));
            GiftImportPlugin plugin = ready.get(10, TimeUnit.SECONDS);
            JSObject request = new JSObject();
            request.put("giftId", UUID.randomUUID().toString());
            assertTrue(invoke(plugin::loadRecoveryState, request).isNull("state"));
            request.put("create", true);
            request.put("maximumSize", 3);
            JSObject acquired = invoke(plugin::acquireArchive, request);
            request.put("lease", acquired.getString("lease"));
            try {
                request.put("offset", acquired.getLong("offset"));
                request.put("data", "YWJj");
                assertEquals(3, invoke(plugin::appendArchive, request).getLong("offset"));
                request.put("size", 3);
                request.put("sha256", "ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad");
                invoke(plugin::verifyArchive, request);
            } finally {
                invoke(plugin::releaseArchive, request);
                invoke(plugin::cleanupArchive, request);
            }
        }
    }
}
