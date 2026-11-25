package t.code.pkga;

// A package-private method a subclass in another package does not inherit.
public abstract class ChA {
    <T extends Number & Runnable> int m(T t) { return 1; }
}
