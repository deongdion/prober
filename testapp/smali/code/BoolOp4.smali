# (review 216) Integral & | ^ into a boolean read otherwise than as a boolean through a
# move, a join or another operator: the operands as they are; read only as a boolean
# (a test, a Z return, a boolean store), also through a join: the value compared with 0.
.class public Lt/smali/BoolOp4;
.super Ljava/lang/Object;
.field public static fi:I
.method public static check(I)Z
    .registers 2
    if-lez p0, :a
    const/4 v0, 0x1
    return v0
    :a
    const/4 v0, 0x0
    return v0
.end method
.method public static takeI(I)I
    .registers 1
    return p0
.end method
.method public static selfAnd(II)Z
    .registers 3
    invoke-static {p0}, Lt/smali/BoolOp4;->check(I)Z
    move-result v0
    and-int/2addr v0, p1
    return v0
.end method
.method public static selfXor(II)Z
    .registers 3
    invoke-static {p0}, Lt/smali/BoolOp4;->check(I)Z
    move-result v0
    xor-int/2addr v0, p1
    return v0
.end method
.method public static moveVia(II)I
    .registers 4
    invoke-static {p0}, Lt/smali/BoolOp4;->check(I)Z
    move-result v0
    if-eqz p1, :a
    or-int v0, v0, p1
    :a
    move v1, v0
    return v1
.end method
.method public static moveVia2(II)I
    .registers 4
    invoke-static {p0}, Lt/smali/BoolOp4;->check(I)Z
    move-result v0
    if-eqz p1, :a
    or-int v0, v0, p1
    :a
    invoke-static {p1}, Lt/smali/BoolOp4;->check(I)Z
    move-result v1
    if-gez p0, :b
    move v1, v0
    :b
    return v1
.end method
.method public static intParam(II)I
    .registers 4
    invoke-static {p0}, Lt/smali/BoolOp4;->check(I)Z
    move-result v0
    if-eqz p1, :a
    or-int v0, v0, p1
    :a
    invoke-static {v0}, Lt/smali/BoolOp4;->takeI(I)I
    move-result v1
    return v1
.end method
.method public static cmpInt(II)I
    .registers 4
    invoke-static {p0}, Lt/smali/BoolOp4;->check(I)Z
    move-result v0
    if-eqz p1, :a
    or-int v0, v0, p1
    :a
    if-ne v0, p1, :b
    const/4 v1, 0x7
    return v1
    :b
    const/4 v1, 0x3
    return v1
.end method
.method public static widen(II)J
    .registers 4
    invoke-static {p0}, Lt/smali/BoolOp4;->check(I)Z
    move-result v0
    if-eqz p1, :a
    or-int v0, v0, p1
    :a
    int-to-long v0, v0
    return-wide v0
.end method
.method public static sw(II)I
    .registers 4
    invoke-static {p0}, Lt/smali/BoolOp4;->check(I)Z
    move-result v0
    if-eqz p1, :a
    or-int v0, v0, p1
    :a
    packed-switch v0, :tbl
    const/4 v1, 0x0
    return v1
    :c1
    const/4 v1, 0x1
    return v1
    :c5
    const/4 v1, 0x5
    return v1
    :tbl
    .packed-switch 0x1
        :c1
        :c5
        :c5
        :c5
        :c5
    .end packed-switch
.end method
.method public static arith(II)I
    .registers 4
    invoke-static {p0}, Lt/smali/BoolOp4;->check(I)Z
    move-result v0
    if-eqz p1, :a
    or-int v0, v0, p1
    :a
    add-int/lit8 v1, v0, 0x10
    return v1
.end method
.method public static sfield(II)V
    .registers 4
    invoke-static {p0}, Lt/smali/BoolOp4;->check(I)Z
    move-result v0
    if-eqz p1, :a
    or-int v0, v0, p1
    :a
    sput v0, Lt/smali/BoolOp4;->fi:I
    return-void
.end method
.method public static arr([III)V
    .registers 5
    invoke-static {p1}, Lt/smali/BoolOp4;->check(I)Z
    move-result v0
    if-eqz p2, :a
    and-int v0, p1, p2
    :a
    const/4 v1, 0x0
    aput v0, p0, v1
    return-void
.end method
.method public static shl(II)I
    .registers 4
    invoke-static {p0}, Lt/smali/BoolOp4;->check(I)Z
    move-result v0
    if-eqz p1, :a
    or-int v0, v0, p1
    :a
    shl-int/lit8 v1, v0, 0x1
    return v1
.end method
.method public static toByte(II)B
    .registers 4
    invoke-static {p0}, Lt/smali/BoolOp4;->check(I)Z
    move-result v0
    if-eqz p1, :a
    or-int v0, v0, p1
    :a
    int-to-byte v1, v0
    return v1
.end method
.method public static orBool(II)Z
    .registers 4
    invoke-static {p0}, Lt/smali/BoolOp4;->check(I)Z
    move-result v0
    or-int v0, v0, p1
    if-eqz v0, :a
    const/4 v1, 0x1
    return v1
    :a
    const/4 v1, 0x0
    return v1
.end method
.method public static orBoolRet(II)Z
    .registers 4
    or-int v0, p0, p1
    invoke-static {v0}, Lt/smali/BoolOp4;->check(I)Z
    move-result v1
    or-int/2addr v0, v1
    return v0
.end method
.method public static selfAndJoin(II)Z
    .registers 3
    invoke-static {p0}, Lt/smali/BoolOp4;->check(I)Z
    move-result v0
    if-eqz p1, :a
    and-int/2addr v0, p1
    :a
    return v0
.end method
.method public static otherJoin(III)Z
    .registers 5
    invoke-static {p0}, Lt/smali/BoolOp4;->check(I)Z
    move-result v0
    invoke-static {p1}, Lt/smali/BoolOp4;->check(I)Z
    move-result v1
    if-eqz p2, :a
    xor-int v1, p2, v0
    :a
    if-eqz p1, :b
    and-int v0, p2, p0
    :b
    and-int/2addr v0, v1
    return v0
.end method
.method public static andAnd(III)Z
    .registers 5
    invoke-static {p0}, Lt/smali/BoolOp4;->check(I)Z
    move-result v0
    if-eqz p2, :a
    and-int v0, p2, p0
    :a
    invoke-static {p1}, Lt/smali/BoolOp4;->check(I)Z
    move-result v1
    if-eqz p1, :b
    and-int v1, p1, p2
    :b
    and-int/2addr v0, v1
    return v0
.end method
.method public static xorXor(III)Z
    .registers 5
    invoke-static {p0}, Lt/smali/BoolOp4;->check(I)Z
    move-result v0
    if-eqz p2, :a
    and-int v0, p2, p0
    :a
    invoke-static {p1}, Lt/smali/BoolOp4;->check(I)Z
    move-result v1
    xor-int/2addr v0, v1
    return v0
.end method
.method public static orThenAnd(II)Z
    .registers 4
    invoke-static {p0}, Lt/smali/BoolOp4;->check(I)Z
    move-result v0
    if-eqz p1, :a
    or-int v0, v0, p1
    :a
    invoke-static {p0}, Lt/smali/BoolOp4;->check(I)Z
    move-result v1
    xor-int/lit8 v1, v1, 0x1
    and-int/2addr v0, v1
    return v0
.end method
.method public static cmpZZ(III)I
    .registers 5
    invoke-static {p0}, Lt/smali/BoolOp4;->check(I)Z
    move-result v0
    if-eqz p2, :a
    and-int v0, p2, p0
    :a
    invoke-static {p1}, Lt/smali/BoolOp4;->check(I)Z
    move-result v1
    if-eq v0, v1, :b
    const/4 v1, 0x7
    return v1
    :b
    const/4 v1, 0x3
    return v1
.end method
