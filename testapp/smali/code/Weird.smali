.class public Lt/smali/Weird;
.super Ljava/lang/Object;
.source ""

# Instruction forms and layouts that javac/d8 never produce.

.method public static constants()V
    .registers 6
    const/4 v0, -0x8
    const/4 v0, 0x7
    const/16 v0, -0x8000
    const/high16 v0, 0x7f800000
    const v0, 0x80000000
    const-wide/16 v0, -0x1
    const-wide/32 v0, -0x80000000
    const-wide/high16 v0, 0x7ff8000000000000L
    const-wide v0, 0x8000000000000000L
    const-string v2, "plain"
    const-string/jumbo v2, "jumbo"
    const-class v3, [[I
    return-void
.end method

.method public static unreachable()I
    .registers 2
    const/4 v0, 0x1
    return v0
    # Dead code after return.
    const/4 v1, 0x2
    add-int/2addr v0, v1
    return v0
.end method

.method public static branchToNop(I)I
    .registers 2
    if-eqz p0, :target
    const/4 p0, 0x1
    :target
    nop
    nop
    return p0
.end method

.method public static selfLoop()V
    .registers 1
    :loop
    goto/32 :loop
.end method

.method public static gotoForms(I)I
    .registers 2
    goto :a
    :b
    return p0
    :a
    goto/16 :c
    :c
    goto/32 :b
.end method

.method public static switches(I)I
    .registers 2
    packed-switch p0, :packed
    sparse-switch p0, :sparse
    sparse-switch p0, :empty
    const/4 v0, 0x0
    return v0
    :p0
    const/4 v0, 0x1
    return v0
    :p1
    const/4 v0, 0x2
    return v0
    :packed
    .packed-switch -0x80000000
        :p0
        :p1
    .end packed-switch
    :sparse
    .sparse-switch
        -0x80000000 -> :p0
        0x0 -> :p1
        0x7fffffff -> :p0
    .end sparse-switch
    :empty
    .sparse-switch
    .end sparse-switch
.end method

.method public static arrays()V
    .registers 2
    const/4 v0, 0x4
    new-array v1, v0, [B
    fill-array-data v1, :bytes
    new-array v1, v0, [S
    fill-array-data v1, :shorts
    new-array v1, v0, [I
    fill-array-data v1, :ints
    new-array v1, v0, [J
    fill-array-data v1, :longs
    filled-new-array {v0, v0, v0}, [I
    move-result-object v1
    filled-new-array/range {v0 .. v0}, [I
    move-result-object v1
    return-void
    :bytes
    .array-data 1
        -0x80t
        0x7ft
        0x0t
        0x1t
    .end array-data
    :shorts
    .array-data 2
        -0x8000s
        0x7fffs
        0x0s
        0x1s
    .end array-data
    :ints
    .array-data 4
        -0x80000000
        0x7fffffff
        0x0
        0x1
    .end array-data
    :longs
    .array-data 8
        -0x8000000000000000L
        0x7fffffffffffffffL
        0x0L
        0x1L
    .end array-data
.end method

.method public static tries(Ljava/lang/Object;)V
    .registers 3
    :start
    invoke-virtual {p0}, Ljava/lang/Object;->hashCode()I
    move-result v0
    :mid
    invoke-virtual {p0}, Ljava/lang/Object;->toString()Ljava/lang/String;
    :end
    return-void
    :handler_all
    move-exception v1
    throw v1
    :handler_npe
    move-exception v1
    return-void
    .catch Ljava/lang/NullPointerException; {:start .. :mid} :handler_npe
    .catch Ljava/lang/RuntimeException; {:start .. :mid} :handler_all
    .catchall {:start .. :end} :handler_all
    .catch Ljava/lang/Error; {:mid .. :end} :handler_npe
.end method

.method public static ranges(JDIZ)V
    .registers 300
    move/16 v299, v298
    move-wide/16 v296, v294
    move-object/from16 v0, v299
    invoke-static/range {v290 .. v299}, Lt/smali/Weird;->many(IIIIIIIIII)V
    return-void
.end method

.method public static many(IIIIIIIIII)V
    .registers 10
    return-void
.end method

.method public static wideOps(JD)D
    .registers 8
    long-to-double v0, p0
    add-double/2addr v0, p2
    double-to-long v2, v0
    shl-long v2, v2, p0
    neg-double v0, v0
    rem-double v0, v0, p2
    cmpl-double v4, v0, p2
    cmp-long v4, p0, v2
    return-wide v0
.end method

.method public static literals(I)I
    .registers 3
    add-int/lit8 v0, p0, -0x80
    rsub-int v0, v0, 0x7fff
    mul-int/lit16 v0, v0, -0x8000
    shr-int/lit8 v0, v0, 0x1f
    ushr-int/lit8 v0, v0, 0x1
    and-int/lit16 v0, v0, 0xff
    div-int/lit8 v0, v0, 0x3
    not-int v1, v0
    neg-int v1, v1
    int-to-byte v1, v1
    int-to-char v1, v1
    int-to-short v1, v1
    return v1
.end method

.method public static strictfp strict(D)D
    .registers 2
    .annotation build Ldalvik/annotation/optimization/FastNative;
    .end annotation
    return-wide p0
.end method

.method public static native nativeStatic(I)I
.end method

.method public abstract declared-synchronized broken()V
.end method
