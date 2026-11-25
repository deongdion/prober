package t.code.pkga;

// Nearest declarations as members of the receiver (and accessible to the caller).
public class ChUse {
    // Not inherited past a class of another package: the interface's, its erasure.
    public static int notInherited(ChB b) { return b.m((Number) null); }
    // Inherited within the package: its bounds.
    public static int inherited(ChE e) { return e.m((Number & Runnable) null); }
}
