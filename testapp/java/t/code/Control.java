package t.code;

import java.util.List;

/** Control flow and instruction variety for body listings and later structuring. */
public class Control {
    enum Color {
        RED,
        GREEN,
        BLUE
    }

    public static int packedSwitch(int v) {
        switch (v) {
            case 0:
                return 10;
            case 1:
                return 11;
            case 2:
                return 12;
            case 3:
                return 13;
            default:
                return -1;
        }
    }

    public static int sparseSwitch(int v) {
        switch (v) {
            case -1000:
                return 1;
            case 7:
                return 2;
            case 100000:
                return 3;
            default:
                return 0;
        }
    }

    public static int stringSwitch(String s) {
        switch (s) {
            case "alpha":
                return 1;
            case "beta":
                return 2;
            case "Aa":
            case "BB":
                return 3;
            default:
                return 0;
        }
    }

    public static int enumSwitch(Color c) {
        switch (c) {
            case RED:
                return 1;
            case BLUE:
                return 3;
            default:
                return 0;
        }
    }

    public static long loops(int[] values) {
        long sum = 0;
        for (int i = 0; i < values.length; i++) {
            if (values[i] < 0) {
                continue;
            }
            if (values[i] > 1000) {
                break;
            }
            sum += values[i];
        }
        int j = 0;
        while (j < 3) {
            j++;
        }
        do {
            j--;
        } while (j > 0);
        outer:
        for (int a = 0; a < 3; a++) {
            for (int b = 0; b < 3; b++) {
                if (a * b == 2) {
                    break outer;
                }
            }
        }
        return sum + j;
    }

    public static String tryCatch(List<String> items) {
        StringBuilder sb = new StringBuilder();
        try {
            sb.append(items.get(0));
            try {
                Integer.parseInt(items.get(1));
            } catch (NumberFormatException | IndexOutOfBoundsException e) {
                sb.append("bad");
            }
        } catch (RuntimeException e) {
            sb.append(e.getMessage());
        } finally {
            sb.append("done");
        }
        return sb.toString();
    }

    public synchronized int sync(Object lock) {
        synchronized (lock) {
            return lock.hashCode();
        }
    }

    public static double arithmetic(int a, long b, float c, double d) {
        int i = a << 3 >>> 1 ^ ~a;
        long l = b * 31 % 7 | (b >> 2);
        float f = c / 3f - (float) a;
        double x = d * l + f - i;
        return x > 0 ? x : -x;
    }

    public static int[] arrays() {
        int[] a = {5, 4, 3, 2, 1, 0, -1, 100000};
        int[][] grid = new int[3][4];
        grid[1][2] = a.length;
        return a;
    }

    public static String patterns(Object o) {
        if (o instanceof String s && !s.isEmpty()) {
            return s;
        }
        return String.valueOf(o) + ":" + o.hashCode();
    }
}
