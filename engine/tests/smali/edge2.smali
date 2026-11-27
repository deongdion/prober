.class public final Le/Edge;
.super Ljava/lang/Object;
.source "Edge.java"

# interfaces
.implements Ljava/lang/Runnable;
.implements Ljava/io/Serializable;


# annotations
.annotation runtime Le/Ann;
    arr = {
        0x1t,
        -0x80t,
        0x7fffs,
        -0x1,
        0x7fffffffffffffffL,
        -0x8000000000000000L
    }
    c = '\u0000'
    c2 = '\t'
    c3 = '\''
    c4 = '\u00e9'
    d = {
        NaN,
        -0.0,
        4.9E-324,
        0.001,
        1.0E7,
        1.7976931348623157E308,
        0.1,
        123456.789
    }
    e = .enum Le/Kind;->A:Le/Kind;
    empty = {}
    f = {
        NaNf,
        -0.0f,
        1.0E-5f,
        1.0E7f,
        3.4028235E38f,
        1.4E-45f,
        0.001f,
        9999999.0f
    }
    fl = Le/Edge;->x:I
    m = Le/Edge;->run()V
    s = "a\"b\\c\'\n\r\t\u0001\u00e9\ud83d\ude00"
    sub = .subannotation Le/Sub;
        n = null
        v = true
    .end subannotation
    t = [[Ljava/lang/String;
.end annotation


# static fields
# The value of this static final field might be set in the static constructor
.field public static final A:I = 0x5

.field public static final B:I

# The value of this static final field might be set in the static constructor
.field public static final C:Ljava/lang/String; = "c"

.field public static final D:Z = false

.field private static final E:J = 0x100000000L

.field public static F:F = 1.5f


# instance fields
.field public `a b`:I

.field x:I
    .annotation runtime Le/Ann;
    .end annotation
.end field

# duplicate field ignored
# .field volatile transient synthetic enum x:I
#     .annotation runtime Le/Ann;
#     .end annotation
# .end field


# direct methods
.method static constructor <clinit>()V
    .registers 2

    const/4 v0, 0x5

    sput v0, Le/Edge;->A:I

    const/4 v0, 0x0

    sput v0, Le/Edge;->B:I

    const-string v1, "c"

    sput-object v1, Le/Edge;->C:Ljava/lang/String;

    return-void
.end method

.method public constructor <init>()V
    .registers 1

    invoke-direct {p0}, Ljava/lang/Object;-><init>()V

    return-void
.end method

.method public static arr()V
    .registers 2

    const/4 v0, 0x2

    new-array v0, v0, [B

    fill-array-data v0, :array_1b

    new-array v0, v0, [S

    fill-array-data v0, :array_22

    new-array v0, v0, [J

    fill-array-data v0, :array_28

    new-array v0, v0, [F

    fill-array-data v0, :array_34

    new-array v0, v0, [D

    fill-array-data v0, :array_3c

    return-void

    :array_1b
    nop

    .array-data 1
        0x1t
        -0x1t
    .end array-data

    nop

    :array_22
    .array-data 2
        0x7fffs
        -0x8000s
    .end array-data

    :array_28
    .array-data 8
        0x7fffffffffffffffL
        0x3ff0000000000000L    # 1.0
    .end array-data

    :array_34
    .array-data 4
        0x3f800000    # 1.0f
        0x7f010001
    .end array-data

    :array_3c
    .array-data 8
        0x0
        -0x1
    .end array-data
.end method

.method public static `sp ace`(IJLjava/lang/String;D)J
    .registers 12
    .param p0, "i"    # I
    .param p1, "l"    # J
    .param p4, "d"    # D

    .prologue
    .line 10
    const/high16 v0, 0x40400000    # 3.0f

    .local v0, "f":F
    const v1, 0x7fc00000    # Float.NaN

    const v1, 0x7f7fffff    # Float.MAX_VALUE

    const v1, 0x40490fdb    # (float)Math.PI

    const v1, 0x7f010001

    const-wide/high16 v2, 0x4000000000000000L    # 2.0

    .local v2, "w":J, "Ljava/util/List<TT;>;"
    const-wide v2, 0x400921fb54442d18L    # Math.PI

    const-wide/16 v2, -0x1

    const-wide/32 v2, 0x7fffffff

    const-wide v2, 0x7ff0000000000000L    # Double.POSITIVE_INFINITY

    .prologue
    .source "Other.java"
    .source
    .line 11
    .line 4294967295
    .end local v0    # "f":F
    .end local p0    # "i":I
    .restart local v0    # "f":F
    .restart local p0    # "i":I
    .local v5
    .local p0, null:Ljava/lang/String;, "sig"
    const/4 v0, -0x8

    const/16 v0, -0x8000

    add-int/lit8 v0, v0, -0x80

    add-int/lit16 v0, v0, 0x7fff

    invoke-static/range {p0 .. p4}, Le/Edge;->`sp ace`(IJLjava/lang/String;D)J

    invoke-static/range {v0 .. v5}, Le/Edge;->q(IIIIII)V

    invoke-static/range {}, Le/Edge;->r()V

    invoke-static {}, Le/Edge;->r()V

    invoke-static {v0, v1, v2, v3, v4}, Le/Edge;->q5(IIIII)V

    move-wide/from16 v0, p1

    move-object/16 v0, v1

    return-wide v0
.end method

.method public static sw(I)I
    .registers 3

    packed-switch p0, :pswitch_data_16

    packed-switch p0, :pswitch_data_40

    sparse-switch p0, :sswitch_data_1e

    sparse-switch p0, :sswitch_data_48

    const p0, 0x2e

    #unknown opcode: 0x3e
    nop

    const/4 v0, 0x0

    return v0

    :pswitch_12
    :sswitch_12
    const/4 v0, 0x1

    return v0

    :pswitch_14
    :sswitch_14
    const/4 v0, 0x2

    :pswitch_15
    :sswitch_15
    return v0

    :pswitch_data_16
    .packed-switch -0x2
        :pswitch_12
        :pswitch_14
    .end packed-switch

    :pswitch_17
    :sswitch_17
    :sswitch_data_1e
    .sparse-switch
        -0x80000000 -> :sswitch_14
        0x7fffffff -> :sswitch_12
    .end sparse-switch

    # .packed-switch -0x2
    #     +15
    #     +17
    # .end packed-switch

    # .sparse-switch
    #     -0x80000000 -> +11
    #     0x7fffffff -> +9
    # .end sparse-switch

    # .packed-switch 0x0
    #     +6
    # .end packed-switch

    :pswitch_data_40
    .packed-switch -0x2
        :pswitch_15
        :pswitch_17
    .end packed-switch

    :sswitch_data_48
    .sparse-switch
        -0x80000000 -> :sswitch_17
        0x7fffffff -> :sswitch_15
    .end sparse-switch
.end method


# virtual methods
.method public bridge varargs native abstract m(I[Ljava/lang/String;)V
    .param p1    # I
        .annotation build Le/P;
        .end annotation
    .end param
.end method

.method public run()V
    .registers 4

    :try_start_0
    invoke-static {}, Le/Edge;->r()V
    :try_end_3
    .catch Ljava/lang/RuntimeException; {:try_start_0 .. :try_end_3} :catch_4
    .catch Ljava/lang/Exception; {:try_start_0 .. :try_end_3} :catch_5
    .catchall {:try_start_0 .. :try_end_3} :catchall_5

    goto :goto_5

    :catch_4
    move-exception v0

    :catch_5
    :catchall_5
    :cond_5
    :goto_5
    if-eqz v0, :cond_5

    if-ne v0, v1, :cond_9

    :cond_9
    goto/16 :goto_5

    goto/32 :goto_5

    const-class v0, Le/Edge;

    check-cast v0, [Le/Edge;

    instance-of v0, v1, Le/Edge;

    iget v0, p0, Le/Edge;->x:I

    filled-new-array {v0, v1}, [I

    const-string/jumbo v0, "jumbo"

    return-void
.end method
