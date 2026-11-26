# (review 217) A boolean result of an integral & | ^ returned or stored: the verifier takes
# any int there, so a reader may see 2: the operands as they are. Operands 0 or 1 only
# (literals through joins, a literal operand): compared with 0 anywhere; a 2 joined in or
# a literal operand 2: as they are.
.class public Lt/smali/BoolOp6;
.super Ljava/lang/Object;
.field public static fz:Z
.method public constructor <init>()V
    .registers 1
    invoke-direct {p0}, Ljava/lang/Object;-><init>()V
    return-void
.end method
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
.method public static takeJZ(JZ)I
    .registers 3
    if-eqz p2, :a
    const/4 v0, 0x1
    return v0
    :a
    const/4 v0, 0x0
    return v0
.end method
.method public static takeJI(JI)I
    .registers 3
    return p2
.end method
.method public takeZI(ZI)I
    .registers 3
    return p2
.end method
.method public static retOr(II)Z
    .registers 3
    or-int v0, p0, p1
    return v0
.end method
.method public static retXor(II)Z
    .registers 3
    invoke-static {p0}, Lt/smali/BoolOp6;->check(I)Z
    move-result v0
    xor-int/2addr v0, p1
    return v0
.end method
.method public static useRetXor(III)Z
    .registers 4
    invoke-static {p0, p1}, Lt/smali/BoolOp6;->retOr(II)Z
    move-result v0
    invoke-static {p2}, Lt/smali/BoolOp6;->check(I)Z
    move-result v1
    xor-int/2addr v0, v1
    return v0
.end method
.method public static useRetEq(III)Z
    .registers 4
    invoke-static {p0, p1}, Lt/smali/BoolOp6;->retOr(II)Z
    move-result v0
    invoke-static {p2}, Lt/smali/BoolOp6;->check(I)Z
    move-result v1
    if-ne v0, v1, :a
    const/4 v0, 0x1
    return v0
    :a
    const/4 v0, 0x0
    return v0
.end method
.method public static putOr(II)V
    .registers 3
    or-int v0, p0, p1
    sput-boolean v0, Lt/smali/BoolOp6;->fz:Z
    return-void
.end method
.method public static getAnd(I)Z
    .registers 3
    sget-boolean v0, Lt/smali/BoolOp6;->fz:Z
    invoke-static {p0}, Lt/smali/BoolOp6;->check(I)Z
    move-result v1
    and-int/2addr v0, v1
    return v0
.end method
.method public static putThenGet(III)Z
    .registers 4
    invoke-static {p0, p1}, Lt/smali/BoolOp6;->putOr(II)V
    invoke-static {p2}, Lt/smali/BoolOp6;->getAnd(I)Z
    move-result v0
    return v0
.end method
.method public static put256(II)Z
    .registers 3
    and-int v0, p0, p1
    sput-boolean v0, Lt/smali/BoolOp6;->fz:Z
    sget-boolean v0, Lt/smali/BoolOp6;->fz:Z
    return v0
.end method
.method public static argJZ(IIJ)I
    .registers 6
    and-int v0, p0, p1
    invoke-static {p2, p3, v0}, Lt/smali/BoolOp6;->takeJZ(JZ)I
    move-result v0
    return v0
.end method
.method public static argJI(IIJ)I
    .registers 6
    and-int v0, p0, p1
    invoke-static {p2, p3, v0}, Lt/smali/BoolOp6;->takeJI(JI)I
    move-result v0
    if-eqz v0, :a
    return v0
    :a
    return v0
.end method
.method public static argRangeI(II)I
    .registers 5
    new-instance v1, Lt/smali/BoolOp6;
    invoke-direct {v1}, Lt/smali/BoolOp6;-><init>()V
    and-int v3, p0, p1
    move v2, v3
    invoke-virtual/range {v1 .. v3}, Lt/smali/BoolOp6;->takeZI(ZI)I
    move-result v0
    return v0
.end method
.method public static phiInt(II)I
    .registers 4
    move v0, p0
    if-gez p0, :a
    or-int v0, p0, p1
    if-eqz v0, :a
    nop
    :a
    return v0
.end method
.method public static loopOr(II)Z
    .registers 4
    const/4 v0, 0x0
    :top
    if-lez p0, :done
    or-int/2addr v0, p1
    add-int/lit8 p0, p0, -0x1
    goto :top
    :done
    return v0
.end method
.method public static handlerInt(II)I
    .registers 4
    or-int v0, p0, p1
    :try_start
    invoke-static {p0}, Lt/smali/BoolOp6;->check(I)Z
    move-result v1
    invoke-static {v1}, Lt/smali/BoolOp6;->boom(Z)V
    :try_end
    .catch Ljava/lang/RuntimeException; {:try_start .. :try_end} :h
    if-eqz v0, :z
    const/4 v0, 0x1
    return v0
    :z
    const/4 v0, 0x0
    return v0
    :h
    invoke-static {v0}, Lt/smali/BoolOp6;->takeI(I)I
    move-result v0
    return v0
.end method
.method public static boom(Z)V
    .registers 2
    if-eqz p0, :a
    new-instance v0, Ljava/lang/RuntimeException;
    invoke-direct {v0}, Ljava/lang/RuntimeException;-><init>()V
    throw v0
    :a
    return-void
.end method
.method public static ifOr(II)I
    .registers 3
    or-int v0, p0, p1
    if-eqz v0, :a
    const/4 v0, 0x7
    return v0
    :a
    const/4 v0, 0x3
    return v0
.end method
.method public static bits(I)Z
    .registers 3
    const/4 v0, 0x0
    if-lez p0, :a
    const/4 v0, 0x1
    :a
    const/4 v1, 0x1
    if-gez p0, :b
    const/4 v1, 0x0
    :b
    xor-int/2addr v0, v1
    return v0
.end method
.method public static notBits(I)Z
    .registers 3
    const/4 v0, 0x0
    if-lez p0, :a
    const/4 v0, 0x2
    :a
    const/4 v1, 0x1
    if-gez p0, :b
    const/4 v1, 0x0
    :b
    xor-int/2addr v0, v1
    return v0
.end method
.method public static bitsLit(I)Z
    .registers 3
    const/4 v0, 0x0
    if-lez p0, :a
    const/4 v0, 0x1
    :a
    xor-int/lit8 v1, v0, 0x1
    return v1
.end method
.method public static notBitsLit(I)Z
    .registers 3
    const/4 v0, 0x0
    if-lez p0, :a
    const/4 v0, 0x1
    :a
    xor-int/lit8 v1, v0, 0x2
    return v1
.end method
.method public static notBitsLit2(I)Z
    .registers 3
    const/4 v0, 0x0
    if-lez p0, :a
    const/4 v0, 0x2
    :a
    and-int/lit8 v1, v0, 0x1
    return v1
.end method
