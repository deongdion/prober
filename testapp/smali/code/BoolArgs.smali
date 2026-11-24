# Booleans and ints are one 32-bit value to the instructions: a boolean where an int
# goes is `(b ? 1 : 0)` (cast where narrower), an int where a boolean goes `i != 0`.
.class public Lt/smali/BoolArgs;
.super Ljava/lang/Object;
.field static f:Z
.method public static take(I)V
    .registers 1
    return-void
.end method
.method public static takeByte(B)V
    .registers 1
    return-void
.end method
.method public static flag(Z)V
    .registers 1
    return-void
.end method
.method public static a(Z)V
    .registers 1
    invoke-static {p0}, Lt/smali/BoolArgs;->take(I)V
    invoke-static {p0}, Lt/smali/BoolArgs;->takeByte(B)V
    return-void
.end method
.method public static b(I)V
    .registers 1
    invoke-static {p0}, Lt/smali/BoolArgs;->flag(Z)V
    sput-boolean p0, Lt/smali/BoolArgs;->f:Z
    return-void
.end method
.method public static c(Z)I
    .registers 1
    return p0
.end method
.method public static d()V
    .registers 1
    const/4 v0, 0x0
    sput-boolean v0, Lt/smali/BoolArgs;->f:Z
    return-void
.end method
.method public static e()V
    .registers 1
    const/4 v0, 0x0
    sput-boolean v0, Lt/smali/BoolArgs;->f:Z
    add-int/lit8 v0, v0, 0x1
    invoke-static {v0}, Lt/smali/BoolArgs;->take(I)V
    return-void
.end method
.method public static g(I)V
    .registers 2
    const/4 v0, 0x0
    :loop
    if-ge v0, p0, :done
    sput-boolean v0, Lt/smali/BoolArgs;->f:Z
    add-int/lit8 v0, v0, 0x1
    goto :loop
    :done
    return-void
.end method
.field static n:I
.method public static h()V
    .registers 1
    const/4 v0, 0x0
    sput v0, Lt/smali/BoolArgs;->n:I
    sput-boolean v0, Lt/smali/BoolArgs;->f:Z
    return-void
.end method
.method public static k(I)V
    .registers 3
    const/4 v0, 0x0
    move v1, v0
    :loop
    if-ge v1, p0, :done
    add-int/lit8 v1, v1, 0x1
    goto :loop
    :done
    sput-boolean v0, Lt/smali/BoolArgs;->f:Z
    sput v1, Lt/smali/BoolArgs;->n:I
    return-void
.end method
.method public static m([I[ZZI)V
    .registers 5
    const/4 v0, 0x0
    aput p2, p0, v0
    aput-boolean p3, p1, v0
    return-void
.end method
