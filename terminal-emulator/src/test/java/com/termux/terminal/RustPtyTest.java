package com.termux.terminal;

import junit.framework.TestCase;
import java.nio.file.Files;
import java.nio.file.Path;

public final class RustPtyTest extends TestCase {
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
            int fd = JNI.createSubprocess("sh", directory.toString(), args, env, pid, 24, 80, 8, 16);
            try {
                assertTrue(pid[0] > 0);
                assertEquals(42, JNI.waitFor(pid[0]));
            } finally {
                JNI.close(fd);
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
