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
    static <T, U extends T> int low(T t, U u) { return 21; }
    static int low(String s, Object o) { return 22; }
    static <T, U extends java.util.List<? extends T>> int lowExt(T t, U u) { return 23; }
    static int lowExt(String s, Object o) { return 24; }
    static <T> int lowArg(T t, java.util.List<? extends T> l) { return 25; }
    static int lowArg(String s, Object o) { return 26; }
    static <T> int same(T a, T b) { return 27; }
    static int same(String s, Object o) { return 28; }
    static <T> int lowArr(T t, T[] a) { return 29; }
    static int lowArr(String s, Object o) { return 30; }
    static <T extends Number & Runnable> int both(T x, T y) { return 31; }
    static int both(String s, Object o) { return 32; }
    static <T extends Number & Runnable> int both1(T x) { return 33; }
    static int both1(String s) { return 34; }
    static <U extends Number & Runnable, T extends U> int chain2(T x) { return 35; }
    static int chain2(String s) { return 36; }
    public static class Sup2 { public <T extends Number & Runnable> int m(T x) { return 37; } }
    public static class Sub2 extends Sup2 {
        @Override public int m(Number x) { return 38; }
        public int m(Runnable r) { return 39; }
    }
    public static class Sub3 extends Sup2 { public int m(String s) { return 40; } }
    public static class SA { public static <X extends Number & Runnable> int sm(X x) { return 41; }
        public static int sm(Runnable r) { return 42; } }
    public static class BA extends SA { }
    public interface IA { static int sm(Number n) { return 43; } }
    public static class CA extends BA implements IA { }
    public interface IP { private int m(Number n) { return 44; } default int k() { return m((Number) null); } }
    public static class BP extends Sup2 { }
    public static class CP extends BP implements IP { public int m(Runnable r) { return 45; } }
    public interface IS { static <X extends Number & Runnable> int sm(X x) { return 46; }
        static int sm(Runnable r) { return 47; } }
    public interface IPk { <T extends Number & Runnable> int m(T t); int m(Runnable r); }
    public abstract static class PkgB extends t.code.pkga.PkgA implements IPk { }
    // A superclass's package-private one from another package is not the receiver's.
    public static int pkg(PkgB b) { return b.m((Number & Runnable) null); }
    public abstract static class PkgC extends t.code.pkga.PkgPub implements IPk { }
    // A public one is: its erasure.
    public static int pkgPub(PkgC c) { return c.m((Number) null); }
    // Package-private in another package: not accessible here, the interface's.
    public static int pkgHidden(t.code.pkga.ChQB q) { return q.m((Number) null); }
    // Protected in another package, here no subclass: not accessible, the interface's.
    public static int protHidden(t.code.pkga.ChPB r) { return r.m((Number) null); }
    // Protected, from a subclass in another package: accessible, its bounds.
    public abstract static class ChPSub extends t.code.pkga.ChP {
        int m(String s) { return 54; }
        int call() { return m((Number & Runnable) null); }
    }
    public static class PrivBox {
        private <T extends Number & Runnable> int pm(T t) { return 52; }
        private int pm(String s) { return 53; }
        // Private, from within its class: its bounds.
        int self() { return pm((Number & Runnable) null); }
    }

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
    // Named elsewhere only as a lower bound (the type itself, `? extends` it, in a
    // bound or a parameter's type): its erasure fits, cast.
    public static int lowered(String s, java.util.ArrayList<Integer> l) {
        return low((Object) null, s) + lowExt((Object) null, l) + lowArg((Object) null, l)
                + same((Object) null, s) + lowArr((Object) null, new String[0]);
    }
    // A type variable of more than one bound: its erasure (the first) does not meet the
    // others; cast to them all.
    public static <N extends Number & Runnable> int bounded2(N n) {
        N n0 = null;
        // Bounded first by one (by way of others): its bounds; an override taking the
        // erasure: the erasure.
        // Not declared by the receiver's class: the nearest declaration's.
        return both(n0, n) + both1(n0) + chain2(n0) + new Sub2().m((Number) null)
                + new Sub3().m(n0)
                // Not a member: an interface's static one, a private one.
                + CA.sm(n0) + new CP().m(n0)
                // The receiver's own: an interface's static one too.
                + IS.sm(n0);
    }
    // An array of one: bare too.
    public int arrays() { return many(null); }
    // A type variable of the method: cast to its erasure.
    public static int method() { return pick(null); }
    // A private class of the same class: nameable here.
    public static int hidden() { return hide(null); }
}
