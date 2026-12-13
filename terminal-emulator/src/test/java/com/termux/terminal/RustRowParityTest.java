package com.termux.terminal;
import junit.framework.TestCase;
import java.util.Random;
/** Compare actual JNI/Rust writes with the original Java implementation. */
public class RustRowParityTest extends TestCase {
    public void testCopiesAndOverlappingCopies() {
        Random random = new Random(20261213);
        int[] points = {32, 65, 0x679c, 0x2070e, 0x1d11e, 0x308, 0x200d, 0x1f600};
        for (int columns : new int[] {1, 2, 3, 8, 80}) {
            TerminalRow[] actual = {new TerminalRow(columns, 0), new TerminalRow(columns, 0)};
            TerminalRowReference[] expected = {new TerminalRowReference(columns, 0), new TerminalRowReference(columns, 0)};
            for (int i = 0; i < 3000; ++i) {
                int target = random.nextInt(2);
                if (i % 3 == 0) {
                    int source = random.nextInt(2);
                    int from = random.nextInt(columns + 1);
                    int to = from + random.nextInt(columns - from + 1);
                    int destination = random.nextInt(columns - (to - from) + 1);
                    actual[target].copyInterval(actual[source], from, to, destination);
                    expected[target].copyInterval(expected[source], from, to, destination);
                } else {
                    int column = random.nextInt(columns);
                    int point = points[random.nextInt(points.length)];
                    if (WcWidthReference.width(point) == 2 && column == columns - 1) continue;
                    long style = random.nextInt(100);
                    if (i % 31 == 0) style = TextStyle.encodeTerminalBitmap(3, 4, 5);
                    actual[target].setChar(column, point, style);
                    expected[target].setChar(column, point, style);
                }
                for (int r = 0; r < 2; ++r) {
                    assertEquals("row=" + r + " step=" + i,
                        new String(expected[r].mText, 0, expected[r].getSpaceUsed()),
                        new String(actual[r].mText, 0, actual[r].getSpaceUsed()));
                    assertEquals(expected[r].mHasTerminalBitmap, actual[r].mHasTerminalBitmap);
                    assertEquals(expected[r].mHasNonOneWidthOrSurrogateChars, actual[r].mHasNonOneWidthOrSurrogateChars);
                    for (int c = 0; c <= columns; ++c) {
                        if (c < columns) assertEquals(expected[r].getStyle(c), actual[r].getStyle(c));
                        assertEquals(expected[r].findStartOfColumn(c), actual[r].findStartOfColumn(c));
                    }
                }
                if (i % 251 == 0) {
                    for (int r = 0; r < 2; ++r) { actual[r].clear(0); expected[r].clear(0); }
                }
            }
        }
    }

    public void testRandomCellWrites() {
        int[] points = {32, 65, 0x679c, 0x2070e, 0x1d11e, 0x308, 0x200d, 0xfe0f, 0x1f600};
        Random random = new Random(722);
        for (int columns : new int[] {1, 2, 3, 8, 80}) {
            TerminalRow actual = new TerminalRow(columns, 0);
            TerminalRowReference expected = new TerminalRowReference(columns, 0);
            for (int i = 0; i < 5000; ++i) {
                int column = random.nextInt(columns);
                int point = points[random.nextInt(points.length)];
                if (WcWidthReference.width(point) == 2 && column == columns - 1) continue;
                long style = random.nextInt(100);
                actual.setChar(column, point, style);
                expected.setChar(column, point, style);
                assertEquals("used at step " + i, expected.getSpaceUsed(), actual.getSpaceUsed());
                assertEquals(new String(expected.mText, 0, expected.getSpaceUsed()),
                    new String(actual.mText, 0, actual.getSpaceUsed()));
                for (int c = 0; c <= columns; ++c) {
                    if (c < columns) assertEquals(expected.getStyle(c), actual.getStyle(c));
                    assertEquals(expected.findStartOfColumn(c), actual.findStartOfColumn(c));
                }
                if (i % 251 == 0) { actual.clear(style); expected.clear(style); }
            }
        }
    }
}
