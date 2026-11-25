# --deobf: the name made for `a` is that of a method of another dex name, so it takes
# another (a mapping's name would be kept: it may be an overload of the source).
.class public Lt/deobf/Clash;
.super Ljava/lang/Object;

.method public static a(Ljava/lang/Integer;)I
    .registers 2
    const/4 v0, 0x1
    return v0
.end method

.method public static m1a(Ljava/lang/String;)I
    .registers 2
    const/4 v0, 0x2
    return v0
.end method

.method public static use()I
    .registers 4
    const/4 v0, 0x0
    invoke-static {v0}, Lt/deobf/Clash;->a(Ljava/lang/Integer;)I
    move-result v1
    invoke-static {v0}, Lt/deobf/Clash;->m1a(Ljava/lang/String;)I
    move-result v2
    add-int/2addr v1, v2
    return v1
.end method
