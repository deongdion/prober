package t.ann;

import java.io.IOException;
import java.lang.annotation.ElementType;
import java.lang.annotation.Retention;
import java.lang.annotation.RetentionPolicy;
import java.lang.annotation.Target;

/** Annotations at every location, every element value kind, and throws clauses. */
@Annotations.Runtime(
        text = "class \"quoted\"",
        number = -5,
        flag = true,
        letter = 'x',
        big = Long.MIN_VALUE,
        ratio = 0.25,
        kind = ElementType.TYPE,
        type = String[].class,
        nested = @Annotations.Simple("inner"),
        list = {"a", "b"})
@Annotations.Build
@Deprecated
public class Annotations {
    @Retention(RetentionPolicy.RUNTIME)
    @Target({ElementType.TYPE, ElementType.METHOD, ElementType.FIELD, ElementType.PARAMETER})
    public @interface Runtime {
        String text();

        int number();

        boolean flag();

        char letter();

        long big();

        double ratio();

        ElementType kind();

        Class<?> type();

        Simple nested();

        String[] list();
    }

    @Retention(RetentionPolicy.CLASS)
    public @interface Build {}

    @Retention(RetentionPolicy.RUNTIME)
    public @interface Simple {
        String value();
    }

    @Simple("field")
    @Deprecated
    public int annotatedField;

    @Simple("method")
    public void annotatedMethod(@Simple("p0") int a, int b, @Simple("p2") @Deprecated String c) {}

    public void throwsMany() throws IOException, InterruptedException, IllegalStateException {}

    public <E extends Exception> void throwsGeneric() throws E {}
}
