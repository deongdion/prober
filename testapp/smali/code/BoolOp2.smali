# (review 214) Integral values (any, not 0 or 1 alone) combined by `&`, `^`, `|` into a
# boolean: `&` and `^` on the values then `!= 0`, `|` each `!= 0`.
.class public Lt/smali/BoolOp2;
.super Ljava/lang/Object;
.field public f:I
.field public g:Z
.method public static andRet(II)Z
    .registers 3
    and-int v0, p0, p1
    return v0
.end method
.method public static xorLit(I)Z
    .registers 2
    xor-int/lit8 v0, p0, 0x1
    return v0
.end method
.method public static orLit16(I)Z
    .registers 2
    or-int/lit16 v0, p0, 0x0
    return v0
.end method
.method public static andField(Lt/smali/BoolOp2;Z)V
    .registers 4
    iget v0, p0, Lt/smali/BoolOp2;->f:I
    and-int v1, v0, p1
    iput-boolean v1, p0, Lt/smali/BoolOp2;->g:Z
    return-void
.end method
.method public static byteArr([BZ)Z
    .registers 4
    const/4 v0, 0x0
    aget-byte v0, p0, v0
    and-int v1, v0, p1
    return v1
.end method
.method public static charXor(CZ)Z
    .registers 3
    xor-int v0, p0, p1
    return v0
.end method
.method public static arith(II)Z
    .registers 3
    add-int v0, p0, p1
    and-int/2addr v0, p1
    return v0
.end method
.method public static boolArr([ZI)V
    .registers 4
    const/4 v0, 0x0
    and-int v1, p1, p1
    aput-boolean v1, p0, v0
    return-void
.end method
.method public static take(Z)V
    .registers 1
    return-void
.end method
.method public static passZ(II)V
    .registers 3
    and-int v0, p0, p1
    invoke-static {v0}, Lt/smali/BoolOp2;->take(Z)V
    return-void
.end method
.method public static litInt(I)I
    .registers 3
    const/4 v0, 0x1
    invoke-static {v0}, Lt/smali/BoolOp2;->take(Z)V
    and-int v1, p0, v0
    xor-int/2addr v1, v0
    return v1
.end method
