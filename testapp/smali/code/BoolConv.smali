# A boolean converted from int to each other primitive type (Java converts none): the
# 1 or 0 of that type, as the boolean is.
.class public Lt/smali/BoolConv;
.super Ljava/lang/Object;
.field public on:Z
.method public constructor <init>()V
    .registers 1
    invoke-direct {p0}, Ljava/lang/Object;-><init>()V
    return-void
.end method
.method public static takeB(B)V
    .registers 1
    return-void
.end method
.method public static takeF(F)V
    .registers 1
    return-void
.end method
.method public static takeJ(J)V
    .registers 2
    return-void
.end method
.method public static takeD(D)V
    .registers 2
    return-void
.end method
.method public static takeC(C)V
    .registers 1
    return-void
.end method
.method public static takeS(S)V
    .registers 1
    return-void
.end method
.method public all()V
    .registers 4
    iget-boolean v0, p0, Lt/smali/BoolConv;->on:Z
    int-to-byte v1, v0
    invoke-static {v1}, Lt/smali/BoolConv;->takeB(B)V
    int-to-float v1, v0
    invoke-static {v1}, Lt/smali/BoolConv;->takeF(F)V
    int-to-long v1, v0
    invoke-static {v1, v2}, Lt/smali/BoolConv;->takeJ(J)V
    int-to-double v1, v0
    invoke-static {v1, v2}, Lt/smali/BoolConv;->takeD(D)V
    int-to-char v1, v0
    invoke-static {v1}, Lt/smali/BoolConv;->takeC(C)V
    int-to-short v1, v0
    invoke-static {v1}, Lt/smali/BoolConv;->takeS(S)V
    return-void
.end method
# Of two booleans' `&`, a boolean too, in parentheses; an int's, a cast as before.
.method public both(Z)V
    .registers 4
    iget-boolean v0, p0, Lt/smali/BoolConv;->on:Z
    and-int v1, v0, p1
    int-to-float v1, v1
    invoke-static {v1}, Lt/smali/BoolConv;->takeF(F)V
    return-void
.end method
.method public static plain(I)V
    .registers 2
    int-to-float v0, p0
    invoke-static {v0}, Lt/smali/BoolConv;->takeF(F)V
    return-void
.end method
# A constant stored as a boolean and converted: its 1 or 0 of the type alone.
.method public lit()V
    .registers 3
    const/4 v0, 0x1
    iput-boolean v0, p0, Lt/smali/BoolConv;->on:Z
    int-to-float v1, v0
    invoke-static {v1}, Lt/smali/BoolConv;->takeF(F)V
    const/4 v0, 0x0
    iput-boolean v0, p0, Lt/smali/BoolConv;->on:Z
    int-to-long v0, v0
    invoke-static {v0, v1}, Lt/smali/BoolConv;->takeJ(J)V
    return-void
.end method
# A constant of a boolean's variable (joining the field's value) converted: its 1 or 0
# of the type alone.
.method public joined()V
    .registers 3
    iget-boolean v0, p0, Lt/smali/BoolConv;->on:Z
    if-eqz v0, :z
    const/4 v0, 0x1
    int-to-float v1, v0
    invoke-static {v1}, Lt/smali/BoolConv;->takeF(F)V
    :z
    iput-boolean v0, p0, Lt/smali/BoolConv;->on:Z
    return-void
.end method
.method public joined0()V
    .registers 3
    iget-boolean v0, p0, Lt/smali/BoolConv;->on:Z
    if-nez v0, :z
    const/4 v0, 0x0
    int-to-float v1, v0
    invoke-static {v1}, Lt/smali/BoolConv;->takeF(F)V
    :z
    iput-boolean v0, p0, Lt/smali/BoolConv;->on:Z
    return-void
.end method
