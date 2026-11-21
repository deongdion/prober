.class public Lt/smali/Bools;
.super Ljava/lang/Object;

# Boolean and int meeting in arithmetic.
.method public static flip(Z)Z
    .registers 2
    xor-int/lit8 v0, p0, 0x1
    return v0
.end method

.method public static count(ZI)I
    .registers 3
    add-int v0, p1, p0
    return v0
.end method

.method public static both(ZZ)Z
    .registers 3
    or-int v0, p0, p1
    return v0
.end method

.method public static flip2(Z)Z
    .registers 3
    const/4 v0, 0x1
    xor-int v1, p0, v0
    return v1
.end method

# Not a logical operator: a literal stays a number.
.method public static same(Z)Z
    .registers 2
    add-int/lit8 v0, p0, 0x0
    return v0
.end method

# The literal-first and negative forms too.
.method public static rsub(Z)I
    .registers 2
    rsub-int/lit8 v0, p0, 0x5
    return v0
.end method
