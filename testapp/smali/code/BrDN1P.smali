# (review 191) BrDN1M's instance declarations of g(Object) decide by their kinds of return type.
.class public Lt/smali/BrDN1P;
.super Lt/smali/BrDN1M;
.annotation system Ldalvik/annotation/Signature;
    value = { "Lt/smali/BrDN1M<", "Ljava/lang/String;", ">;" }
.end annotation
.method public constructor <init>()V
    .registers 1
    invoke-direct {p0}, Lt/smali/BrDN1M;-><init>()V
    return-void
.end method
.method public bridge synthetic g(Ljava/lang/Object;)Ljava/lang/Object;
    .registers 3
    invoke-super {p0, p1}, Lt/smali/BrDN1M;->g(Ljava/lang/Object;)Ljava/lang/Object;
    move-result-object v0
    return-object v0
.end method
