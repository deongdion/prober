package t.code;

// `null` passed to overloaded methods (restructure mode): cast to the parameter type of
// the method called, except where Java could not take that cast.
public class NullBox<E> {
    private static class Hidden {}

    public int put(E e) { return 1; }
    public int put(int n) { return 2; }
    public int many(E[] es) { return 7; }
    public int many(int n) { return 8; }
    public static <T> int pick(T t) { return 3; }
    public static int pick(int n) { return 4; }
    static int hide(Hidden h) { return 5; }
    static int hide(int n) { return 6; }

    // A type variable of the class: the bare `null` (its erasure would not fit).
    public int self() { return put(null); }
    public static int other(NullBox<String> b) { return b.put(null); }
    // An array of one: bare too.
    public int arrays() { return many(null); }
    // A type variable of the method: cast to its erasure.
    public static int method() { return pick(null); }
    // A private class of the same class: nameable here.
    public static int hidden() { return hide(null); }
}
