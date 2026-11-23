# A `new` whose arguments join control flow before its constructor call: written as
# one `new` at the call; also through a copy.
.class public Lt/smali/Late;
.super Ljava/lang/Object;
.method public static make(Z)Ljava/lang/StringBuilder;
    .registers 3
    new-instance v0, Ljava/lang/StringBuilder;
    if-eqz p0, :b
    const-string v1, "yes"
    goto :c
    :b
    const-string v1, "no"
    :c
    invoke-direct {v0, v1}, Ljava/lang/StringBuilder;-><init>(Ljava/lang/String;)V
    return-object v0
.end method
.method public static copy(Z)Ljava/lang/StringBuilder;
    .registers 4
    new-instance v0, Ljava/lang/StringBuilder;
    if-eqz p0, :b
    const-string v1, "yes"
    goto :c
    :b
    const-string v1, "no"
    :c
    move-object v2, v0
    invoke-direct {v2, v1}, Ljava/lang/StringBuilder;-><init>(Ljava/lang/String;)V
    return-object v2
.end method
