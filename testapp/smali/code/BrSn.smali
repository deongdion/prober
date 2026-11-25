# Makes another call besides super.f: counted (raw).
.class public Lt/smali/BrSn;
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
    const/4 v0, 0
    invoke-static {v0}, Ljava/lang/Integer;->valueOf(I)Ljava/lang/Integer;
    invoke-super {p0, p1}, Lt/smali/BrSA;->f(Ljava/lang/Object;)V
    return-void
.end method
