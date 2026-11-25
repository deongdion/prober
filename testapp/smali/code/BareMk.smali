# Classes nested by name alone (no InnerClass), taking no outer instance: BareMk$S made
# from a static method, so written static; BareMk$I made only from an instance method of
# BareMk, so as declared.
.class public Lt/smali/BareMk;
.super Ljava/lang/Object;

.method public constructor <init>()V
    .registers 1
    invoke-direct {p0}, Ljava/lang/Object;-><init>()V
    return-void
.end method

.method public static mk()Ljava/lang/Object;
    .registers 1
    new-instance v0, Lt/smali/BareMk$S;
    invoke-direct {v0}, Lt/smali/BareMk$S;-><init>()V
    return-object v0
.end method

.method public mkI()Ljava/lang/Object;
    .registers 2
    new-instance v0, Lt/smali/BareMk$I;
    invoke-direct {v0}, Lt/smali/BareMk$I;-><init>()V
    return-object v0
.end method
