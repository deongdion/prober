package t.code;

// Arguments whose types fit more than one overload: cast (as few as needed) to the types of
// the one called.
public class ArgOver {
    public interface F1 { }
    public interface F2 { }
    public static class Both implements F1, F2 { }
    // An overload of a subtype the receiver's variable has.
    public static class Base { public int m(Object o) { return 20; } }
    public static class Sub extends Base { public int m(String s) { return 21; } }
    // `super.m`: of the superclass's members, not the class's own overload.
    public static class SupSub extends Base {
        public int m(String s) { return 26; }
        public int up(String s) { return super.m(s); }
    }
    // Ones the receiver does not have as members: a superclass's private one, an
    // interface's static one.
    public static class PBase {
        private int q(String s) { return 22; }
        public int q(Object o) { return 23 + q("x"); }
    }
    public static class PSub extends PBase { }
    public interface IS { static int si(String s) { return 24; } }
    public static class Impl implements IS { public int si(Object o) { return 25; } }

    static int take(F1 f) { return 1; }
    static int take(F2 f) { return 2; }
    static int one(F1 f) { return 3; }
    static int one(String s) { return 4; }
    static int pair(F1 a, Object b) { return 5; }
    static int pair(F2 a, Object b) { return 6; }
    static int pair(F1 a, String b) { return 7; }
    static int wide(long x) { return 8; }
    static int wide(Object x) { return 9; }
    static int two(F1 a, F1 b) { return 14; }
    static int two(F1 a, F2 b) { return 15; }
    static int nul(F1 a, String b) { return 16; }
    static int nul(F2 a, Integer b) { return 17; }
    static int spec(Object o) { return 10; }
    static int spec(F1 f) { return 11; }
    static <T> int arr(T x) { return 12; }
    static <T> int arr(T[] x) { return 13; }

    public static int run(Both b, String s, int i, F1 f) {
        int t = take((F1) b);
        int o = one(b);
        int p = pair((F2) b, s);
        int w = wide(i);
        int sp = spec(b);
        int tw = two(f, (F1) b);
        int ar = arr(new Both[] {b});
        return t + o + p + w + sp + ar + tw;
    }

    public static int run2(Both b, String s) {
        Sub sub = new Sub();
        int bs = ((Base) sub).m(s);
        int pq = new PSub().q(s);
        int is = new Impl().si(s);
        int nu = nul(b, (String) null);
        return bs + pq + is + nu;
    }
}
