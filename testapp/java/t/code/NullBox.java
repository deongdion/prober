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
    static <T> int infer(T t, java.util.List<T> l) { return 13; }
    static int infer(String s, java.util.Set<String> l) { return 14; }
    static <T> int fade(T t, java.util.function.Consumer<? super T> c, String s) { return 15; }
    static int fade(Integer i, Runnable r, String s) { return 16; }
    static <T> int mix(String s, T t, java.util.List<T> l) { return 17; }
    static int mix(String s, Integer i, java.util.Set<String> l) { return 18; }
    static <T, U extends java.util.List<T>> int bnd(T t, U u) { return 19; }
    static int bnd(int i, java.util.ArrayList<String> l) { return 20; }

    // A type variable of the class: the bare `null` (its erasure would not fit).
    public int self() { return put(null); }
    public static int other(NullBox<String> b) { return b.put(null); }
    // A type variable of the method bounded by one of the class (directly or by way of
    // another): bare too.
    public static int bounded(NullBox<String> b) { return b.bound(null) + b.chain(null); }
    // A type variable of the method another parameter names too (inferred from it):
    // bare.
    public static int inferred(java.util.List<String> l) { return infer(null, l); }
    // Where the method called takes no type variable: cast, whatever another of its
    // name takes.
    public static int faded(Integer i) { return fade(i, (Runnable) null, "a"); }
    // Of one method, a parameter taking none cast, one taking one bare.
    public static int mixed(java.util.List<String> l) { return mix(null, null, l); }
    // Named by the bound of another parameter's type variable: inferred, bare.
    public static int bounded(java.util.ArrayList<String> l) { return bnd(null, l); }
    // An array of one: bare too.
    public int arrays() { return many(null); }
    // A type variable of the method: cast to its erasure.
    public static int method() { return pick(null); }
    // A private class of the same class: nameable here.
    public static int hidden() { return hide(null); }
}
