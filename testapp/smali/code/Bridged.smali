# A bridge taking other parameter types in a class declared without type arguments:
# it stays (a compiler would not write it again).
.class public Lt/smali/Bridged;
.super Ljava/lang/Object;
.implements Ljava/lang/Comparable;

.method public constructor <init>()V
    .registers 1
    invoke-direct {p0}, Ljava/lang/Object;-><init>()V
    return-void
.end method

.method public compareTo(Lt/smali/Bridged;)I
    .registers 3
    const/4 v0, 0
    return v0
.end method

.method public bridge synthetic compareTo(Ljava/lang/Object;)I
    .registers 2
    check-cast p1, Lt/smali/Bridged;
    invoke-virtual {p0, p1}, Lt/smali/Bridged;->compareTo(Lt/smali/Bridged;)I
    move-result p1
    return p1
.end method
