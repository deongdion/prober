# A class with an inner class of no InnerClass annotation (BareOut$In): its outer
# instance left implicit, so not static (made from a static method too: with an outer
# instance all the same).
.class public Lt/smali/BareOut;
.super Ljava/lang/Object;

.field public n:I

.method public constructor <init>()V
    .registers 1
    invoke-direct {p0}, Ljava/lang/Object;-><init>()V
    return-void
.end method

.method public static mk(Lt/smali/BareOut;)Ljava/lang/Object;
    .registers 2
    new-instance v0, Lt/smali/BareOut$In;
    invoke-direct {v0, p0}, Lt/smali/BareOut$In;-><init>(Lt/smali/BareOut;)V
    return-object v0
.end method
