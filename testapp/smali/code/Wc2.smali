# Two constructors of one parameter: the one bounded by its own class keeps its generic
# type (a raw one could make a call match both).
.class public Lt/smali/Wc2;
.super Ljava/lang/Object;
.method public constructor <init>(Ljava/util/List;)V
    .registers 2
    .annotation system Ldalvik/annotation/Signature;
        value = {
            "(",
            "Ljava/util/List<",
            "-",
            "Lt/smali/Wc2;",
            ">;)V"
        }
    .end annotation
    invoke-direct {p0}, Ljava/lang/Object;-><init>()V
    return-void
.end method
.method public constructor <init>(Ljava/util/Collection;)V
    .registers 2
    invoke-direct {p0}, Ljava/lang/Object;-><init>()V
    return-void
.end method
