package t.code;

import java.lang.invoke.MethodHandle;
import java.lang.invoke.MethodHandles;
import java.lang.invoke.MethodType;
import java.lang.invoke.VarHandle;

/** Signature-polymorphic calls: kept as invoke-polymorphic by d8 at min-api 28 and above. */
public class Handles {
    private int counter;

    public static int exact(int a) throws Throwable {
        MethodHandle h = MethodHandles.lookup()
                .findStatic(Integer.class, "rotateLeft", MethodType.methodType(int.class, int.class, int.class));
        return (int) h.invokeExact(a, 3);
    }

    public static Object loose(Object o) throws Throwable {
        MethodHandle h = MethodHandles.lookup().findVirtual(Object.class, "toString", MethodType.methodType(String.class));
        return h.invoke(o);
    }

    public int varHandle() throws ReflectiveOperationException {
        VarHandle v = MethodHandles.lookup().findVarHandle(Handles.class, "counter", int.class);
        v.set(this, 5);
        return (int) v.getAndAdd(this, 2);
    }
}
