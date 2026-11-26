# (review 216) How an integral & | ^ into a boolean is read, one way each: a test then a Z
# return (compared with 0); a move then an int return, a use as a boolean array's index
# (as they are); stored to a boolean array (compared with 0); passed where a call takes a
# boolean (compared with 0), one taking an int (as they are).
.class public Lt/smali/BoolOp5;
.super Ljava/lang/Object;
.field public static z:Z
.method public static check(I)Z
    .registers 2
    if-lez p0, :a
    const/4 v0, 0x1
    return v0
    :a
    const/4 v0, 0x0
    return v0
.end method
.method public static tested(II)Z
    .registers 3
    invoke-static {p0}, Lt/smali/BoolOp5;->check(I)Z
    move-result v0
    xor-int/2addr v0, p1
    if-eqz v0, :a
    return v0
    :a
    return v0
.end method
.method public static moved([ZII)I
    .registers 6
    invoke-static {p1}, Lt/smali/BoolOp5;->check(I)Z
    move-result v0
    xor-int/2addr v0, p2
    move v1, v0
    const/4 v2, 0x0
    aput-boolean v0, p0, v2
    return v1
.end method
.method public static index([ZII)V
    .registers 5
    invoke-static {p1}, Lt/smali/BoolOp5;->check(I)Z
    move-result v0
    and-int/2addr v0, p2
    aput-boolean v0, p0, v0
    return-void
.end method
.method public static index2([ZII)V
    .registers 6
    invoke-static {p1}, Lt/smali/BoolOp5;->check(I)Z
    move-result v0
    and-int/2addr v0, p2
    const/4 v1, 0x0
    aput-boolean v0, p0, v1
    aput-boolean v1, p0, v0
    return-void
.end method
.method public static stored([ZII)V
    .registers 5
    invoke-static {p1}, Lt/smali/BoolOp5;->check(I)Z
    move-result v0
    or-int/2addr v0, p2
    const/4 v1, 0x0
    aput-boolean v0, p0, v1
    return-void
.end method
.method public static take(Z)V
    .registers 1
    return-void
.end method
.method public takeJ(JZ)V
    .registers 4
    return-void
.end method
.method public takeI(JI)V
    .registers 4
    return-void
.end method
.method public static passed(II)V
    .registers 3
    invoke-static {p0}, Lt/smali/BoolOp5;->check(I)Z
    move-result v0
    xor-int/2addr v0, p1
    invoke-static {v0}, Lt/smali/BoolOp5;->take(Z)V
    return-void
.end method
.method public passedJ(JI)V
    .registers 6
    invoke-static {p3}, Lt/smali/BoolOp5;->check(I)Z
    move-result v0
    and-int/2addr v0, p3
    invoke-virtual {p0, p1, p2, v0}, Lt/smali/BoolOp5;->takeJ(JZ)V
    return-void
.end method
.method public passedI(JI)V
    .registers 6
    invoke-static {p3}, Lt/smali/BoolOp5;->check(I)Z
    move-result v0
    or-int/2addr v0, p3
    sput-boolean v0, Lt/smali/BoolOp5;->z:Z
    invoke-virtual {p0, p1, p2, v0}, Lt/smali/BoolOp5;->takeI(JI)V
    return-void
.end method
