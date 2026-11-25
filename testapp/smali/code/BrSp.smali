# Calls super.f(Object) from f(String): another descriptor, counted (raw).
.class public Lt/smali/BrSp;
.super Lt/smali/BrSA;
.annotation system Ldalvik/annotation/Signature;
    value = { "Lt/smali/BrSA<", "Ljava/lang/String;", ">;" }
.end annotation
.method public constructor <init>()V
    .registers 1
    invoke-direct {p0}, Lt/smali/BrSA;-><init>()V
    return-void
.end method
.method public bridge synthetic f(Ljava/lang/String;)V
    .registers 3
    invoke-super {p0, p1}, Lt/smali/BrSA;->f(Ljava/lang/Object;)V
    return-void
.end method
