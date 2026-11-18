package t.code;

import java.util.List;
import java.util.function.BiFunction;
import java.util.function.IntUnaryOperator;
import java.util.stream.Collectors;

/** Lambdas, captures and method references. */
public class Lambdas {
    private final int base;

    public Lambdas(int base) {
        this.base = base;
    }

    public List<String> stream(List<Integer> in, String prefix) {
        return in.stream().filter(i -> i > base).map(i -> prefix + i).collect(Collectors.toList());
    }

    public IntUnaryOperator adder() {
        return x -> x + base;
    }

    public BiFunction<String, Integer, Character> charAt() {
        return String::charAt;
    }

    public Runnable nested() {
        return () -> {
            Runnable r = () -> System.out.println(base);
            r.run();
        };
    }
}
