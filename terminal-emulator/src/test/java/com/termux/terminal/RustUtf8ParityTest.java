package com.termux.terminal;
import junit.framework.TestCase;
import java.util.ArrayList;
import java.util.Random;
public class RustUtf8ParityTest extends TestCase {
    private int state;
    private final ArrayList<String> events = new ArrayList<>();
    private void input(int value) {
        long result = JNI.utf8Step(state, (byte)value);
        state = (int)result;
        if ((result & (1L << 55)) != 0) events.add("E65533");
        int kind = (int)((result >>> 53) & 3);
        if (kind == 0) return;
        int point = (int)((result >>> 32) & 0x1fffff);
        if (kind == 2) {
            int type = Character.getType(point);
            if (type == Character.UNASSIGNED || type == Character.SURROGATE) point = 0xfffd;
        }
        events.add("P" + point);
    }
    public void testAllBytePairsAndRandomStreams() {
        Utf8Reference reference = new Utf8Reference();
        for (int a = 0; a < 256; ++a) {
            for (int b = 0; b < 256; ++b) {
                state = 0; reference.reset(); events.clear(); reference.events.clear();
                input(a); input(b); reference.processByte((byte)a); reference.processByte((byte)b);
                assertEquals(reference.events, events);
            }
        }
        Random random = new Random(722);
        for (int i = 0; i < 200000; ++i) {
            if (i % 113 == 0) { state = 0; reference.reset(); }
            events.clear(); reference.events.clear();
            int value = random.nextInt(256);
            input(value); reference.processByte((byte)value);
            assertEquals("byte=" + i, reference.events, events);
        }
    }
    public void testEveryUnicodeSequence() {
        Utf8Reference reference = new Utf8Reference();
        for (int point = 0; point <= Character.MAX_CODE_POINT; ++point) {
            byte[] bytes = new String(Character.toChars(point)).getBytes(java.nio.charset.StandardCharsets.UTF_8);
            state = 0; reference.reset(); events.clear(); reference.events.clear();
            for (byte value : bytes) { input(value); reference.processByte(value); }
            assertEquals("point=" + point, reference.events, events);
        }
    }
    public void testChunkedDecoding() {
        Utf8Reference reference = new Utf8Reference();
        Random random = new Random(20261213);
        byte[] stream = new byte[262144];
        random.nextBytes(stream);
        int[] decoded = new int[4097];
        for (int offset = 0; offset < stream.length;) {
            int length = Math.min(stream.length - offset, 1 + random.nextInt(4096));
            long result = JNI.decodeUtf8(state, stream, offset, length, decoded);
            assertTrue(result >= 0);
            state = (int) result;
            events.clear();
            reference.events.clear();
            for (int i = 0; i < length; i++) reference.processByte(stream[offset + i]);
            for (int i = 0; i < (int) (result >>> 32); i++) {
                int event = decoded[i];
                if (event == -1) events.add("E65533");
                else {
                    int point = event & 0x1fffff;
                    if ((event & (1 << 21)) != 0) {
                        int type = Character.getType(point);
                        if (type == Character.UNASSIGNED || type == Character.SURROGATE) point = 0xfffd;
                    }
                    events.add("P" + point);
                }
            }
            assertEquals("offset=" + offset, reference.events, events);
            offset += length;
        }
    }
}
