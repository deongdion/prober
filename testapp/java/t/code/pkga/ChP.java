package t.code.pkga;

// A protected method a caller in another package that is not a subclass cannot access.
public abstract class ChP {
    protected abstract <T extends Number & Runnable> int m(T t);
}
