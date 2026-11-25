# (review 191) BrDV1M's instance declarations of g(Object) decide by their kinds of return type.
.class public Lt/smali/BrDV1P;
.super Lt/smali/BrDV1M;
.annotation system Ldalvik/annotation/Signature;
    value = { "Lt/smali/BrDV1M<", "Ljava/lang/String;", ">;" }
.end annotation
.method public constructor <init>()V
    .registers 1
    invoke-direct {p0}, Lt/smali/BrDV1M;-><init>()V
    return-void
.end method
.method public bridge synthetic g(Ljava/lang/Object;)V
    .registers 3
    invoke-super {p0, p1}, Lt/smali/BrDV1M;->g(Ljava/lang/Object;)V
    return-void
.end method
