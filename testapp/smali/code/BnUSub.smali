.class public Lt/smali/BnUSub;
.super Lt/smali/BnU;
.method public constructor <init>()V
    .registers 1
    invoke-direct {p0}, Lt/smali/BnU;-><init>()V
    return-void
.end method
.method public mk()Ljava/lang/Object;
    .registers 2
    new-instance v0, Lt/smali/BnU$X;
    invoke-direct {v0}, Lt/smali/BnU$X;-><init>()V
    return-object v0
.end method
