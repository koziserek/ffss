package io.github.koziserek.ffss;

import android.content.Intent;
import android.graphics.Insets;
import android.net.Uri;
import android.os.Bundle;
import android.os.Environment;
import android.provider.Settings;
import android.util.Log;
import android.view.InputDevice;
import android.view.KeyEvent;
import android.view.MotionEvent;
import android.view.View;
import android.view.WindowInsets;
import android.view.inputmethod.InputMethodManager;

import com.google.androidgamesdk.GameActivity;

/**
 * The window of ffss on Android. The app itself is the Rust library
 * (crates/ffss-android), which GameActivity starts and draws for. What is
 * here is only what has to be done from Java:
 *
 * - asking for access to all files, since ffss works on files by their
 *   paths;
 * - saying which edges of the screen Android keeps for its own bars;
 * - showing and hiding the keyboard on the screen, on a tap with three
 *   fingers only;
 * - passing on what a pen or a mouse does. The windowing library under the
 *   Rust side takes every pointer for a finger and drops hover, the side
 *   buttons and the wheel, so those events go to ffss directly
 *   (crates/ffss-ui/src/pen.rs) and not to GameActivity.
 */
public class MainActivity extends GameActivity {
    private static final String TAG = "ffss";

    static {
        System.loadLibrary("ffss_android");
    }

    private static native void pointerEvent(
            int action, float x, float y, int buttons, boolean mouse, float scrollX, float scrollY);

    private static native void screenEdges(int top, int bottom, int left, int right);

    /** How long three fingers may stay down and still be a tap. */
    private static final long THREE_FINGER_TAP_MS = 600;

    /** Three fingers are down, and the app is not told of them. */
    private boolean threeFingers = false;

    /** When the third finger came down. */
    private long threeFingersSince = 0;

    /** The buttons the last pointer event had, to log a change once. */
    private int lastButtons = 0;

    @Override
    protected void onCreate(Bundle savedInstanceState) {
        super.onCreate(savedInstanceState);
        // The app draws under Android's bars, where nothing can be clicked:
        // ffss is told how wide they are and keeps its buttons out
        // (crates/ffss-ui/src/bars.rs).
        View window = getWindow().getDecorView();
        window.setOnApplyWindowInsetsListener((view, insets) -> {
            // The keyboard on the screen counts as an edge too, so that
            // the app ends above it and not under it.
            Insets bars = insets.getInsets(WindowInsets.Type.systemBars()
                    | WindowInsets.Type.displayCutout()
                    | WindowInsets.Type.ime());
            screenEdges(bars.top, bars.bottom, bars.left, bars.right);
            return view.onApplyWindowInsets(insets);
        });
        window.requestApplyInsets();
        if (!Environment.isExternalStorageManager()) {
            Intent ask = new Intent(
                    Settings.ACTION_MANAGE_APP_ALL_FILES_ACCESS_PERMISSION,
                    Uri.parse("package:" + getPackageName()));
            try {
                startActivity(ask);
            } catch (RuntimeException e) {
                // A system without that page: the app runs, and reads
                // only its own folder and the shared media.
                Log.w(TAG, "could not ask for access to all files", e);
            }
        }
    }

    /** Hands a pen's or a mouse's event to ffss. False for a finger. */
    private boolean penOrMouse(MotionEvent e) {
        int tool = e.getToolType(0);
        boolean mouse = tool == MotionEvent.TOOL_TYPE_MOUSE;
        if (!mouse
                && tool != MotionEvent.TOOL_TYPE_STYLUS
                && tool != MotionEvent.TOOL_TYPE_ERASER) {
            return false;
        }
        int buttons = e.getButtonState();
        if (buttons != lastButtons) {
            // Which button of a pen is which differs between tablets; this
            // line in `adb logcat -s ffss` says what one sends.
            Log.i(TAG, "pointer buttons " + lastButtons + " -> " + buttons
                    + " (tool " + tool + ", action " + e.getActionMasked() + ")");
            lastButtons = buttons;
        }
        pointerEvent(
                e.getActionMasked(),
                e.getX(),
                e.getY(),
                buttons,
                mouse,
                e.getAxisValue(MotionEvent.AXIS_HSCROLL),
                e.getAxisValue(MotionEvent.AXIS_VSCROLL));
        return true;
    }

    /**
     * A tap with three fingers shows or hides the keyboard on the screen,
     * and nothing else does: ffss never asks for it itself. From the third
     * finger on the touch is kept from the app, which is told that the
     * touch it saw begin has been called off, so that the tap clicks
     * nothing. True when the event was taken.
     */
    private boolean threeFingerTap(MotionEvent e) {
        if (e.getToolType(0) != MotionEvent.TOOL_TYPE_FINGER) {
            return false;
        }
        int action = e.getActionMasked();
        if (!threeFingers) {
            if (action != MotionEvent.ACTION_POINTER_DOWN || e.getPointerCount() != 3) {
                return false;
            }
            threeFingers = true;
            threeFingersSince = e.getEventTime();
            MotionEvent off = MotionEvent.obtain(e);
            off.setAction(MotionEvent.ACTION_CANCEL);
            super.dispatchTouchEvent(off);
            off.recycle();
            return true;
        }
        if (action == MotionEvent.ACTION_UP || action == MotionEvent.ACTION_CANCEL) {
            threeFingers = false;
            // A tap, not three fingers resting on the screen.
            if (action == MotionEvent.ACTION_UP
                    && e.getEventTime() - threeFingersSince < THREE_FINGER_TAP_MS) {
                toggleKeyboard();
            }
        }
        return true;
    }

    private void toggleKeyboard() {
        InputMethodManager keyboard = getSystemService(InputMethodManager.class);
        if (keyboard == null || mSurfaceView == null) {
            return;
        }
        WindowInsets insets = getWindow().getDecorView().getRootWindowInsets();
        boolean shown = insets != null && insets.isVisible(WindowInsets.Type.ime());
        if (shown) {
            keyboard.hideSoftInputFromWindow(mSurfaceView.getWindowToken(), 0);
        } else {
            mSurfaceView.requestFocus();
            keyboard.showSoftInput(mSurfaceView, 0);
        }
    }

    @Override
    public boolean dispatchTouchEvent(MotionEvent e) {
        return threeFingerTap(e) || penOrMouse(e) || super.dispatchTouchEvent(e);
    }

    @Override
    public boolean dispatchGenericMotionEvent(MotionEvent e) {
        return penOrMouse(e) || super.dispatchGenericMotionEvent(e);
    }

    @Override
    public boolean dispatchKeyEvent(KeyEvent e) {
        // Some pens send a button as a key. Nothing is done with it yet;
        // the log says which, so that it can be given a meaning.
        if (e.getAction() == KeyEvent.ACTION_DOWN
                && (e.getSource() & InputDevice.SOURCE_STYLUS) == InputDevice.SOURCE_STYLUS) {
            Log.i(TAG, "pen key " + KeyEvent.keyCodeToString(e.getKeyCode()));
        }
        return super.dispatchKeyEvent(e);
    }
}
