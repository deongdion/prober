# Values read once (restructure mode): written where they are read, grouped as an
# operand; not past an instruction that could see the difference.
.class public Lt/smali/Inl;
.super Ljava/lang/Object;
.field static n:I
.method public constructor <init>()V
    .registers 1
    invoke-direct {p0}, Ljava/lang/Object;-><init>()V
    return-void
.end method
.method public static sum(II)I
    .registers 3
    add-int v0, p0, p1
    mul-int/lit8 v0, v0, 0x2
    return v0
.end method
.method public static chain(Ljava/lang/Object;)Ljava/lang/String;
    .registers 2
    invoke-virtual {p0}, Ljava/lang/Object;->toString()Ljava/lang/String;
    move-result-object v0
    invoke-virtual {v0}, Ljava/lang/String;->trim()Ljava/lang/String;
    move-result-object v0
    return-object v0
.end method
.method public static stays([I)I
    .registers 3
    const/4 v1, 0x0
    aget v0, p0, v1
    const/4 v1, 0x5
    sput v1, Lt/smali/Inl;->n:I
    return v0
.end method
.method public static test(Ljava/lang/Object;)I
    .registers 2
    invoke-virtual {p0}, Ljava/lang/Object;->hashCode()I
    move-result v0
    if-lez v0, :neg
    const/4 v0, 0x1
    return v0
    :neg
    const/4 v0, 0x0
    return v0
.end method
.field static e:Ljava/lang/RuntimeException;
.method public static twice(II)I
    .registers 3
    add-int v0, p0, p1
    sput v0, Lt/smali/Inl;->n:I
    return v0
.end method
.method public static shadow(I)I
    .registers 2
    add-int/lit8 v0, p0, 0x1
    add-int/lit8 p0, p0, 0x2
    add-int v0, v0, p0
    return v0
.end method
.method public static thrower()V
    .registers 1
    sget-object v0, Lt/smali/Inl;->e:Ljava/lang/RuntimeException;
    throw v0
.end method
.method public static tried(Ljava/lang/Object;)I
    .registers 2
    :a
    invoke-virtual {p0}, Ljava/lang/Object;->hashCode()I
    move-result v0
    add-int/lit8 v0, v0, 0x1
    :b
    .catchall {:a .. :b} :h
    return v0
    :h
    const/4 v0, 0x0
    return v0
.end method
.method public static elem([I)I
    .registers 3
    const/4 v1, 0x0
    aget v0, p0, v1
    return v0
.end method
.method public static merged(I)I
    .registers 3
    add-int/lit8 v0, p0, 0x1
    sput v0, Lt/smali/Inl;->n:I
    if-lez p0, :x
    const/4 v0, 0x2
    :x
    return v0
.end method
