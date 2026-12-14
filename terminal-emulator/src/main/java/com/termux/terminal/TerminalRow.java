package com.termux.terminal;

import java.util.Arrays;

/**
 * A row in a terminal, composed of a fixed number of cells.
 * <p>
 * The text in the row is stored in a char[] array, {@link #mText}, for quick access during rendering.
 */
public final class TerminalRow {

    private static final float SPARE_CAPACITY_FACTOR = 1.5f;

    /** The number of columns in this terminal row. */
    private final int mColumns;
    /** The text filling this terminal row. */
    public char[] mText;
    /** The number of java chars used in {@link #mText}. */
    private int mSpaceUsed;
    /** Rust fills this reusable buffer only for complex screen snapshots. */
    private byte[] mDisplayWidths;
    /** If this row has been line wrapped due to text output at the end of line. */
    boolean mLineWrap;
    /** The style bits of each cell in the row. See {@link TextStyle}. */
    final long[] mStyle;
    /** If this row might contain chars with width != 1, used for deactivating fast path */
    boolean mHasNonOneWidthOrSurrogateChars;
    /** If this row has a {@link TerminalBitmap}. Used for performance only. */
    public boolean mHasTerminalBitmap;

    /** Construct a blank row (containing only whitespace, ' ') with a specified style. */
    public TerminalRow(int columns, long style) {
        mColumns = columns;
        mText = new char[(int) (SPARE_CAPACITY_FACTOR * columns)];
        mStyle = new long[columns];
        clear(style);
    }

    /** The source interval is exclusive at sourceX2, including for overlapping copies. */
    public void copyInterval(TerminalRow line, int sourceX1, int sourceX2, int destinationX) {
        char[] source = this == line ? Arrays.copyOf(line.mText, line.mText.length) : line.mText;
        // Reserve before pinning. Copying may add source glyphs, combining marks and
        // spaces where a wide glyph crosses either edge of the destination interval.
        int required = Math.addExact(mSpaceUsed, Math.addExact(line.mSpaceUsed,
            Math.addExact(Math.multiplyExact(2, mColumns), 4)));
        if (mText.length < required) mText = Arrays.copyOf(mText, required);
        mDisplayWidths = null;
        long result = JNI.rowCopy(mText, mStyle, mSpaceUsed, mHasNonOneWidthOrSurrogateChars,
            source, line.mSpaceUsed, line.mColumns, this == line ? null : line.mStyle,
            line.mHasNonOneWidthOrSurrogateChars, sourceX1, sourceX2, destinationX);
        if (result < 0) throw new IllegalArgumentException("Invalid terminal row copy: " + result);
        mSpaceUsed = (int) result;
        mHasNonOneWidthOrSurrogateChars = (result & (1L << 32)) != 0;
        mHasTerminalBitmap |= (result & (1L << 33)) != 0;
    }

    /** Refresh a renderer snapshot. A negative length requests a larger UTF-16 buffer. */
    void readFromScreen(long screen, int row) {
        long state;
        while ((state = JNI.screenLine(screen, row, mText, mStyle, mDisplayWidths)) < 0) {
            if (mText.length < -state) mText = new char[(int) -state];
            mDisplayWidths = new byte[mText.length];
        }
        if (state == 0) {
            clear(TextStyle.NORMAL);
            mLineWrap = false;
            return;
        }
        mSpaceUsed = (int) state;
        mHasNonOneWidthOrSurrogateChars = (state & (1L << 32)) != 0;
        mHasTerminalBitmap = (state & (1L << 33)) != 0;
        mLineWrap = (state & (1L << 34)) != 0;
    }

    public int getSpaceUsed() {
        return mSpaceUsed;
    }

    /** Terminal columns occupied by the code point starting at a UTF-16 index. */
    public int getDisplayWidth(int utf16Index) {
        if (!mHasNonOneWidthOrSurrogateChars) return 1;
        // A row edited independently of the screen has no native snapshot.
        return mDisplayWidths == null ? WcWidth.width(mText, utf16Index) : mDisplayWidths[utf16Index];
    }

    /** Column indices may refer to the second half of a wide glyph. */
    public int findStartOfColumn(int column) {
        int result = JNI.rowLookup(mText, mSpaceUsed, mColumns, column, false);
        if (result < 0) throw new IllegalArgumentException("Invalid terminal column: " + column);
        return result;
    }

    public void clear(long style) {
        Arrays.fill(mText, ' ');
        Arrays.fill(mStyle, style);
        mSpaceUsed = mColumns;
        mHasNonOneWidthOrSurrogateChars = false;
        mHasTerminalBitmap = false;
    }

    /** Write a cell through Rust while retaining the renderer-facing UTF-16 arrays. */
    public void setChar(int columnToSet, int codePoint, long style) {
        // Reserve before pinning: a replacement can add a surrogate pair and spaces.
        if (mText.length - mSpaceUsed < 4)
            mText = Arrays.copyOf(mText, Math.max(mText.length + mColumns, mSpaceUsed + 4));
        mDisplayWidths = null;
        long result = JNI.rowSetChar(mText, mStyle, mSpaceUsed,
            mHasNonOneWidthOrSurrogateChars, columnToSet, codePoint, style);
        if (result < 0)
            throw new IllegalArgumentException("TerminalRow.setChar(): column=" + columnToSet
                + ", codePoint=" + codePoint + ", error=" + result);
        mSpaceUsed = (int) result;
        mHasNonOneWidthOrSurrogateChars = (result >>> 32) != 0;
        if (TextStyle.isTerminalBitmap(style)) mHasTerminalBitmap = true;
    }

    boolean isBlank() {
        for (int charIndex = 0, charLen = getSpaceUsed(); charIndex < charLen; charIndex++)
            if (mText[charIndex] != ' ') return false;
        return true;
    }

    public final long getStyle(int column) {
        return mStyle[column];
    }

}
