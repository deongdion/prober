package t.code;

// `null` passed to overloaded methods (restructure mode): cast to the parameter type of
// the method called, except where Java could not take that cast.
public class NullBox<E> {
    private static class Hidden {}

    public NullBox() {}
    public NullBox(String s, int n) {}
    public NullBox(Integer i, int n) {}
    // The cast `null` a constructor passes on: no statement (the compiler's cast left
    // alone) before the call.
    public NullBox(long x) { this((String) null, 1); }

    public int put(E e) { return 1; }
    public int put(int n) { return 2; }
    public int many(E[] es) { return 7; }
    public int many(int n) { return 8; }
    public static <T> int pick(T t) { return 3; }
    public static int pick(int n) { return 4; }
    static int hide(Hidden h) { return 5; }
    static int hide(int n) { return 6; }
    public <T extends E> int bound(T t) { return 9; }
    public int bound(int n) { return 10; }
    public <T extends E, U extends T> int chain(U u) { return 11; }
    public int chain(int n) { return 12; }

    // A type variable of the class: the bare `null` (its erasure would not fit).
    public int self() { return put(null); }
    public static int other(NullBox<String> b) { return b.put(null); }
    // A type variable of the method bounded by one of the class (directly or by way of
    // another): bare too.
    public static int bounded(NullBox<String> b) { return b.bound(null) + b.chain(null); }
    // An array of one: bare too.
    public int arrays() { return many(null); }
    // A type variable of the method: cast to its erasure.
    public static int method() { return pick(null); }
    // A private class of the same class: nameable here.
    public static int hidden() { return hide(null); }
}
