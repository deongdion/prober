# A method returning a type variable: a local of the erased type it returns is cast.
.class public Lt/smali/Gret;
.super Ljava/lang/Object;
.method public static first([Ljava/lang/Object;)Ljava/lang/Object;
    .registers 2
    .annotation system Ldalvik/annotation/Signature;
        value = {
            "<T:",
            "Ljava/lang/Object;",
            ">([",
            "Ljava/lang/Object;",
            ")TT;"
        }
    .end annotation
    const/4 v0, 0x0
    aget-object v0, p0, v0
    return-object v0
.end method
.method public static all([Ljava/lang/Object;)[Ljava/lang/Object;
    .registers 2
    .annotation system Ldalvik/annotation/Signature;
        value = {
            "<T:",
            "Ljava/lang/Object;",
            ">([",
            "Ljava/lang/Object;",
            ")[TT;"
        }
    .end annotation
    move-object v0, p0
    return-object v0
.end method
.method public static list([Ljava/lang/Object;)Ljava/util/List;
    .registers 2
    .annotation system Ldalvik/annotation/Signature;
        value = {
            "<T:",
            "Ljava/lang/Object;",
            ">([",
            "Ljava/lang/Object;",
            ")Ljava/util/List<",
            "TT;",
            ">;"
        }
    .end annotation
    const/4 v0, 0x0
    aget-object v0, p0, v0
    check-cast v0, Ljava/util/List;
    return-object v0
.end method
.method public static num([Ljava/lang/Number;)Ljava/lang/Number;
    .registers 2
    .annotation system Ldalvik/annotation/Signature;
        value = {
            "<T:",
            "Ljava/lang/Number;",
            ">([",
            "Ljava/lang/Number;",
            ")TT;"
        }
    .end annotation
    const/4 v0, 0x0
    aget-object v0, p0, v0
    return-object v0
.end method
