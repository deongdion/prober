# (review 215) A boolean result of `|`, `&` with an int operand whose variable is read
# as an int too (`(r0 ? 1 : 0)`): the operands as they are, not cut to 0 or 1.
.class public Lt/smali/BoolOp3;
.super Ljava/lang/Object;
.method public static check(I)Z
    .registers 2
    if-lez p0, :a
    const/4 v0, 0x1
    return v0
    :a
    const/4 v0, 0x0
    return v0
.end method
.method public static flags(II)I
    .registers 4
    invoke-static {p0}, Lt/smali/BoolOp3;->check(I)Z
    move-result v0
    if-eqz p1, :a
    or-int v0, v0, p1
    :a
    return v0
.end method
.method public static flagsAnd(II)I
    .registers 4
    invoke-static {p0}, Lt/smali/BoolOp3;->check(I)Z
    move-result v0
    if-eqz p1, :a
    and-int v0, p0, p1
    :a
    return v0
.end method
.method public static flagsIf(II)I
    .registers 4
    invoke-static {p0}, Lt/smali/BoolOp3;->check(I)Z
    move-result v0
    if-eqz p1, :a
    or-int v0, v0, p1
    :a
    if-eqz v0, :b
    return v0
    :b
    const/4 v0, -0x1
    return v0
.end method
.method public static flagsArr([III)V
    .registers 5
    invoke-static {p1}, Lt/smali/BoolOp3;->check(I)Z
    move-result v0
    const/4 v1, 0x4
    or-int/2addr v0, v1
    aget v1, p0, p2
    or-int/2addr v1, v0
    aput v1, p0, p2
    return-void
.end method
.method public static flagsLit(I)I
    .registers 3
    invoke-static {p0}, Lt/smali/BoolOp3;->check(I)Z
    move-result v0
    if-eqz p0, :a
    xor-int/lit8 v0, p0, 0x6
    :a
    return v0
.end method
