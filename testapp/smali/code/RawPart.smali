# A parameter of a wildcard type passed to two overloads, `pick(List)` then
# `pick(Object)`: what tells the calls apart needs both, so with the lookup work running
# out between them neither is cast (a cast by the first alone would make the second
# call `pick(List)`).
.class public Lt/smali/RawPart;
.super Ljava/lang/Object;
.method public constructor <init>()V
    .registers 1
    invoke-direct {p0}, Ljava/lang/Object;-><init>()V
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
.method public static both(Ljava/util/List;)V
    .registers 1
    .annotation system Ldalvik/annotation/Signature;
        value = {
            "(",
            "Ljava/util/List<",
            "+",
            "Ljava/lang/String;",
            ">;)V"
        }
    .end annotation
    invoke-static {p0}, Lt/smali/RawPart;->pick(Ljava/util/List;)V
    invoke-static {p0}, Lt/smali/RawPart;->pick(Ljava/lang/Object;)V
    return-void
.end method
