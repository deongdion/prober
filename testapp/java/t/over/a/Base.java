package t.over.a;

/** Base methods with every visibility, used to check override detection across packages. */
public class Base implements Cloneable {
    public Object covariant() {
        return null;
    }

    void packagePrivate() {}

    protected void protectedMethod() {}

    private void privateMethod() {}

    public static void staticMethod() {}

    public Number generic(Number n) {
        return n;
    }

    @Override
    protected Object clone() throws CloneNotSupportedException {
        return super.clone();
    }
}
