package t.code.pkga;

// A package-private method a caller in another package cannot access.
public abstract class ChQ {
    abstract <T extends Number & Runnable> int m(T t);
}
