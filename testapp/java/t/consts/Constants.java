package t.consts;

/** Constant values of every type, edge values and escapes. */
public class Constants {
    public static final boolean BOOL_T = true;
    public static final boolean BOOL_F = false;
    public static final byte BYTE_MIN = Byte.MIN_VALUE;
    public static final byte BYTE_MAX = Byte.MAX_VALUE;
    public static final short SHORT_MIN = Short.MIN_VALUE;
    public static final char CHAR_ZERO = '\0';
    public static final char CHAR_QUOTE = '\'';
    public static final char CHAR_BACKSLASH = '\\';
    public static final char CHAR_UNICODE = '￿';
    public static final char CHAR_HANGUL = '한';
    public static final int INT_MIN = Integer.MIN_VALUE;
    public static final int INT_MAX = Integer.MAX_VALUE;
    public static final int INT_NEG = -1;
    public static final long LONG_MIN = Long.MIN_VALUE;
    public static final long LONG_MAX = Long.MAX_VALUE;
    public static final long LONG_SMALL = 5L;
    public static final float FLOAT_NAN = Float.NaN;
    public static final float FLOAT_INF = Float.POSITIVE_INFINITY;
    public static final float FLOAT_NEG_INF = Float.NEGATIVE_INFINITY;
    public static final float FLOAT_MIN = Float.MIN_VALUE;
    public static final float FLOAT_MAX = Float.MAX_VALUE;
    public static final float FLOAT_NEG_ZERO = -0.0f;
    public static final double DOUBLE_NAN = Double.NaN;
    public static final double DOUBLE_MIN = Double.MIN_VALUE;
    public static final double DOUBLE_MAX = Double.MAX_VALUE;
    public static final double DOUBLE_PI = Math.PI;
    public static final double DOUBLE_NEG_ZERO = -0.0;
    public static final String STR_EMPTY = "";
    public static final String STR_ESCAPES = "tab\there\nnew\rret\"quote\\back\u0000nul\u0007bell";
    public static final String STR_UNICODE = "한글 日本語 émoji 😀 😀";
    public static final String STR_LONE_SURROGATE = "\uD800x";
    public static final String STR_NULL = null;

    public static final int[] ARRAY = {1, 2, 3, 0x7fffffff, -0x80000000};
    public static final long[] LONG_ARRAY = {1L, -1L, Long.MAX_VALUE};
    public static final double[] DOUBLE_ARRAY = {0.5, -1.25, Double.NaN};
    public static final char[] CHAR_ARRAY = {'a', 'b', '\n'};
    public static final Object NON_CONSTANT = new Object();
    public static int notFinal = 3;
}
