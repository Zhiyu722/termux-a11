package com.termux.terminal;

import junit.framework.TestCase;
import java.io.File;
import java.nio.charset.StandardCharsets;
import java.nio.file.Files;
import java.nio.file.Path;
import java.util.Comparator;

/** Exercise Android-to-Rust DNS handoff through the actual JNI library. */
public final class RuntimeNetworkIntegrationTest extends TestCase {
    public void testNetworkSnapshotAcrossJniAndUnicodePath() throws Exception {
        Path root = Files.createTempDirectory("zhiyu-网络-😀-");
        try {
            Path resolver = root.resolve("etc/zhiyu/network/resolv.conf");
            assertTrue(RuntimeEnvironment.updateDns(root.toString(), new String[]{"192.0.2.53"}));
            assertFalse("Must not create a partial bootstrap", Files.exists(resolver));
            Files.createDirectory(root.resolve("bin"));
            assertTrue(RuntimeEnvironment.updateDns(root.toString(),
                new String[]{"192.0.2.53", "192.0.2.53", "198.51.100.53"}));
            String content = new String(Files.readAllBytes(resolver), StandardCharsets.UTF_8);
            assertTrue(content.contains("nameserver 192.0.2.53\nnameserver 198.51.100.53\n"));
            assertTrue(RuntimeEnvironment.updateDns(root.toString(), new String[]{"invalid\ninjection"}));
            assertEquals(content, new String(Files.readAllBytes(resolver), StandardCharsets.UTF_8));
            assertTrue(RuntimeEnvironment.updateDns(root.toString(), new String[]{"203.0.113.53"}));
            assertFalse(new String(Files.readAllBytes(resolver), StandardCharsets.UTF_8).contains("192.0.2.53"));
        } finally {
            try (java.util.stream.Stream<Path> files = Files.walk(root)) {
                files.sorted(Comparator.reverseOrder()).map(Path::toFile).forEach(File::delete);
            }
        }
    }
}
