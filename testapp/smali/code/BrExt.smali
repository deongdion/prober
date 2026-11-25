.class public Lt/smali/BrExt;
.super Lt/smali/BrBase;
.annotation system Ldalvik/annotation/Signature;
    value = { "Lt/smali/BrBase<", "Ljava/lang/String;", "Ljava/lang/Integer;", ">;" }
.end annotation
.method public constructor <init>()V
    .registers 1
    invoke-direct {p0}, Lt/smali/BrBase;-><init>()V
    return-void
.end method
.method public apply(Ljava/lang/String;)V
    .registers 2
    return-void
.end method
.method public bridge synthetic apply(Ljava/lang/Object;)Ljava/lang/Object;
    .registers 3
    check-cast p1, Ljava/lang/String;
    invoke-virtual {p0, p1}, Lt/smali/BrExt;->apply(Ljava/lang/String;)V
    const/4 v0, 0
    invoke-static {v0}, Ljava/lang/Integer;->valueOf(I)Ljava/lang/Integer;
    move-result-object v0
    return-object v0
.end method
