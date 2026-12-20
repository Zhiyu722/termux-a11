package com.termux.terminal;

import java.util.Arrays;
import java.util.Objects;

/**
 * Main-looper adapter for the Rust terminal. The parser owns both screen states.
 * Android receives a snapshot at the end of a batch or before each host callback.
 */
public final class TerminalEmulator implements AutoCloseable {

    public static final int MOUSE_LEFT_BUTTON = 0;

    /** Mouse moving while having left mouse button pressed. */
    public static final int MOUSE_LEFT_BUTTON_MOVED = 32;
    public static final int MOUSE_WHEELUP_BUTTON = 64;
    public static final int MOUSE_WHEELDOWN_BUTTON = 65;

    /** Used for invalid data - http://en.wikipedia.org/wiki/Replacement_character#Replacement_character */
    public static final int UNICODE_REPLACEMENT_CHAR = 0xFFFD;

    public static final int TERMINAL_TRANSCRIPT_ROWS_MIN = 100;
    public static final int TERMINAL_TRANSCRIPT_ROWS_MAX = 50000;
    public static final int DEFAULT_TERMINAL_TRANSCRIPT_ROWS = 2000;

    /* The supported terminal cursor styles. */

    public static final int TERMINAL_CURSOR_STYLE_BLOCK = 0;
    public static final int TERMINAL_CURSOR_STYLE_UNDERLINE = 1;
    public static final int TERMINAL_CURSOR_STYLE_BAR = 2;
    public static final int DEFAULT_TERMINAL_CURSOR_STYLE = TERMINAL_CURSOR_STYLE_BLOCK;
    public static final Integer[] TERMINAL_CURSOR_STYLES_LIST = new Integer[]{TERMINAL_CURSOR_STYLE_BLOCK, TERMINAL_CURSOR_STYLE_UNDERLINE, TERMINAL_CURSOR_STYLE_BAR};

    private static final int DECSET_BIT_APPLICATION_CURSOR_KEYS = 1;
    private static final int DECSET_BIT_REVERSE_VIDEO = 1 << 1;
    private static final int DECSET_BIT_CURSOR_ENABLED = 1 << 4;
    private static final int DECSET_BIT_APPLICATION_KEYPAD = 1 << 5;
    private static final int DECSET_BIT_MOUSE_TRACKING_PRESS_RELEASE = 1 << 6;
    private static final int DECSET_BIT_MOUSE_TRACKING_BUTTON_EVENT = 1 << 7;
    private static final int DECSET_BIT_MOUSE_PROTOCOL_SGR = 1 << 9;
    private static final int DECSET_BIT_BRACKETED_PASTE_MODE = 1 << 10;

    private final long handle;
    private final NativeResource resource;
    private final int[] snapshot = new int[17];
    private final int[] event = new int[4];
    private final int[] mDecoded = new int[4096 + 1];
    private final TerminalBuffer mMainBuffer;
    final TerminalBuffer mAltBuffer;
    private TerminalBuffer mScreen;
    private final TerminalOutput mSession;
    TerminalSessionClient mClient;
    public final TerminalColors mColors = new TerminalColors();
    private String mTitle;
    private int mCursorRow, mCursorCol, mCurrentDecSetFlags, mUtf8State;
    private int mCellWidthPixels, mCellHeightPixels;
    private int mCursorStyle = DEFAULT_TERMINAL_CURSOR_STYLE;
    private boolean mCursorBlinkingEnabled, mCursorBlinkState, mAutoScrollDisabled;
    private int mScrollCounter, mTopRow;
    public int mRows, mColumns;
    int mForeColor, mBackColor, mUnderlineColor, mEffect;

    private boolean isDecsetInternalBitSet(int bit) {
        return (mCurrentDecSetFlags & bit) != 0;
    }

    public TerminalEmulator(TerminalOutput session, int columns, int rows, int cellWidthPixels, int cellHeightPixels, Integer transcriptRows, TerminalSessionClient client) {
        mSession = session;
        mScreen = mMainBuffer = new TerminalBuffer(client, columns, getTerminalTranscriptRows(transcriptRows), rows);
        mAltBuffer = new TerminalBuffer(client, columns, rows, rows);
        mClient = client;
        mRows = rows;
        mColumns = columns;
        mCellWidthPixels = cellWidthPixels;
        mCellHeightPixels = cellHeightPixels;
        long id = JNI.engineNew(mMainBuffer.handle, mAltBuffer.handle, cellWidthPixels, cellHeightPixels);
        if (id == 0) throw new IllegalArgumentException("Invalid terminal screens");
        handle = id;
        resource = new NativeResource(this, () -> JNI.engineDrop(id));
        reset();
    }

    public void updateTerminalSessionClient(TerminalSessionClient client) {
        mClient = client;
        setCursorStyle();
        setCursorBlinkState(true);
    }

    public TerminalBuffer getScreen() {
        return mScreen;
    }

    public int getRows() {
        return mRows;
    }

    public int getColumns() {
        return mColumns;
    }

    public int getCellWidthPixels() {
        return mCellWidthPixels;
    }

    public int getCellHeightPixels() {
        return mCellHeightPixels;
    }

    public boolean isAlternateBufferActive() {
        return mScreen == mAltBuffer;
    }

    private int getTerminalTranscriptRows(Integer transcriptRows) {
        if (transcriptRows == null || transcriptRows < TERMINAL_TRANSCRIPT_ROWS_MIN || transcriptRows > TERMINAL_TRANSCRIPT_ROWS_MAX)
            return DEFAULT_TERMINAL_TRANSCRIPT_ROWS;
        else
            return transcriptRows;
    }

    /**
     * @param mouseButton one of the MOUSE_* constants of this class.
     */
    public void sendMouseEvent(int mouseButton, int column, int row, boolean pressed) {
        syncInputProtocols();
        if (!isMouseTrackingActive()) return;
        byte[] data = JNI.mouse(mouseButton, column, row, pressed, mColumns, mRows,
            isDecsetInternalBitSet(DECSET_BIT_MOUSE_TRACKING_BUTTON_EVENT),
            isDecsetInternalBitSet(DECSET_BIT_MOUSE_PROTOCOL_SGR));
        if (data != null) mSession.write(data, 0, data.length);
    }

    public void resize(int columns, int rows, int cellWidthPixels, int cellHeightPixels) {
        if (!JNI.engineResize(handle, columns, rows, cellWidthPixels, cellHeightPixels))
            throw new IllegalArgumentException("rows=" + rows + ", columns=" + columns);
        mCellWidthPixels = cellWidthPixels;
        mCellHeightPixels = cellHeightPixels;
        sync();
    }

    public int getCursorRow() {
        return mCursorRow;
    }

    public int getCursorCol() {
        return mCursorCol;
    }

    /** Get the terminal cursor style. It will be one of {@link #TERMINAL_CURSOR_STYLES_LIST} */
    public int getCursorStyle() {
        return mCursorStyle;
    }

    /** Set the terminal cursor style. */
    public void setCursorStyle() {
        Integer cursorStyle = null;

        if (mClient != null)
            cursorStyle = mClient.getTerminalCursorStyle();

        if (cursorStyle == null || !Arrays.asList(TERMINAL_CURSOR_STYLES_LIST).contains(cursorStyle))
            mCursorStyle = DEFAULT_TERMINAL_CURSOR_STYLE;
        else
            mCursorStyle = cursorStyle;
    }

    public boolean isReverseVideo() {
        return isDecsetInternalBitSet(DECSET_BIT_REVERSE_VIDEO);
    }

    public boolean isCursorEnabled() {
        return isDecsetInternalBitSet(DECSET_BIT_CURSOR_ENABLED);
    }
    public boolean shouldCursorBeVisible() {
        if (!isCursorEnabled())
            return false;
        else
            return mCursorBlinkingEnabled ? mCursorBlinkState : true;
    }

    public void setCursorBlinkingEnabled(boolean cursorBlinkingEnabled) {
        this.mCursorBlinkingEnabled = cursorBlinkingEnabled;
    }

    public void setCursorBlinkState(boolean cursorBlinkState) {
        this.mCursorBlinkState = cursorBlinkState;
    }

    private void syncInputProtocols() {
        if (mSession instanceof TerminalSession) {
            ((TerminalSession) mSession).synchronizeInputProtocols();
        }
    }

    void synchronizeInputProtocols(long pty, int shellPid) {
        int flags = JNI.engineForeground(handle, pty, shellPid);
        if (flags >= 0) mCurrentDecSetFlags = flags;
    }

    public boolean isKeypadApplicationMode() {
        syncInputProtocols();
        return isDecsetInternalBitSet(DECSET_BIT_APPLICATION_KEYPAD);
    }

    public boolean isCursorKeysApplicationMode() {
        syncInputProtocols();
        return isDecsetInternalBitSet(DECSET_BIT_APPLICATION_CURSOR_KEYS);
    }

    /** If mouse events are being sent as escape codes to the terminal. */
    public boolean isMouseTrackingActive() {
        syncInputProtocols();
        return isDecsetInternalBitSet(DECSET_BIT_MOUSE_TRACKING_PRESS_RELEASE) || isDecsetInternalBitSet(DECSET_BIT_MOUSE_TRACKING_BUTTON_EVENT);
    }

    /** Decode in bounded chunks. Android supplies its own Unicode assignment table. */
    public void append(byte[] buffer, int length) {
        syncInputProtocols();
        if (length < 0 || length > buffer.length) throw new IndexOutOfBoundsException();
        for (int offset = 0; offset < length;) {
            int chunk = Math.min(mDecoded.length - 1, length - offset);
            long result = JNI.decodeUtf8(mUtf8State, buffer, offset, chunk, mDecoded);
            if (result < 0) throw new IllegalArgumentException("Invalid terminal input buffer");
            int count = (int) (result >>> 32);
            for (int i = 0; i < count; i++) {
                int point = mDecoded[i];
                if (point >= (1 << 21)) {
                    point &= 0x1fffff;
                    int type = Character.getType(point);
                    mDecoded[i] = (type == Character.UNASSIGNED || type == Character.SURROGATE)
                        ? UNICODE_REPLACEMENT_CHAR : point;
                }
            }
            if (count > 0) dispatch(mDecoded, count);
            // A reset in this chunk must not discard the partial character following it.
            mUtf8State = (int) result;
            offset += chunk;
        }
    }

    public void processCodePoint(int point) {
        dispatch(new int[]{point}, 1);
    }

    public void doDecSetOrReset(boolean enabled, int mode) {
        JNI.engineDec(handle, enabled, mode);
        sync();
    }

    private void sync() {
        dispatch(mDecoded, 0);
    }

    private void dispatch(int[] input, int count) {
        int offset = 0;
        do {
            int consumed = JNI.engineProcess(handle, input, offset, count - offset, snapshot);
            if (consumed < 0 || (consumed == 0 && count > offset && snapshot[16] == 0))
                throw new IllegalStateException("Terminal is closed or input is invalid");
            offset += consumed;
            mCursorCol = snapshot[0];
            mCursorRow = snapshot[1];
            mScreen = snapshot[2] == 0 ? mMainBuffer : mAltBuffer;
            mCurrentDecSetFlags = snapshot[3];
            if (snapshot[4] >= 0) mCursorStyle = snapshot[4];
            mForeColor = snapshot[5];
            mBackColor = snapshot[6];
            mUnderlineColor = snapshot[7];
            mEffect = snapshot[8];
            mScrollCounter += snapshot[9];
            mMainBuffer.syncSize(snapshot[10], snapshot[11], snapshot[12]);
            mAltBuffer.syncSize(snapshot[13], snapshot[14], snapshot[15]);
            mColumns = mScreen.mColumns;
            mRows = mScreen.mScreenRows;
            for (int pending = snapshot[16]; pending > 0; --pending) deliverEvent();
        } while (offset < count);
        mScreen.doTerminalBitmapsGC(300000);
    }

    // Event tags are paired with jni/engine.rs. No native lock spans a callback.
    private void deliverEvent() {
        try {
            Object data = JNI.engineEvent(handle, event, mColors.mCurrentColors, TerminalColors.COLOR_SCHEME.mDefaultColors);
            switch (event[0]) {
                case 1: mSession.write((String) data); break;
                case 2: mSession.onBell(); break;
                case 3:
                    if (mClient != null) mClient.onTerminalCursorStateChange(event[1] != 0);
                    break;
                case 4:
                    setCursorStyle();
                    mUtf8State = 0;
                    mColors.reset();
                    mSession.onColorsChanged();
                    break;
                case 5: setTitle((String) data); break;
                case 6: mSession.onCopyTextToClipboard((String) data); break;
                case 7: mMainBuffer.clearTerminalBitmaps(); break;
                case 8:
                    if (data != null) mSession.write((String) data);
                    if (event[1] != 0) mSession.onColorsChanged();
                    break;
                case 9:
                    int lines = mScreen.addSixel((int[]) data, event[1], event[2], mCursorCol, mCursorRow,
                        mCellWidthPixels, mCellHeightPixels);
                    JNI.engineImage(handle, lines, -1);
                    sync();
                    break;
                case 10:
                    if (mCellWidthPixels <= 0 || mCellHeightPixels <= 0) break;
                    int[] delta = mScreen.addTerminalBitmapForImage((byte[]) data, mCursorCol, mCursorRow,
                        mCellWidthPixels, mCellHeightPixels, event[1], event[2], event[3] != 0);
                    if (delta[1] == 0) break;
                    int col = mCursorCol + delta[1];
                    if (col < mColumns - 1) delta[0]--;
                    else col = 0;
                    JNI.engineImage(handle, delta[0], col);
                    sync();
                    break;
            }
        } catch (OutOfMemoryError e) {
            Logger.logError(mClient, "TerminalEmulator", "Insufficient memory for terminal event");
        }
    }

    public int getScrollCounter() {
        return mScrollCounter;
    }

    public void clearScrollCounter() {
        mScrollCounter = 0;
    }

    public boolean isAutoScrollDisabled() {
        return mAutoScrollDisabled;
    }

    public void toggleAutoScrollDisabled() {
        mAutoScrollDisabled = !mAutoScrollDisabled;
    }

    public int getTopRow() {
        return mTopRow;
    }

    public void setTopRow(int topRow) {
        mTopRow = topRow;
    }

    public void reset() {
        JNI.engineReset(handle);
        sync();
    }

    public String getSelectedText(int x1, int y1, int x2, int y2) {
        return mScreen.getSelectedText(x1, y1, x2, y2);
    }

    /** Get the terminal session's title (null if not set). */
    public String getTitle() {
        return mTitle;
    }

    /** Change the terminal session's title. */
    private void setTitle(String newTitle) {
        String oldTitle = mTitle;
        mTitle = newTitle;
        if (!Objects.equals(oldTitle, newTitle)) {
            mSession.titleChanged(oldTitle, newTitle);
        }
    }

    /** If DECSET 2004 is set, prefix paste with "\033[200~" and suffix with "\033[201~". */
    public void paste(String text) {
        syncInputProtocols();
        byte[] data = JNI.paste(text, isDecsetInternalBitSet(DECSET_BIT_BRACKETED_PASTE_MODE));
        if (data != null) mSession.write(data, 0, data.length);
    }

    @Override public void close() {
        resource.close();
        mMainBuffer.close();
        mAltBuffer.close();
    }

    @Override public String toString() {
        return "TerminalEmulator[size=" + mColumns + "x" + mRows + "]";
    }
}
