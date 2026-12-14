package com.termux.terminal;

import junit.framework.TestCase;
import java.io.ByteArrayOutputStream;
import java.nio.charset.StandardCharsets;
import java.util.concurrent.FutureTask;
import java.util.concurrent.TimeUnit;
import java.nio.file.Files;
import java.nio.file.Path;

public final class RustPtyTest extends TestCase {
    public void testInputOutputAndClose() throws Exception {
        int[] pid = new int[1];
        String[] args = {"sh", "-c", "read -r line; echo result:$line; exit 42"};
        long handle = JNI.createSubprocess("/bin/sh", "/", args, null, pid, 24, 80, 8, 16);
        byte[] text = "#中文😀\n!".getBytes(StandardCharsets.UTF_8);
        FutureTask<String> task = new FutureTask<>(() -> {
            ByteArrayOutputStream out = new ByteArrayOutputStream();
            byte[] buf = new byte[5];
            int size;
            while ((size = JNI.ptyRead(handle, buf)) > 0) out.write(buf, 0, size);
            return out.toString("UTF-8");
        });
        try {
            new Thread(task).start();
            assertFalse(JNI.ptyWrite(handle, text, -1, 1));
            assertFalse(JNI.ptyWrite(handle, text, 1, text.length));
            assertTrue(JNI.ptyWrite(handle, text, 1, text.length - 2));
            assertTrue(task.get(5, TimeUnit.SECONDS).contains("result:中文😀"));
            assertEquals(42, JNI.waitFor(pid[0]));
        } finally {
            JNI.close(handle);
        }
        assertFalse(JNI.ptyWrite(handle, text, 0, 1));
        assertEquals(-1, JNI.ptyRead(handle, text));
        JNI.close(handle);
    }

    public void testExitDrainsFinalBytesAndRejectsOldHandles() {
        int[] pid = new int[1];
        String[] args = {"sh", "-c", "echo last-output"};
        long old = 0;
        byte[] buf = new byte[128];
        for (int i = 0; i < 2; ++i) {
            long handle = JNI.createSubprocess("/bin/sh", "/", args, null, pid, 24, 80, 8, 16);
            try {
                assertFalse(JNI.ptyWrite(old, buf, 0, 1));
                JNI.close(old);
                assertEquals(0, JNI.waitFor(pid[0]));
                JNI.ptyFinish(handle);
                assertFalse(JNI.ptyWrite(handle, buf, 0, 1));
                ByteArrayOutputStream result = new ByteArrayOutputStream();
                int n;
                while ((n = JNI.ptyRead(handle, buf)) > 0) result.write(buf, 0, n);
                assertEquals("last-output", new String(result.toByteArray(), StandardCharsets.UTF_8).trim());
            } finally {
                JNI.close(handle);
                old = handle;
            }
        }
    }

    public void testUnicodePathsAndArguments() throws Exception {
        Path directory = Files.createTempDirectory("中文😀");
        Path marker = directory.resolve("标记📁");
        try {
            Files.createFile(marker);
            int[] pid = new int[1];
            String[] args = { "sh", "-c",
                "[ -t 0 ] && [ -f \"$1\" ] && [ -f \"$CHECK\" ] && [ \"$(pwd -P)\" = \"$EXPECTED\" ] && exit 42; exit 1",
                "sh", marker.getFileName().toString() };
            String[] env = {"PATH=/bin:/usr/bin", "CHECK=标记📁", "EXPECTED=" + directory.toRealPath()};
            long handle = JNI.createSubprocess("sh", directory.toString(), args, env, pid, 24, 80, 8, 16);
            try {
                assertTrue(pid[0] > 0);
                assertEquals(42, JNI.waitFor(pid[0]));
            } finally {
                JNI.close(handle);
            }
        } finally {
            Files.deleteIfExists(marker);
            Files.deleteIfExists(directory);
        }
    }

    public void testRejectEmbeddedNulBeforeFork() {
        int[] pid = {-1};
        try {
            JNI.createSubprocess("/bin/true\000extra", "/", null, null, pid, 24, 80, 8, 16);
            fail("NUL in command");
        } catch (RuntimeException expected) {
            assertEquals(-1, pid[0]);
        }
    }
}
