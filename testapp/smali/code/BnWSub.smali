.class public Lt/smali/BnWSub;
.super Lt/smali/BnW;
.method public constructor <init>()V
    .registers 1
    invoke-direct {p0}, Lt/smali/BnW;-><init>()V
    return-void
.end method
.method public mk()Ljava/lang/Object;
    .registers 2
    new-instance v0, Lt/smali/BnW$X;
    invoke-direct {v0}, Lt/smali/BnW$X;-><init>()V
    return-object v0
.end method
