# A reference stored in an array whose element type Java does not take it as: through
# Object[] (the store checks it as the instruction does); one it takes, or of a class not
# known: as it is. A parameter of the erased type returned as the method's type variable:
# cast to it; one of that type: as it is.
.class public Lt/smali/StoreVia;
.super Ljava/lang/Object;
.method public static a([Ljava/lang/String;Ljava/lang/Object;)V
    .registers 3
    const/4 v0, 0x0
    aput-object p1, p0, v0
    return-void
.end method
.method public static b([Ljava/lang/CharSequence;Ljava/lang/String;)V
    .registers 3
    const/4 v0, 0x0
    aput-object p1, p0, v0
    return-void
.end method
.method public static c([Ljava/lang/String;Lt/smali/Nowhere;)V
    .registers 3
    const/4 v0, 0x0
    aput-object p1, p0, v0
    return-void
.end method
.method public static d([[ILjava/lang/Object;)V
    .registers 3
    const/4 v0, 0x0
    aput-object p1, p0, v0
    return-void
.end method
.method public static e(Ljava/lang/Object;)Ljava/lang/Object;
    .registers 1
    .annotation system Ldalvik/annotation/Signature;
        value = {
            "<T:",
            "Ljava/lang/Object;",
            ">(",
            "Ljava/lang/Object;",
            ")TT;"
        }
    .end annotation
    return-object p0
.end method
.method public static f(Ljava/lang/Object;)Ljava/lang/Object;
    .registers 1
    .annotation system Ldalvik/annotation/Signature;
        value = {
            "<T:",
            "Ljava/lang/Object;",
            ">(TT;)TT;"
        }
    .end annotation
    return-object p0
.end method
