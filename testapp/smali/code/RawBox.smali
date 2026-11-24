# A class whose constructor takes a parameterized list, for RawUse.box.
.class public Lt/smali/RawBox;
.super Ljava/lang/Object;
.method public constructor <init>(Ljava/util/List;)V
    .registers 2
    .annotation system Ldalvik/annotation/Signature;
        value = {
            "(",
            "Ljava/util/List<",
            "Ljava/lang/String;",
            ">;)V"
        }
    .end annotation
    invoke-direct {p0}, Ljava/lang/Object;-><init>()V
    return-void
.end method
.method public constructor <init>(Ljava/util/List;I)V
    .registers 3
    .annotation system Ldalvik/annotation/Signature;
        value = {
            "(",
            "Ljava/util/List<",
            "+",
            "Ljava/lang/String;",
            ">;I)V"
        }
    .end annotation
    invoke-direct {p0, p1}, Lt/smali/RawBox;-><init>(Ljava/util/List;)V
    return-void
.end method
