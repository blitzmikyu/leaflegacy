package com.xmoezzz.ethornell;

import android.app.Activity;
import android.graphics.PixelFormat;
import android.os.Bundle;
import android.os.SystemClock;
import android.util.Log;
import android.view.Choreographer;
import android.view.InputDevice;
import android.view.KeyEvent;
import android.view.MotionEvent;
import android.view.SurfaceHolder;
import android.view.SurfaceView;
import android.view.View;

import java.io.File;

/**
 * Native leaflegacy runtime activity (Routes-generation Leaf engine; the
 * suite-owned Rust core driven by the owned presentation module). This is
 * the Godot-eviction host: no Godot runtime, no mono, no project pack —
 * a SurfaceView presented through ANativeWindow, audio through AAudio,
 * input through the platform-neutral mapping of the presentation module.
 *
 * Launch contract (unchanged from the Godot shell era, so the launcher
 * integration needs no behavioral change): command_line_params carries
 * `--game-dir`/`--save-dir` after `--`; EXTRA_GAME_KEY identifies the
 * library entry. The activity's own manifest registration, process
 * isolation (:leaflegacy), and task affinity are unchanged.
 *
 * Threading: input events are produced on the UI thread and queued inside
 * the native host; the render frame callback (Choreographer vsync) pumps
 * the engine, advances the audio mixer by wall-clock deltas, and posts
 * frames. AAudio output runs on its own real-time callback thread pulling
 * mixed blocks.
 */
public final class LeaflegacyActivity extends Activity implements SurfaceHolder.Callback {
    public static final String EXTRA_GAME_KEY = "leaflegacy_game";
    private static final String TAG = "LeaflegacyActivity";

    private SurfaceView surfaceView;
    private boolean hostReady;
    private boolean terminal;
    private long lastFrameNanos;
    private String gameDir;
    private String saveDir;
    private String sdtPak;
    private final Object frameLock = new Object();

    private final Choreographer.FrameCallback frameCallback = new Choreographer.FrameCallback() {
        @Override
        public void doFrame(long frameTimeNanos) {
            synchronized (frameLock) {
                if (!hostReady || terminal) {
                    return;
                }
                double deltaMs = lastFrameNanos == 0
                        ? 1000.0 / 60.0
                        : (frameTimeNanos - lastFrameNanos) / 1_000_000.0;
                lastFrameNanos = frameTimeNanos;
                // Clamp pathological deltas (backgrounding, debugger stops)
                // so the mixer never fast-forwards minutes of audio.
                if (deltaMs > 100.0) {
                    deltaMs = 100.0;
                }
                LeaflegacyNative.nativeAudioPump(deltaMs);
                int running = LeaflegacyNative.nativePump(deltaMs, SystemClock.uptimeMillis());
                if (running == 0) {
                    terminal = true;
                    Log.i(TAG, "session terminal: " + LeaflegacyNative.nativeStatus());
                    finish();
                    return;
                }
            }
            Choreographer.getInstance().postFrameCallback(this);
        }
    };

    @Override
    public void onCreate(Bundle savedInstanceState) {
        super.onCreate(savedInstanceState);
        parseArgs();
        surfaceView = new SurfaceView(this);
        surfaceView.getHolder().addCallback(this);
        surfaceView.getHolder().setFormat(PixelFormat.RGBX_8888);
        surfaceView.setFocusableInTouchMode(true);
        surfaceView.requestFocus();
        surfaceView.setOnTouchListener(new View.OnTouchListener() {
            @Override
            public boolean onTouch(View view, MotionEvent event) {
                return handleTouch(event);
            }
        });
        setContentView(surfaceView);
    }

    private void parseArgs() {
        String[] args = getIntent().getStringArrayExtra("command_line_params");
        gameDir = "";
        saveDir = "";
        sdtPak = "";
        if (args != null) {
            for (int i = 0; i < args.length; i++) {
                if ("--game-dir".equals(args[i]) && i + 1 < args.length) {
                    gameDir = args[++i];
                } else if ("--save-dir".equals(args[i]) && i + 1 < args.length) {
                    saveDir = args[++i];
                } else if ("--sdt-pak".equals(args[i]) && i + 1 < args.length) {
                    sdtPak = args[++i];
                }
            }
        }
    }

    /**
     * Fallback-font probe mirroring the Godot host's chain: the engine
     * consumes font bytes for overlay/ruby glyphs outside the retail
     * bitmap coverage. Android ships the Noto CJK family in /system/fonts.
     */
    private static String findSystemFont() {
        String[] candidates = {
                "/system/fonts/NotoSansCJK-Regular.ttc",
                "/system/fonts/NotoSansJP-Regular.otf",
                "/system/fonts/DroidSansFallbackFull.ttf",
                "/system/fonts/DroidSansFallback.ttf",
        };
        for (String candidate : candidates) {
            if (new File(candidate).isFile()) {
                return candidate;
            }
        }
        return "";
    }

    private void startHost() {
        if (hostReady) {
            return;
        }
        String font = findSystemFont();
        if (font.isEmpty()) {
            Log.e(TAG, "no fallback font found; session cannot start");
            finish();
            return;
        }
        int rc = LeaflegacyNative.nativeCreate(gameDir, sdtPak, saveDir, font, 2);
        if (rc != 0) {
            Log.e(TAG, "native host creation failed for " + gameDir);
            finish();
            return;
        }
        // The first surfaceChanged fires before the session exists, so the
        // initial nativeSurfaceReady silently dropped its window (the host
        // state is None pre-create). Now that the session exists, re-attach
        // the live surface or the pump never presents — the device-observed
        // black-screen defect of the first cutover validation (2026-12-25).
        LeaflegacyNative.nativeSurfaceReady(surfaceView.getHolder().getSurface());
        LeaflegacyNative.nativeAudioStart();
        hostReady = true;
        lastFrameNanos = 0;
        Choreographer.getInstance().postFrameCallback(frameCallback);
    }

    @Override
    public void surfaceCreated(SurfaceHolder holder) {
        // Surface attach happens in surfaceChanged when dimensions are known.
    }

    @Override
    public void surfaceChanged(SurfaceHolder holder, int format, int width, int height) {
        LeaflegacyNative.nativeSurfaceReady(holder.getSurface());
        startHost();
    }

    @Override
    public void surfaceDestroyed(SurfaceHolder holder) {
        LeaflegacyNative.nativeSurfaceLost();
    }

    // ---- input production -------------------------------------------------
    //
    // The mapping table of docs/presentation-module.md §5, extended by the
    // 2026-12-24 gesture-alignment lane (leaflegacy-present touch.rs):
    //   tap / confirm button / enter / left-click   -> accept_edge (pointer click)
    //   escape / pad cancel                          -> cancel_edge (backlog close)
    //   ctrl held / pad R1-L2                        -> ctrl_skip_held
    //   F5 / pad select                              -> read_skip_edge
    //   F1 / pad Y-L1 / two-finger tap               -> backlog_edge
    //   two-finger double-tap / pad Start            -> menu_edge (system menu)
    //   two-finger vertical drag                     -> up_edge/down_edge (backlog wheel)
    //   F2/F3                                        -> save_edge/load_edge
    //   dpad/stick directions                        -> up_edge/down_edge
    //
    // Gamepad compat (AGENTS.md): MuMu's virtual pad can report unstable
    // source bits and may lack SOURCE_GAMEPAD/SOURCE_JOYSTICK, so the
    // gamepad lane accepts events by button-capability shape as well as
    // source bits — the InputDevice.hasKeys fallback requirement. Since
    // key events arrive per-press regardless of source classification,
    // the native pad layer consumes the pad keycodes directly; this
    // activity only needs to NOT swallow them.

    private static boolean isGamepadDevice(InputDevice device) {
        if (device == null) {
            return false;
        }
        int sources = device.getSources();
        if ((sources & InputDevice.SOURCE_GAMEPAD) == InputDevice.SOURCE_GAMEPAD
                || (sources & InputDevice.SOURCE_JOYSTICK) == InputDevice.SOURCE_JOYSTICK) {
            return true;
        }
        // Emulator compat fallback (AGENTS.md): source bits alone are not
        // sufficient — check button capabilities. hasKeys returns a
        // per-key boolean array matching the query.
        boolean[] keys = device.hasKeys(KeyEvent.KEYCODE_BUTTON_A, KeyEvent.KEYCODE_BUTTON_B);
        return keys.length == 2 && keys[0] && keys[1];
    }

    @Override
    public boolean dispatchKeyEvent(KeyEvent event) {
        boolean pressed = event.getAction() == KeyEvent.ACTION_DOWN;
        // Repeat events are not edges; the native layer synthesizes its
        // own auto-repeat cadence for pad directions.
        if (pressed && event.getRepeatCount() > 0) {
            return true;
        }
        if (LeaflegacyNative.nativeKeyEvent(event.getKeyCode(), pressed) != 0) {
            return true;
        }
        return super.dispatchKeyEvent(event);
    }

    @Override
    public boolean onGenericMotionEvent(MotionEvent event) {
        if ((event.getSource() & InputDevice.SOURCE_JOYSTICK) == InputDevice.SOURCE_JOYSTICK
                || isGamepadDevice(event.getDevice())) {
            if (event.getAction() == MotionEvent.ACTION_MOVE) {
                LeaflegacyNative.nativeMotionEvent(
                        axis(event, MotionEvent.AXIS_X),
                        axis(event, MotionEvent.AXIS_Y),
                        axis(event, MotionEvent.AXIS_HAT_X),
                        axis(event, MotionEvent.AXIS_HAT_Y),
                        axis(event, MotionEvent.AXIS_LTRIGGER),
                        axis(event, MotionEvent.AXIS_RTRIGGER));
                return true;
            }
        }
        return super.onGenericMotionEvent(event);
    }

    private static float axis(MotionEvent event, int axis) {
        float value = event.getAxisValue(axis);
        // Center the standard stick dead zone so resting drift never
        // produces phantom directions (the native layer applies its own
        // 0.45 dead zone on top).
        if ((axis == MotionEvent.AXIS_X || axis == MotionEvent.AXIS_Y)
                && Math.abs(value) < 0.1f) {
            return 0.0f;
        }
        return value;
    }

    @Override
    public boolean onTouchEvent(MotionEvent event) {
        // SurfaceView is the whole window; touch arrives here when the
        // view itself does not consume it. Route everything through the
        // same handler.
        return handleTouch(event) || super.onTouchEvent(event);
    }

    // ---- touch production -------------------------------------------------
    //
    // The recognizer contract (leaflegacy-present touch.rs): Java forwards
    // raw multi-touch observations — it does NOT disambiguate. Semantics
    // (tap vs double-tap vs drag vs cancellation) live Rust-side, mirroring
    // the input.rs precedent that platform-neutral authority sits in the
    // presentation module. What Java owes the recognizer:
    //   - kind classification (down/up/move/second-down/second-up/cancel)
    //   - for chord events, the TWO-FINGER AVERAGE position in engine space
    //     (the recognizer's drag measurement input — matching the BGI
    //     shell's averageY semantics)
    //   - the uptimeMillis clock at event time (the double-tap window is
    //     wall-clock, not pump-cadence)

    private float scaleX(int[] rect, float surfaceX) {
        return (surfaceX - rect[0]) / rect[2] * 800.0f;
    }

    private float scaleY(int[] rect, float surfaceY) {
        return (surfaceY - rect[1]) / rect[3] * 600.0f;
    }

    /** Two-finger average position mapped into engine-viewport space. */
    private void chordAverage(MotionEvent event, int[] rect, float[] out) {
        float sumX = 0;
        float sumY = 0;
        int count = Math.min(event.getPointerCount(), 2);
        for (int i = 0; i < count; i++) {
            sumX += scaleX(rect, event.getX(i));
            sumY += scaleY(rect, event.getY(i));
        }
        out[0] = sumX / count;
        out[1] = sumY / count;
    }

    private boolean handleTouch(MotionEvent event) {
        int[] rect = LeaflegacyNative.nativeScaleRect();
        if (rect.length < 4 || rect[2] <= 0 || rect[3] <= 0) {
            return false;
        }
        float vx = scaleX(rect, event.getX());
        float vy = scaleY(rect, event.getY());
        long now = SystemClock.uptimeMillis();
        float[] avg = new float[2];
        int action = event.getActionMasked();
        switch (action) {
            case MotionEvent.ACTION_DOWN:
                LeaflegacyNative.nativeTouchEvent(vx, vy, 0, now);
                return true;
            case MotionEvent.ACTION_POINTER_DOWN:
                if (event.getPointerCount() == 2) {
                    chordAverage(event, rect, avg);
                    LeaflegacyNative.nativeTouchEvent(avg[0], avg[1], 3, now);
                }
                return true;
            case MotionEvent.ACTION_POINTER_UP:
                if (event.getPointerCount() == 2) {
                    chordAverage(event, rect, avg);
                    LeaflegacyNative.nativeTouchEvent(avg[0], avg[1], 4, now);
                }
                return true;
            case MotionEvent.ACTION_MOVE:
                if (event.getPointerCount() >= 2) {
                    chordAverage(event, rect, avg);
                    LeaflegacyNative.nativeTouchEvent(avg[0], avg[1], 2, now);
                } else {
                    LeaflegacyNative.nativeTouchEvent(vx, vy, 2, now);
                }
                return true;
            case MotionEvent.ACTION_UP:
                LeaflegacyNative.nativeTouchEvent(vx, vy, 1, now);
                return true;
            case MotionEvent.ACTION_CANCEL:
                LeaflegacyNative.nativeTouchEvent(vx, vy, 5, now);
                return true;
            default:
                return false;
        }
    }

    // ---- lifecycle ----------------------------------------------------------

    @Override
    protected void onPause() {
        super.onPause();
        LeaflegacyNative.nativeAudioPause();
        LeaflegacyNative.nativeFlushSaves();
    }

    @Override
    protected void onResume() {
        super.onResume();
        if (hostReady) {
            LeaflegacyNative.nativeAudioResume();
        }
    }

    @Override
    protected void onDestroy() {
        super.onDestroy();
        synchronized (frameLock) {
            hostReady = false;
        }
        LeaflegacyNative.nativeDestroy();
    }
}
