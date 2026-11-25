# take(S) overrides through BrFn: raw BrFn would clash with it, so as declared.
.class public Lt/smali/BrSig;
.super Ljava/lang/Object;
.implements Lt/smali/BrFn;

.annotation system Ldalvik/annotation/Signature;
    value = { "<S:", "Ljava/lang/Object;", ">", "Ljava/lang/Object;", "Lt/smali/BrFn<", "TS;", "Ljava/lang/Integer;", ">;" }
.end annotation
.method public constructor <init>()V
    .registers 1
    invoke-direct {p0}, Ljava/lang/Object;-><init>()V
    return-void
.end method
.method public apply(Ljava/lang/String;)V
    .registers 2
    return-void
.end method
.method public take(Ljava/lang/Object;)V
    .annotation system Ldalvik/annotation/Signature;
        value = { "(TS;)V" }
    .end annotation
    .registers 2
    return-void
.end method
.method public bridge synthetic apply(Ljava/lang/Object;)Ljava/lang/Object;
    .registers 3
    check-cast p1, Ljava/lang/String;
    invoke-virtual {p0, p1}, Lt/smali/BrSig;->apply(Ljava/lang/String;)V
    const/4 v0, 0
    invoke-static {v0}, Ljava/lang/Integer;->valueOf(I)Ljava/lang/Integer;
    move-result-object v0
    return-object v0
.end method
