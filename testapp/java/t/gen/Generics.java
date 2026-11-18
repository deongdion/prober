package t.gen;

import java.io.Serializable;
import java.util.ArrayList;
import java.util.Collection;
import java.util.List;
import java.util.Map;
import java.util.function.Function;

/** Generic declarations: bounds, wildcards, generic methods, generic inner classes, arrays. */
public class Generics<K extends Comparable<K>, V extends Number & Serializable> extends ArrayList<Map<K, List<V>>>
        implements Function<K, V> {
    public Map<? extends K, ? super V> wildcard;
    public List<?> unbounded;
    public List<String>[] genericArray;
    public V[] typeVarArray;
    public Map<String, Map<K, List<? extends V>>> nested;
    public int[][] primitiveMatrix;

    public class Node<T extends V> {
        public T item;
        public Node<T> next;
    }

    public static class Pair<A, B> {
        public final A first;
        public final B second;

        public Pair(A first, B second) {
            this.first = first;
            this.second = second;
        }
    }

    public static <T extends Comparable<? super T>> T max(Collection<? extends T> items) {
        T best = null;
        for (T t : items) {
            if (best == null || t.compareTo(best) > 0) {
                best = t;
            }
        }
        return best;
    }

    public <R, E extends Exception> R map(Function<? super V, ? extends R> f, V v) throws E {
        return f.apply(v);
    }

    public Generics<K, V>.Node<V> newNode() {
        return new Node<>();
    }

    @Override
    public V apply(K k) {
        return null;
    }

    public static <T> T[] same(T[] in) {
        return in;
    }

    public static <T extends Object & Comparable<? super T>> void objectBound(List<? super T> sink) {}
}
