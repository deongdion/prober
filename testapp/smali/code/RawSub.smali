# A constructor passing a parameter of a wildcard type to its superclass's constructor
# (and RawBox's second constructor to its first): on the called constructor's type.
.class public Lt/smali/RawSub;
.super Lt/smali/RawBox;
.method public constructor <init>(Ljava/util/List;)V
    .registers 2
    .annotation system Ldalvik/annotation/Signature;
        value = {
            "(",
            "Ljava/util/List<",
            "+",
            "Ljava/lang/String;",
            ">;)V"
        }
    .end annotation
    invoke-direct {p0, p1}, Lt/smali/RawBox;-><init>(Ljava/util/List;)V
    return-void
.end method
