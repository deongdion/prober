# Casts before calling super.f: counted (raw).
.class public Lt/smali/BrSc;
.super Lt/smali/BrSA;
.annotation system Ldalvik/annotation/Signature;
    value = { "Lt/smali/BrSA<", "Ljava/lang/String;", ">;" }
.end annotation
.method public constructor <init>()V
    .registers 1
    invoke-direct {p0}, Lt/smali/BrSA;-><init>()V
    return-void
.end method
.method public bridge synthetic f(Ljava/lang/Object;)V
    .registers 3
    check-cast p1, Ljava/lang/String;
    invoke-super {p0, p1}, Lt/smali/BrSA;->f(Ljava/lang/Object;)V
    return-void
.end method
