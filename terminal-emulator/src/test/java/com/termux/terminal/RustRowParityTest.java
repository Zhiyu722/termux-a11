package com.termux.terminal;
import junit.framework.TestCase;
import java.util.Random;
/** Compare actual JNI/Rust writes with the original Java implementation. */
public class RustRowParityTest extends TestCase {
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
                for (int c = 0; c < columns; ++c) {
                    assertEquals(expected.getStyle(c), actual.getStyle(c));
                    assertEquals(expected.findStartOfColumn(c), actual.findStartOfColumn(c));
                }
                if (i % 251 == 0) { actual.clear(style); expected.clear(style); }
            }
        }
    }
}
