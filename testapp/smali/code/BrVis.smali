# (review 186) A visibility bridge (invoke-super, same descriptor) clashes with no type argument: BrVBase<String> stays, BrVI is written raw.
.class public Lt/smali/BrVis;
.super Lt/smali/BrVBase;
.implements Lt/smali/BrVI;
.annotation system Ldalvik/annotation/Signature;
    value = {"Lt/smali/BrVBase<", "Ljava/lang/String;", ">;", "Lt/smali/BrVI<", "Ljava/lang/String;", ">;"}
.end annotation
.method public constructor <init>()V
    .registers 1
    invoke-direct {p0}, Lt/smali/BrVBase;-><init>()V
    return-void
.end method
.method public bridge synthetic clear()V
    .registers 1
    invoke-super {p0}, Lt/smali/BrVBase;->clear()V
    return-void
.end method
.method public put(Ljava/util/List;)V
    .registers 2
    .annotation system Ldalvik/annotation/Signature;
        value = {"(Ljava/util/List<", "Ljava/lang/String;", ">;)V"}
    .end annotation
    return-void
.end method
.method public accept(Ljava/lang/String;)V
    .registers 2
    return-void
.end method
.method public bridge synthetic accept(Ljava/lang/Object;)Ljava/lang/Object;
    .registers 3
    check-cast p1, Ljava/lang/String;
    invoke-virtual {p0, p1}, Lt/smali/BrVis;->accept(Ljava/lang/String;)V
    const/4 v0, 0
    return-object v0
.end method
