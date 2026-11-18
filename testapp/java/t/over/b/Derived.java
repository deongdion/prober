package t.over.b;

import java.util.function.Supplier;
import t.over.a.Base;

/** Other package: covariant returns (bridges); no override of package-private, static or private. */
public class Derived extends Base implements Supplier<String>, Comparable<Derived> {
    @Override
    public String covariant() {
        return "s";
    }

    void packagePrivate() {}

    @Override
    protected void protectedMethod() {}

    private void privateMethod() {}

    public static void staticMethod() {}

    @Override
    public Integer generic(Number n) {
        return 1;
    }

    @Override
    public String get() {
        return "";
    }

    @Override
    public int compareTo(Derived o) {
        return 0;
    }

    @Override
    public String toString() {
        return "Derived";
    }

    @Override
    public boolean equals(Object o) {
        return o == this;
    }

    @Override
    public int hashCode() {
        return 1;
    }

    @Override
    protected Derived clone() {
        return this;
    }
}
