# Makes BareMk$X from an instance method of another class (whose name only starts as
# BareMk's): no BareMk at hand, so BareMk$X is written static.
.class public Lt/smali/BareMkUse;
.super Ljava/lang/Object;

.method public constructor <init>()V
    .registers 1
    invoke-direct {p0}, Ljava/lang/Object;-><init>()V
    return-void
.end method

.method public mk()Ljava/lang/Object;
    .registers 2
    new-instance v0, Lt/smali/BareMk$X;
    invoke-direct {v0}, Lt/smali/BareMk$X;-><init>()V
    return-object v0
.end method
