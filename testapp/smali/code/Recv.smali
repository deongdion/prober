# Receivers left implicit (restructure mode): a static method of the class by its
# name alone, unless an instance method of that name could be taken instead.
.class public Lt/smali/Recv;
.super Ljava/lang/Object;

.method public constructor <init>()V
    .registers 1
    invoke-direct {p0}, Ljava/lang/Object;-><init>()V
    return-void
.end method

.method public static pick(Ljava/lang/Object;)I
    .registers 2
    const/4 v0, 0x1
    return v0
.end method

.method public pick(Ljava/lang/String;)I
    .registers 3
    const/4 v0, 0x2
    return v0
.end method

.method public static one()I
    .registers 1
    const/4 v0, 0x1
    return v0
.end method

# From a static method: no instance method could be taken.
.method public static fromStatic(Ljava/lang/Object;)I
    .registers 2
    invoke-static {p0}, Lt/smali/Recv;->pick(Ljava/lang/Object;)I
    move-result v0
    return v0
.end method

# From an instance method: `pick` stays qualified, `one` goes bare.
.method public fromInstance(Ljava/lang/Object;)I
    .registers 4
    invoke-static {p1}, Lt/smali/Recv;->pick(Ljava/lang/Object;)I
    move-result v0
    invoke-static {}, Lt/smali/Recv;->one()I
    move-result v1
    add-int/2addr v0, v1
    return v0
.end method
