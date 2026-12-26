package com.operalibre.mobile;

/** The way into the Blood library. Everything Android tells the app goes through `on`; `what` says what it is. */
final class Native {
    static { System.loadLibrary("operalibre"); }
    static final long state = start();
    private static native long start();
    private static native Object on(long state, int what, Object self, Object a, Object b, Object c, long n);
    static Object on(int what, Object self, Object a, Object b, Object c, long n) { return on(state, what, self, a, b, c, n); }
}
