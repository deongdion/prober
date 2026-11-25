package t.code.pkga;

// Package-private, inherited by a subclass in the package.
public abstract class ChD {
    <T extends Number & Runnable> int m(T t) { return 2; }
    int m(String s) { return 3; }
}
