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
