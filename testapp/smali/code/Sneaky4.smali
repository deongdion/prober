# An unknown class declared thrown: may cover it, left; an app exception class written
# under another name (`do`): found by its raw name.
.class public Lt/smali/Sneaky4;
.super Ljava/lang/Object;
.method public static unknown(Ljava/lang/Throwable;)V
    .registers 1
    .annotation system Ldalvik/annotation/Throws;
        value = {
            Lt/nowhere/Gone;
        }
    .end annotation
    throw p0
.end method
.method public static renamed(Lt/smali/do;)V
    .registers 1
    throw p0
.end method
