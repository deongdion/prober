# A generic method making a local class whose members use the method's type variable,
# which Java does not see where the class is written: written erased (raw for a field
# or constructor, the bound in a method).
.class public Lt/smali/Gen;
.super Ljava/lang/Object;
.annotation system Ldalvik/annotation/MemberClasses;
    value = { Lt/smali/Gen$1;, Lt/smali/Gen$2;, Lt/smali/Gen$3;, Lt/smali/Gen$4; }
.end annotation
.method public static run(Ljava/util/List;)Ljava/lang/Object;
    .registers 2
    .annotation system Ldalvik/annotation/Signature;
        value = {
            "<R:",
            "Ljava/lang/Object;",
            ">(",
            "Ljava/util/List<",
            "TR;",
            ">;)",
            "Ljava/lang/Object;"
        }
    .end annotation
    new-instance v0, Lt/smali/Gen$1;
    invoke-direct {v0, p0}, Lt/smali/Gen$1;-><init>(Ljava/util/List;)V
    return-object v0
.end method
.method public static make()Ljava/lang/Object;
    .registers 1
    .annotation system Ldalvik/annotation/Signature;
        value = {
            "<R:",
            "Ljava/lang/Object;",
            ">()",
            "Ljava/lang/Object;"
        }
    .end annotation
    new-instance v0, Lt/smali/Gen$2;
    invoke-direct {v0}, Lt/smali/Gen$2;-><init>()V
    return-object v0
.end method
