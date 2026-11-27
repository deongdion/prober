.class public final Le/Edge;
.super Ljava/lang/Object;
.source "Edge.java"

.implements Ljava/lang/Runnable;
.implements Ljava/io/Serializable;

.annotation runtime Le/Ann;
    c = '\u0000'
    c2 = '\t'
    c3 = '\''
    c4 = '\u00e9'
    s = "a\"b\\c\'\n\r\t\u0001\u00e9\ud83d\ude00"
    arr = {
        0x1t,
        -0x80t,
        0x7fffs,
        -0x1,
        0x7fffffffffffffffL,
        -0x8000000000000000L
    }
    empty = {}
    f = { NaNf, -0.0f, 1.0E-5f, 1.0E7f, 3.4028235E38f, 1.4E-45f, 0.001f, 9999999.0f }
    d = { NaN, -0.0, 4.9E-324, 1.0E-3, 1.0E7, 1.7976931348623157E308, 0.1, 123456.789 }
    e = .enum Le/Kind;->A:Le/Kind;
    t = [[Ljava/lang/String;
    m = Le/Edge;->run()V
    fl = Le/Edge;->x:I
    sub = .subannotation Le/Sub;
        v = true
        n = null
    .end subannotation
.end annotation

.field public static final A:I = 0x5
.field public static final B:I = 0x0
.field public static final C:Ljava/lang/String; = "c"
.field public static final D:Z = false
.field private static final E:J = 0x100000000L
.field public static F:F = 1.5f
.field public `a b`:I
.field x:I
    .annotation runtime Le/Ann;
    .end annotation
.end field
.field volatile transient synthetic enum y:Ljava/lang/Object;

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

.method public abstract native varargs bridge m(I[Ljava/lang/String;)V
    .param p1    # I
        .annotation build Le/P;
        .end annotation
    .end param
.end method

.method public static `sp ace`(IJLjava/lang/String;D)J
    .registers 12
    .param p0, "i"    # I
    .param p1, "l"    # J
    .param p4, "d"    # D
    .prologue
    .line 10
    const/high16 v0, 0x40400000
    .local v0, "f":F
    const v1, 0x7fc00000
    const v1, 0x7f7fffff
    const v1, 0x40490fdb
    const v1, 0x7f010001
    const-wide/high16 v2, 0x4000000000000000L
    .local v2, "w":J, "Ljava/util/List<TT;>;"
    const-wide v2, 0x400921fb54442d18L
    const-wide/16 v2, -0x1
    const-wide/32 v2, 0x7fffffff
    const-wide v2, 0x7ff0000000000000L
    .line 11
    .end local v0    # "f":F
    .end local p0
    .restart local v0
    .restart local p0
    .local v5, null:V
    .local v6, null:Ljava/lang/String;, "sig"
    .epilogue
    .source "Other.java"
    .source
    .line -1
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
    packed-switch p0, :pswitch_data_0
    packed-switch p0, :pswitch_data_1
    sparse-switch p0, :sswitch_data_0
    sparse-switch p0, :sswitch_data_1
    packed-switch p0, :pswitch_data_2
    const/4 v1, 0x3
    const/4 v0, 0x0
    return v0
    :pswitch_a
    const/4 v0, 0x1
    return v0
    :pswitch_b
    :sswitch_a
    const/4 v0, 0x2
    return v0
    :pswitch_data_0
    .packed-switch -0x2
        :pswitch_a
        :pswitch_b
    .end packed-switch
    :sswitch_data_0
    .sparse-switch
        -0x80000000 -> :sswitch_a
        0x7fffffff -> :pswitch_a
    .end sparse-switch
    :pswitch_data_1
    .packed-switch -0x2
        :pswitch_a
        :pswitch_b
    .end packed-switch
    :sswitch_data_1
    .sparse-switch
        -0x80000000 -> :sswitch_a
        0x7fffffff -> :pswitch_a
    .end sparse-switch
    :pswitch_data_2
    .packed-switch 0x0
        :pswitch_a
    .end packed-switch
.end method

.method public static arr()V
    .registers 2
    const/4 v0, 0x2
    new-array v0, v0, [B
    fill-array-data v0, :array_0
    new-array v0, v0, [S
    fill-array-data v0, :array_1
    new-array v0, v0, [J
    fill-array-data v0, :array_2
    new-array v0, v0, [F
    fill-array-data v0, :array_3
    new-array v0, v0, [D
    fill-array-data v0, :array_4
    return-void
    :array_0
    .array-data 1
        0x1t
        -0x1t
    .end array-data
    :array_1
    .array-data 2
        0x7fffs
        -0x8000s
    .end array-data
    :array_2
    .array-data 8
        0x7fffffffffffffffL
        0x3ff0000000000000L
    .end array-data
    :array_3
    .array-data 4
        0x3f800000
        0x7f010001
    .end array-data
    :array_4
    .array-data 8
        0x0
        -0x1
    .end array-data
.end method

.method public run()V
    .registers 4
    :try_start_0
    invoke-static {}, Le/Edge;->r()V
    :try_end_0
    .catch Ljava/lang/RuntimeException; {:try_start_0 .. :try_end_0} :catch_0
    .catch Ljava/lang/Exception; {:try_start_0 .. :try_end_0} :catch_1
    .catchall {:try_start_0 .. :try_end_0} :catchall_0
    goto :goto_0
    :catch_0
    move-exception v0
    :catch_1
    :catchall_0
    :goto_0
    if-eqz v0, :goto_0
    if-ne v0, v1, :cond_0
    :cond_0
    goto/16 :goto_0
    goto/32 :goto_0
    const-class v0, Le/Edge;
    check-cast v0, [Le/Edge;
    instance-of v0, v1, Le/Edge;
    iget v0, p0, Le/Edge;->x:I
    filled-new-array {v0, v1}, [I
    const-string/jumbo v0, "jumbo"
    return-void
.end method
