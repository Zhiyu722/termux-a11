package com.termux.terminal;

import java.util.HashSet;
import java.util.Set;
import java.util.HashMap;

import android.graphics.Bitmap;
import android.graphics.Rect;

import android.os.SystemClock;

/**
 * A circular buffer of {@link TerminalRow}:s which keeps notes about what is visible on a logical screen and the scroll
 * history.
 * <p>
 * See {@link #externalToInternalRow(int)} for how to map from logical screen rows to array indices.
 */
public final class TerminalBuffer implements AutoCloseable {

    public static final String LOG_TAG = "TerminalBuffer";



    private TerminalSessionClient mClient;

    final long handle;
    private final NativeResource resource;
    private TerminalRow[] snapshots;
    int mTotalRows;
    int mScreenRows, mColumns;

    /**
     * The {@link TerminalSixel} if a sixel command is being processed, from which the final
     * {@link TerminalBitmap} is created.
     */
    private TerminalSixel mTerminalSixel;


    /** The map for bitmap number to the {@link TerminalBitmap} loaded in the terminal. */
    private final HashMap<Integer, TerminalBitmap> mTerminalBitmaps;

    /** The time since last garbage collection for all the {@link TerminalBitmap} that are loaded in the terminal. */
    private long mTerminalBitmapsLastGC;

    /**
     * The bitmap number start for {@link #mTerminalBitmaps} keys.
     *
     * The bitmap number and coordinates are encoded in the `long` {@link TerminalRow#mStyle} for
     * the `TerminalRow` character of a column by
     * {@link TerminalBitmap#buildOrThrow(TerminalBuffer, int, Bitmap, int, int, int, int)} by
     * getting encoded value from {@link TextStyle#encodeTerminalBitmap(int, int, int)}.
     * The `TerminalRenderer.render()` then checks during rendering terminal output whether a
     * character at a row/coloumn index is a bitmap instead of text by calling
     * `TextStyle.isTerminalBitmap()`.
     */
    public static final int TERMINAL_BITMAP__NUM_START = 0;

    /**
     * The bitmap number end for {@link #mTerminalBitmaps} keys.
     */
    public static final int TERMINAL_BITMAP__NUM_END = Integer.MAX_VALUE;




    public TerminalBuffer(int columns, int totalRows, int screenRows) {
        this(null, columns, totalRows, screenRows);
    }

    /**
     * Create a transcript screen.
     *
     * @param client    the {@link TerminalSessionClient}.
     * @param columns    the width of the screen in characters.
     * @param totalRows  the height of the entire text area, in rows of text.
     * @param screenRows the height of just the screen, not including the transcript that holds lines that have scrolled off
     *                   the top of the screen.
     */
    public TerminalBuffer(TerminalSessionClient client, int columns, int totalRows, int screenRows) {
        mClient = client;

        mColumns = columns;
        mScreenRows = screenRows;
        mTotalRows = Math.max(totalRows, screenRows);
        long id = JNI.screenNew(columns, screenRows, mTotalRows);
        if (id == 0) throw new IllegalArgumentException("Invalid screen dimensions");
        handle = id;
        resource = new NativeResource(this, () -> JNI.screenDrop(id));
        snapshots = new TerminalRow[screenRows];
        mTerminalBitmaps = new HashMap<>();
        mTerminalBitmapsLastGC = SystemClock.uptimeMillis();
    }



    public TerminalSessionClient getClient() {
        return mClient;
    }


    public String getTranscriptText() {
        return getSelectedText(0, -getActiveTranscriptRows(), mColumns, mScreenRows).trim();
    }

    public String getTranscriptTextWithoutJoinedLines() {
        return getSelectedText(0, -getActiveTranscriptRows(), mColumns, mScreenRows, false).trim();
    }

    public String getTranscriptTextWithFullLinesJoined() {
        return getSelectedText(0, -getActiveTranscriptRows(), mColumns, mScreenRows, true, true).trim();
    }

    public String getSelectedText(int selX1, int selY1, int selX2, int selY2) {
        return getSelectedText(selX1, selY1, selX2, selY2, true);
    }

    public String getSelectedText(int selX1, int selY1, int selX2, int selY2, boolean joinBackLines) {
        return getSelectedText(selX1, selY1, selX2, selY2, joinBackLines, false);
    }

    public String getSelectedText(int selX1, int selY1, int selX2, int selY2, boolean joinBackLines, boolean joinFullLines) {
        return JNI.screenText(handle, selX1, selY1, selX2, selY2, joinBackLines, joinFullLines, false);
    }

    public String getWordAtLocation(int x, int y) {
        return JNI.screenText(handle, x, y, x, y, true, true, true);
    }

    public int getActiveTranscriptRows() {
        return Math.max(0, JNI.screenHistory(handle, false));
    }

    public int getActiveRows() {
        return getActiveTranscriptRows() + mScreenRows;
    }

    /** Internal row zero is the oldest line currently retained by the Rust deque. */
    public int externalToInternalRow(int externalRow) {
        int internal = externalRow + getActiveTranscriptRows();
        if (internal < 0 || externalRow >= mScreenRows)
            throw new IllegalArgumentException("Invalid screen row " + externalRow);
        return internal;
    }

    /** Snapshots are valid until the next render or resize. Cache just one viewport. */
    public synchronized TerminalRow getLine(int row) {
        int slot = row % snapshots.length;
        if (slot < 0) slot += snapshots.length;
        TerminalRow line = snapshots[slot];
        if (line == null) line = snapshots[slot] = new TerminalRow(mColumns, TextStyle.NORMAL);
        line.readFromScreen(handle, row);
        return line;
    }

    public TerminalRow allocateFullLineIfNecessary(int row) {
        return getLine(row - getActiveTranscriptRows());
    }

    public void setLineWrap(int row) { JNI.screenWrap(handle, row, 1); }
    public boolean getLineWrap(int row) { return JNI.screenWrap(handle, row, -1); }
    public void clearLineWrap(int row) { JNI.screenWrap(handle, row, 0); }

    public synchronized void resize(int columns, int rows, int total, int[] cursor, long style, boolean alt) {
        long position = JNI.screenResize(handle, columns, rows, total, cursor[0], cursor[1], style, alt);
        if (position < 0) throw new IllegalArgumentException("Invalid terminal size");
        mColumns = columns;
        mScreenRows = rows;
        mTotalRows = alt ? rows : Math.max(total, rows);
        snapshots = new TerminalRow[rows];
        cursor[0] = (int) position;
        cursor[1] = (int) (position >>> 32);
    }

    public void scrollDownOneLine(int top, int bottom, long style) {
        if (!JNI.screenScroll(handle, top, bottom, style)) throw new IllegalArgumentException("Invalid scroll region");
    }

    public void blockCopy(int sx, int sy, int w, int h, int dx, int dy) {
        if (w <= 0 || h <= 0) return;
        if (!JNI.screenCopy(handle, sx, sy, w, h, dx, dy)) throw new IllegalArgumentException("Invalid screen copy");
    }

    public void blockSet(int sx, int sy, int w, int h, int val, long style) {
        if (w <= 0 || h <= 0) return;
        if (!JNI.screenFill(handle, sx, sy, w, h, val, style)) throw new IllegalArgumentException("Invalid screen fill");
    }

    public void setChar(int column, int row, int codePoint, long style) {
        if (!JNI.screenSet(handle, column, row, codePoint, style))
            throw new IllegalArgumentException("Invalid character at " + column + "," + row);
    }

    public long getStyleAt(int externalRow, int column) {
        return JNI.screenStyle(handle, externalRow, column);
    }

    public void setOrClearEffect(int bits, boolean set, boolean reverse, boolean rectangular, int leftMargin,
                                 int rightMargin, int top, int left, int bottom, int right) {
        JNI.screenEffects(handle, bits, set, reverse, rectangular, leftMargin, rightMargin, top, left, bottom, right);
    }

    public synchronized void clearTranscript() {
        JNI.screenHistory(handle, true);
        clearTerminalBitmaps();
    }

    @Override public synchronized void close() {
        resource.close();
        clearTerminalBitmaps();
        sixelClear();
    }

    public synchronized TerminalBitmap getTerminalBitmap(long style) {
        int bitmapNum = TextStyle.getTerminalBitmapNum(style);
        return bitmapNum >= TERMINAL_BITMAP__NUM_START ? mTerminalBitmaps.get(bitmapNum): null;
    }

    public synchronized void clearTerminalBitmaps() {
        mTerminalBitmaps.clear();
    }

    public synchronized Bitmap getSixelBitmap(long style) {
        TerminalBitmap terminalBitmap = getTerminalBitmap(style);
        return terminalBitmap != null ? terminalBitmap.mBitmap : null;
    }


    public synchronized Rect getSixelRect(long style) {
        TerminalBitmap terminalBitmap = getTerminalBitmap(style);
        if (terminalBitmap == null) {
            return null;
        }

        int x = TextStyle.getTerminalBitmapX(style);
        int y = TextStyle.getTerminalBitmapY(style);
        return new Rect(
            x * terminalBitmap.mCellWidth,
            y * terminalBitmap.mCellHeight,
            (x + 1) * terminalBitmap.mCellWidth,
            (y + 1) * terminalBitmap.mCellHeight);
    }


    public synchronized void sixelStart(int width, int height) {
        mTerminalSixel = TerminalSixel.build(getClient(), width, height);
    }

    public synchronized int sixelEnd(int x, int y, int cellW, int cellH) {
        if (mTerminalSixel == null) return 0;

        int bitmapNum = getFreeTerminalBitmapNum();
        if (bitmapNum < TERMINAL_BITMAP__NUM_START) {
            Logger.logError(mClient, LOG_TAG, "Cannot create more than " + TERMINAL_BITMAP__NUM_END + " bitmaps");
            return 0;
        }

        TerminalBitmap terminalBitmap = TerminalBitmap.build(this, bitmapNum, mTerminalSixel, x, y, cellW, cellH);
        mTerminalSixel = null;
        if (terminalBitmap == null || terminalBitmap.getBitmap() == null) {
            return 0;
        }
        mTerminalBitmaps.put(bitmapNum, terminalBitmap);

        doTerminalBitmapsGC(30000);
        return terminalBitmap.mScrollLines;
    }

    /** Clears the {@link #mTerminalSixel} by setting it to `null`. */
    public synchronized void sixelClear() {
        mTerminalSixel = null;
    }

    /**
     * Clears the {@link #mTerminalSixel} by setting it to `null` and logs error.
     * Call this on error if further sixel commands/data should be parsed to prevent them from
     * printing on terminal, but sixel rendering should be ignored.
     */
    public synchronized void sixelIgnore() {
        Logger.logError(mClient, LOG_TAG, "Ignoring sixel rendering");
        mTerminalSixel = null;
    }

    public synchronized boolean sixelReadData(int codePoint, int repeat) {
        //  If an error occurred during processing (like OOM), then remaining sixel command is
        //  completely read, but is ignored.
        if (mTerminalSixel != null) {
            if (!mTerminalSixel.readData(codePoint, repeat)) {
                sixelIgnore();
                return false;
            }
        }
        return true;
    }

    public synchronized boolean sixelResize(int sixelWidth, int sixelHeight) {
        //  If an error occurred during processing (like OOM), then remaining sixel command is
        //  completely read, but is ignored.
        if (mTerminalSixel != null) {
            if (!mTerminalSixel.resize(sixelWidth, sixelHeight)) {
                sixelIgnore();
                return false;
            }
        }
        return true;
    }

    public synchronized void sixelSetColor(int color) {
        if (mTerminalSixel != null)
            mTerminalSixel.setColor(color);
    }

    public synchronized void sixelSetRGBColor(int color, int r, int g, int b) {
        if (mTerminalSixel != null)
            mTerminalSixel.setRGBColor(color, r, g, b);
    }



    private synchronized int getFreeTerminalBitmapNum() {
        int bitmapNum = TERMINAL_BITMAP__NUM_START;
        while (mTerminalBitmaps.containsKey(bitmapNum)) {
            bitmapNum++;
            if (bitmapNum == TERMINAL_BITMAP__NUM_END) {
                return -1;
            }
        }
        return bitmapNum;
    }


    public synchronized int[] addTerminalBitmapForImage(byte[] image, int x, int y, int cellW, int cellH, int width, int height, boolean shouldPreserveAspectRatio) {
        int bitmapNum = getFreeTerminalBitmapNum();
        if (bitmapNum < TERMINAL_BITMAP__NUM_START) {
            Logger.logError(mClient, LOG_TAG, "Cannot create more than " + TERMINAL_BITMAP__NUM_END + " bitmaps");
            return new int[] {0, 0};
        }

        TerminalBitmap terminalBitmap = TerminalBitmap.build(this, bitmapNum, image, x, y,
            cellW, cellH, width, height, shouldPreserveAspectRatio);
        if (terminalBitmap == null || terminalBitmap.getBitmap() == null) {
            return new int[] {0, 0};
        }
        mTerminalBitmaps.put(bitmapNum, terminalBitmap);

        doTerminalBitmapsGC(30000);
        return terminalBitmap.mCursorDelta;
    }


    public synchronized void doTerminalBitmapsGC(int timeDelta) {
        if (mTerminalBitmaps.isEmpty() || mTerminalBitmapsLastGC + timeDelta > SystemClock.uptimeMillis()) {
            return;
        }

        Set<Integer> bitmapsToKeep = new HashSet<>();

        for (int bitmap : JNI.screenBitmaps(handle)) bitmapsToKeep.add(bitmap);

        Set<Integer> bitmapNums = new HashSet<>(mTerminalBitmaps.keySet());
        for (Integer bitmapNum: bitmapNums) {
            if (!bitmapsToKeep.contains(bitmapNum)) {
                mTerminalBitmaps.remove(bitmapNum);
            }
        }

        mTerminalBitmapsLastGC = SystemClock.uptimeMillis();
    }

}
