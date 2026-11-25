package t.code;

// Arguments whose types fit more than one overload: cast (as few as needed) to the types of
// the one called.
public class ArgOver {
    public interface F1 { }
    public interface F2 { }
    public static class Both implements F1, F2 { }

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
}
