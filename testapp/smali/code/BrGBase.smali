# (review 186) Package-private generic base whose add(L) a public subclass makes visible
# by a bridge of the erased descriptor: that bridge clashes with BrGBase<String>.
.class abstract Lt/smali/BrGBase;
.super Ljava/lang/Object;
.annotation system Ldalvik/annotation/Signature;
    value = { "<L:", "Ljava/lang/Object;", ">", "Ljava/lang/Object;" }
.end annotation
.method constructor <init>()V
    .registers 1
    invoke-direct {p0}, Ljava/lang/Object;-><init>()V
    return-void
.end method
.method public add(Ljava/lang/Object;)V
    .annotation system Ldalvik/annotation/Signature;
        value = { "(TL;)V" }
    .end annotation
    .registers 2
    return-void
.end method
