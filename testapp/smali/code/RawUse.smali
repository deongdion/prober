# A parameter of a wildcard type stored in a field of another parameterization,
# returned, and passed to a call (alone as the one such argument, or with another one):
# on its raw type, the call only with one such argument, on the type of the method the
# instructions call (`pick(Object)`, not the `pick(List<String>)` a raw list would pick).
.class public Lt/smali/RawUse;
.super Ljava/lang/Object;
.field public f:Ljava/util/List;
    .annotation system Ldalvik/annotation/Signature;
        value = {
            "Ljava/util/List<",
            "Ljava/lang/String;",
            ">;"
        }
    .end annotation
.end field
.method public constructor <init>()V
    .registers 1
    invoke-direct {p0}, Ljava/lang/Object;-><init>()V
    return-void
.end method
.method public static take(Ljava/util/List;)V
    .registers 1
    .annotation system Ldalvik/annotation/Signature;
        value = {
            "(",
            "Ljava/util/List<",
            "Ljava/lang/String;",
            ">;)V"
        }
    .end annotation
    return-void
.end method
.method public static two(Ljava/util/List;Ljava/util/List;)V
    .registers 2
    .annotation system Ldalvik/annotation/Signature;
        value = {
            "(",
            "Ljava/util/List<",
            "Ljava/lang/String;",
            ">;",
            "Ljava/util/List<",
            "Ljava/lang/String;",
            ">;)V"
        }
    .end annotation
    return-void
.end method
.method public static pick(Ljava/lang/Object;)V
    .registers 1
    return-void
.end method
.method public static pick(Ljava/util/List;)V
    .registers 1
    .annotation system Ldalvik/annotation/Signature;
        value = {
            "(",
            "Ljava/util/List<",
            "Ljava/lang/String;",
            ">;)V"
        }
    .end annotation
    return-void
.end method
.method public put(Ljava/util/List;)Ljava/util/List;
    .registers 2
    .annotation system Ldalvik/annotation/Signature;
        value = {
            "(",
            "Ljava/util/List<",
            "+",
            "Ljava/lang/String;",
            ">;)",
            "Ljava/util/List<",
            "Ljava/lang/String;",
            ">;"
        }
    .end annotation
    iput-object p1, p0, Lt/smali/RawUse;->f:Ljava/util/List;
    invoke-static {p1}, Lt/smali/RawUse;->take(Ljava/util/List;)V
    invoke-static {p1, p1}, Lt/smali/RawUse;->two(Ljava/util/List;Ljava/util/List;)V
    invoke-static {p1}, Lt/smali/RawUse;->pick(Ljava/lang/Object;)V
    return-object p1
.end method
.method public static box(Ljava/util/List;)Lt/smali/RawBox;
    .registers 2
    .annotation system Ldalvik/annotation/Signature;
        value = {
            "(",
            "Ljava/util/List<",
            "+",
            "Ljava/lang/String;",
            ">;)",
            "Lt/smali/RawBox;"
        }
    .end annotation
    new-instance v0, Lt/smali/RawBox;
    invoke-direct {v0, p0}, Lt/smali/RawBox;-><init>(Ljava/util/List;)V
    return-object v0
.end method
