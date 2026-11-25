# Made with invoke-direct/range from a static method: static.
.class public Lt/smali/BnQ;
.super Ljava/lang/Object;
.method public constructor <init>()V
    .registers 1
    invoke-direct {p0}, Ljava/lang/Object;-><init>()V
    return-void
.end method
.method public static mk()Ljava/lang/Object;
    .registers 2
    new-instance v1, Lt/smali/BnQ$X;
    invoke-direct/range {v1 .. v1}, Lt/smali/BnQ$X;-><init>()V
    return-object v1
.end method
