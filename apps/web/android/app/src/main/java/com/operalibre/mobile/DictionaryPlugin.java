package com.operalibre.mobile;

import android.content.Intent;
import com.getcapacitor.Plugin;
import com.getcapacitor.PluginCall;
import com.getcapacitor.PluginMethod;
import com.getcapacitor.annotation.CapacitorPlugin;

/** Opens a word selected in the ebook reader in a dictionary app on the device. */
@CapacitorPlugin(name = "Dictionary")
public class DictionaryPlugin extends Plugin {
    /** Intent.ACTION_DEFINE, whose constant is newer than the oldest Android supported. */
    private static final String ACTION_DEFINE = "android.intent.action.DEFINE";

    @PluginMethod
    public void lookUp(PluginCall call) {
        String term = call.getString("term");
        if (term == null || term.isEmpty()) {
            call.reject("Missing term");
            return;
        }
        Intent define = new Intent(ACTION_DEFINE).putExtra(Intent.EXTRA_TEXT, term);
        // Many dictionary and translation apps answer only to selected text.
        Intent process = new Intent(Intent.ACTION_PROCESS_TEXT)
            .setType("text/plain")
            .putExtra(Intent.EXTRA_PROCESS_TEXT, term)
            .putExtra(Intent.EXTRA_PROCESS_TEXT_READONLY, true);
        for (Intent intent : new Intent[] { define, process }) {
            if (intent.resolveActivity(getContext().getPackageManager()) == null) continue;
            try {
                getActivity().startActivity(intent);
                call.resolve();
                return;
            } catch (RuntimeException error) {
                // The app that answers may refuse outside callers; try the next.
            }
        }
        call.reject("No dictionary app");
    }
}
