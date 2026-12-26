package com.operalibre.mobile;

import android.content.ContentProvider;
import android.content.ContentValues;
import android.database.Cursor;
import android.net.Uri;
import android.os.ParcelFileDescriptor;

/** Lends single files to the app they are shared with. */
public class Files extends ContentProvider {
    @Override public boolean onCreate() { return true; }
    @Override public Cursor query(Uri u, String[] columns, String s, String[] args, String order) { return (Cursor) Native.on(50, this, u, columns, getContext(), 0); }
    @Override public String getType(Uri u) { return (String) Native.on(51, this, u, null, getContext(), 0); }
    @Override public ParcelFileDescriptor openFile(Uri u, String mode) throws java.io.FileNotFoundException {
        Object f = Native.on(52, this, u, mode, getContext(), 0);
        if (f == null) throw new java.io.FileNotFoundException();
        return (ParcelFileDescriptor) f;
    }
    @Override public Uri insert(Uri u, ContentValues v) { return null; }
    @Override public int delete(Uri u, String s, String[] args) { return 0; }
    @Override public int update(Uri u, ContentValues v, String s, String[] args) { return 0; }
}
