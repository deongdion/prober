package t.nest;

import java.util.Comparator;
import java.util.function.Supplier;

/** Static nested, inner, anonymous, local and lambda classes, nested several levels deep. */
public class Nesting {
    private int value = 1;

    public static class StaticNested {
        public static class Deeper {
            public static class Deepest {
                int depth() {
                    return 3;
                }
            }
        }
    }

    public class Inner {
        public class InnerInner {
            int read() {
                return value + 1;
            }
        }

        int read() {
            return value;
        }
    }

    private static class PrivateNested {}

    protected static final class ProtectedNested {}

    interface NestedInterface {
        void call();
    }

    enum NestedEnum {
        A,
        B
    }

    public Runnable anonymous() {
        return new Runnable() {
            @Override
            public void run() {
                value++;
            }
        };
    }

    public Comparator<String> anonymousGeneric() {
        return new Comparator<String>() {
            @Override
            public int compare(String a, String b) {
                return a.length() - b.length();
            }
        };
    }

    public int localClasses() {
        class Local {
            int twice(int v) {
                return v * 2;
            }
        }
        return new Local().twice(value);
    }

    public int localClassesAgain() {
        class Local {
            int thrice(int v) {
                return v * 3;
            }
        }
        return new Local().thrice(value);
    }

    public Supplier<Integer> lambda(int add) {
        return () -> value + add;
    }

    public Supplier<String> methodRef() {
        return this::toString;
    }

    public Object anonymousInAnonymous() {
        return new Object() {
            Object inner() {
                return new Object() {
                    @Override
                    public String toString() {
                        return "deep";
                    }
                };
            }
        }.inner();
    }
}
