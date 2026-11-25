# Both supertypes share BrRoot: written raw together.
.class public final Lt/smali/BrKL;
.super Lt/smali/BrK;
.implements Lt/smali/BrFk;
.annotation system Ldalvik/annotation/Signature;
    value = { "Lt/smali/BrK<", "Ljava/lang/Integer;", ">;", "Lt/smali/BrFk<", "Ljava/lang/String;", "Ljava/lang/Integer;", ">;" }
.end annotation
.method public constructor <init>()V
    .registers 1
    invoke-direct {p0}, Lt/smali/BrK;-><init>()V
    return-void
.end method
.method public final apply(Ljava/lang/String;)V
    .registers 2
    return-void
.end method
.method public bridge synthetic apply(Ljava/lang/Object;)Ljava/lang/Object;
    .registers 3
    check-cast p1, Ljava/lang/String;
    invoke-virtual {p0, p1}, Lt/smali/BrKL;->apply(Ljava/lang/String;)V
    const/4 v0, 0
    invoke-static {v0}, Ljava/lang/Integer;->valueOf(I)Ljava/lang/Integer;
    move-result-object v0
    return-object v0
.end method
