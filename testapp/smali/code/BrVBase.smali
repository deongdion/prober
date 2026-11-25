.class abstract Lt/smali/BrVBase;
.super Ljava/lang/Object;
.annotation system Ldalvik/annotation/Signature;
    value = {"<T:", "Ljava/lang/Object;", ">", "Ljava/lang/Object;"}
.end annotation
.field val:Ljava/lang/Object;
.annotation system Ldalvik/annotation/Signature;
    value = {"TT;"}
.end annotation
.end field
.method constructor <init>()V
    .registers 1
    invoke-direct {p0}, Ljava/lang/Object;-><init>()V
    return-void
.end method
.method public get()Ljava/lang/Object;
    .registers 2
    .annotation system Ldalvik/annotation/Signature;
        value = {"()TT;"}
    .end annotation
    iget-object v0, p0, Lt/smali/BrVBase;->val:Ljava/lang/Object;
    return-object v0
.end method
.method public clear()V
    .registers 2
    const/4 v0, 0
    iput-object v0, p0, Lt/smali/BrVBase;->val:Ljava/lang/Object;
    return-void
.end method
.method public put(Ljava/util/List;)V
    .registers 2
    .annotation system Ldalvik/annotation/Signature;
        value = {"(Ljava/util/List<", "TT;", ">;)V"}
    .end annotation
    return-void
.end method
