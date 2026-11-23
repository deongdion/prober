# A constructor's parameter of a type bounded by its own class (as a compiler writes
# for one handed on): its descriptor's type; another method keeps the generic one.
.class public Lt/smali/Wc;
.super Ljava/lang/Object;
.field public o:Ljava/util/List;
.method public constructor <init>(Ljava/util/List;)V
    .registers 2
    .annotation system Ldalvik/annotation/Signature;
        value = {
            "(",
            "Ljava/util/List<",
            "-",
            "Lt/smali/Wc;",
            ">;)V"
        }
    .end annotation
    invoke-direct {p0}, Ljava/lang/Object;-><init>()V
    iput-object p1, p0, Lt/smali/Wc;->o:Ljava/util/List;
    return-void
.end method
.method public static m(Ljava/util/List;)V
    .registers 1
    .annotation system Ldalvik/annotation/Signature;
        value = {
            "(",
            "Ljava/util/List<",
            "-",
            "Lt/smali/Wc;",
            ">;)V"
        }
    .end annotation
    return-void
.end method
