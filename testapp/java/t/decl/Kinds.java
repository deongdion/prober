package t.decl;

import java.io.Serializable;

/** Every kind of type declaration and modifier combination. */
public abstract class Kinds implements Serializable, Comparable<Kinds> {
    private static final long serialVersionUID = 42L;

    public interface Shape {
        double area();

        default String describe() {
            return "shape " + area();
        }

        static Shape unit() {
            return () -> 1.0;
        }

        private int helper() {
            return 7;
        }
    }

    public enum Planet {
        MERCURY(3.303e+23, 2.4397e6) {
            @Override
            String label() {
                return "hot";
            }
        },
        EARTH(5.976e+24, 6.37814e6);

        private final double mass;
        private final double radius;

        Planet(double mass, double radius) {
            this.mass = mass;
            this.radius = radius;
        }

        String label() {
            return name().toLowerCase();
        }

        double gravity() {
            return 6.673e-11 * mass / (radius * radius);
        }
    }

    public @interface Marker {
        String value() default "none";

        int[] numbers() default {1, 2, 3};

        Planet planet() default Planet.EARTH;

        Class<?> type() default Object.class;
    }

    public record Point(int x, int y) {
        public Point {
            if (x < 0) {
                throw new IllegalArgumentException("x");
            }
        }

        public int sum() {
            return x + y;
        }
    }

    protected transient int transientField;
    volatile long volatileField;
    public static int counter;

    protected Kinds() {}

    protected Kinds(int seed) {
        transientField = seed;
    }

    public abstract void run();

    public final synchronized void locked() {
        counter++;
    }

    public native int nativeMethod(long a, double b);

    public static double scaled(double a) {
        return a * 2.5;
    }

    public static int varargs(String fmt, Object... args) {
        return args.length + fmt.length();
    }

    @Override
    public int compareTo(Kinds o) {
        return Integer.compare(transientField, o.transientField);
    }
}
