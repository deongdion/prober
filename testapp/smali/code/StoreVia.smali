# A reference stored in an array whose element type Java does not take it as: through
# Object[] (the store checks it as the instruction does); one it takes, or of a class not
# known: as it is. A parameter of the erased type returned as the method's type variable:
# cast to it, its debug name also; one of that type, or a variable bound by an interface
# (the cast would be a check the instructions do not have): as it is, unless of a type
# known to take it (a nested one, written with dots); bound by a type not known: as it is.
.class public Lt/smali/StoreVia;
.super Ljava/lang/Object;
.annotation system Ldalvik/annotation/MemberClasses;
    value = {
        Lt/smali/StoreVia$I;
    }
.end annotation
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
.method public static g(Ljava/lang/Object;)Ljava/lang/Runnable;
    .registers 1
    .annotation system Ldalvik/annotation/Signature;
        value = {
            "<T::",
            "Ljava/lang/Runnable;",
            ">(",
            "Ljava/lang/Object;",
            ")TT;"
        }
    .end annotation
    return-object p0
.end method
.method public static h(Ljava/lang/Object;)Ljava/lang/Object;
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
    .param p0, "named"
    .end param
    .line 1
    return-object p0
.end method
.method public static i(Lt/smali/StoreVia$I;)Lt/smali/StoreVia$I;
    .registers 1
    .annotation system Ldalvik/annotation/Signature;
        value = {
            "<T::",
            "Lt/smali/StoreVia$I;",
            ">(",
            "Lt/smali/StoreVia$I;",
            ")TT;"
        }
    .end annotation
    return-object p0
.end method
.method public static j(Ljava/lang/Object;)Lt/smali/Nowhere;
    .registers 1
    .annotation system Ldalvik/annotation/Signature;
        value = {
            "<T:",
            "Lt/smali/Nowhere;",
            ">(",
            "Ljava/lang/Object;",
            ")TT;"
        }
    .end annotation
    return-object p0
.end method
