package com.termux.terminal;

import java.lang.ref.PhantomReference;
import java.lang.ref.ReferenceQueue;
import java.util.Collections;
import java.util.HashSet;
import java.util.Set;

/** Android API 21 compatible cleanup for native objects owned by a Java session. */
final class NativeResource extends PhantomReference<Object> {
    private static final ReferenceQueue<Object> QUEUE = new ReferenceQueue<>();
    private static final Set<NativeResource> LIVE = Collections.synchronizedSet(new HashSet<>());
    private final Runnable release;

    static {
        Thread reaper = new Thread(() -> {
            while (true) {
                try {
                    ((NativeResource) QUEUE.remove()).close();
                } catch (InterruptedException ignored) {
                    // A later reference must still be released.
                }
            }
        }, "Termux native cleanup");
        reaper.setDaemon(true);
        reaper.start();
    }

    NativeResource(Object owner, Runnable release) {
        super(owner, QUEUE);
        this.release = release;
        LIVE.add(this);
    }

    void close() {
        if (LIVE.remove(this)) release.run();
        clear();
    }
}
