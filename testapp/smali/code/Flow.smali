.class public Lt/smali/Flow;
.super Ljava/lang/Object;
.source ""

# A loop entered at two places (irreducible): no blocks and loops, so labels and goto.

.method public static twoHeads(I)I
    .registers 1
    if-eqz p0, :b
    :a
    add-int/lit8 p0, p0, 0x1
    :b
    add-int/lit8 p0, p0, 0x2
    if-nez p0, :a
    return p0
.end method

# Two cases to one target, written once.
.method public static shared(I)I
    .registers 1
    packed-switch p0, :tbl
    const/4 p0, 0x0
    return p0
    :one
    const/4 p0, 0x1
    return p0
    :tbl
    .packed-switch 0x1
        :one
        :one
    .end packed-switch
.end method

# An `if` going where it falls through: no test written.
.method public static same(I)I
    .registers 1
    if-eqz p0, :next
    :next
    return p0
.end method
