package com.termux.app;

import junit.framework.TestCase;

import java.io.ByteArrayOutputStream;
import java.nio.ByteBuffer;
import java.util.Arrays;

public final class BootstrapArchiveInputStreamTest extends TestCase {

    public void testStreamsDirectBufferWithoutChangingItsPosition() throws Exception {
        ByteBuffer archive = ByteBuffer.allocateDirect(6);
        archive.put(new byte[]{10, 11, 12, 13, 14, 15});
        archive.position(1);
        archive.limit(5);
        TermuxInstaller.BootstrapArchiveInputStream input =
            new TermuxInstaller.BootstrapArchiveInputStream(archive.slice().asReadOnlyBuffer());

        assertEquals(11, input.read());
        byte[] destination = new byte[5];
        assertEquals(3, input.read(destination, 1, 4));
        assertTrue(Arrays.equals(new byte[]{0, 12, 13, 14, 0}, destination));
        assertEquals(-1, input.read(destination, 0, destination.length));
        assertEquals(0, input.read(destination, 0, 0));
    }

    public void testSkipAndAvailable() throws Exception {
        ByteBuffer archive = ByteBuffer.allocateDirect(4);
        archive.put(new byte[]{1, 2, 3, 4}).flip();
        TermuxInstaller.BootstrapArchiveInputStream input =
            new TermuxInstaller.BootstrapArchiveInputStream(archive);

        assertEquals(4, input.available());
        assertEquals(2L, input.skip(2));
        assertEquals(2, input.available());
        assertEquals(3, input.read());
        assertEquals(4, input.read());
        assertEquals(0L, input.skip(10));
        assertEquals(0, input.available());
    }

    public void testReadArgumentValidation() throws Exception {
        ByteBuffer archive = ByteBuffer.allocateDirect(0);
        TermuxInstaller.BootstrapArchiveInputStream input =
            new TermuxInstaller.BootstrapArchiveInputStream(archive);
        try {
            input.read(null, 0, 1);
            fail("null destination");
        } catch (NullPointerException expected) {
            // expected
        }
        try {
            input.read(new byte[2], 2, 1);
            fail("out of range");
        } catch (IndexOutOfBoundsException expected) {
            // expected
        }
    }
}
