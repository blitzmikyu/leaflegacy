package com.xmoezzz.ethornell;

/**
 * JNI surface of the native leaflegacy presentation host
 * (libleaflegacy_present_android.so). The methods are thin; semantics
 * live in the Rust crate. Key/touch/motion producers are callable from
 * the UI thread; nativePump/nativeAudioPump run on the render thread.
 */
final class LeaflegacyNative {
    static {
        System.loadLibrary("leaflegacy_present_android");
    }

    static native int nativeCreate(String gameDir, String sdtPak, String saveDir,
            String fontPath, int msgWait);
    static native void nativeSurfaceReady(android.view.Surface surface);
    static native void nativeSurfaceLost();
    /** Returns 1 when the event was consumed. */
    static native int nativeKeyEvent(int keycode, boolean pressed);
    static native void nativeMotionEvent(float stickX, float stickY, float hatX,
            float hatY, float ltrigger, float rtrigger);
    /**
     * kind: 0=down 1=up 2=move 3=second-finger-down 4=second-finger-up
     * 5=cancel. x/y in engine viewport coordinates — for chord events the
     * two-finger average. atMs is the uptimeMillis clock at event time.
     */
    static native void nativeTouchEvent(float x, float y, int kind, long atMs);
    /** Presentation rect in surface pixels [x, y, w, h], or empty without a surface. */
    static native int[] nativeScaleRect();
    /**
     * One vsync pump. Returns 0 when the session reached a terminal state.
     * nowMs is the uptimeMillis clock at pump time — the gesture
     * recognizer's deferred resolutions advance in wall time even during
     * idle frames.
     */
    static native int nativePump(double wallDeltaMs, long nowMs);
    static native int nativeAudioStart();
    static native void nativeAudioPump(double wallDeltaMs);
    static native void nativeAudioPause();
    static native void nativeAudioResume();
    static native void nativeFlushSaves();
    static native void nativeDestroy();
    static native String nativeStatus();
}
