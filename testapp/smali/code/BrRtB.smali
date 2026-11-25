# (review 188) The walk skips BrRtM's f(Object) returning int (another kind of return):
# BrRtB declares f(T) with a signature, so BrRtP's bridge counts (raw).
.class public Lt/smali/BrRtB;
.super Ljava/lang/Object;
.annotation system Ldalvik/annotation/Signature;
    value = { "<T:", "Ljava/lang/Object;", ">", "Ljava/lang/Object;" }
.end annotation
.method public constructor <init>()V
    .registers 1
    invoke-direct {p0}, Ljava/lang/Object;-><init>()V
    return-void
.end method
.method public f(Ljava/lang/Object;)V
    .annotation system Ldalvik/annotation/Signature;
        value = { "(TT;)V" }
    .end annotation
    .registers 2
    return-void
.end method
