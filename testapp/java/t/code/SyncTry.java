package t.code;

import java.io.IOException;
import java.io.InputStream;

/** Locks taken in a try: its catches around the synchronized block. */
public class SyncTry {
    private final Object lock = new Object();
    private final Object inner = new Object();
    private int n;

    /** The lock taken last in a try of a checked catch, the rest after it. */
    public boolean read(InputStream in) {
        try {
            Object l = this.lock;
            synchronized (l) {
                n = n + in.read();
            }
            return in.read() > 0;
        } catch (IOException e) {
            return false;
        }
    }

    /** Within a try of any exception. */
    public int any(InputStream in) {
        try {
            synchronized (this.lock) {
                n = in.read();
            }
            return n;
        } catch (Throwable t) {
            return -1;
        }
    }

    /** Nested. */
    public void nested() {
        synchronized (this.lock) {
            synchronized (this.inner) {
                n = n + 1;
                tick();
            }
        }
    }

    static void tick() {
    }
}
