package t.code.pkga;

// Overloads one of which is protected, for t.code.pkgb.PrB's nested classes.
public class PrA {
    public int m(Object o) { return 1; }
    protected int m(String s) { return 2; }
}
