# Values 0 or 1 held as ints combined by `&` into a returned boolean: each `!= 0`; a
# constant 1 held as a boolean added to an int: `1`.
.class public Lt/smali/BoolOp;
.super Ljava/lang/Object;
.method public static both(II)Z
    .registers 4
    if-lez p0, :a
    const/4 v0, 0x1
    goto :b
    :a
    const/4 v0, 0x0
    :b
    if-lez p1, :c
    const/4 v1, 0x1
    goto :d
    :c
    const/4 v1, 0x0
    :d
    and-int/2addr v0, v1
    return v0
.end method
.method public static take(Z)V
    .registers 1
    return-void
.end method
.method public static bump(I)I
    .registers 3
    const/4 v0, 0x1
    invoke-static {v0}, Lt/smali/BoolOp;->take(Z)V
    add-int v1, p0, v0
    return v1
.end method
