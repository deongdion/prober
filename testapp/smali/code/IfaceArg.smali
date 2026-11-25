# An argument the verifier lets go where an interface it does not implement goes (no
# check for interfaces), to an overloaded method: cast to the called one's type, so Java
# picks it (restructure mode).
.class public Lt/smali/IfaceArg;
.super Ljava/lang/Object;

.method public static m(Lt/smali/IfA;)I
    .registers 2
    const/4 v0, 0x1
    return v0
.end method

.method public static m(Lt/smali/IfB;)I
    .registers 2
    const/4 v0, 0x2
    return v0
.end method

.method public static run(Lt/smali/OnlyB;)I
    .registers 2
    invoke-static {p0}, Lt/smali/IfaceArg;->m(Lt/smali/IfA;)I
    move-result v0
    return v0
.end method
