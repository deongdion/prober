# BrSub inherits BrFn<String, Integer> too: Java takes one set of arguments, so as declared.
.class public Lt/smali/BrBoth;
.super Ljava/lang/Object;
.implements Lt/smali/BrFn;
.implements Lt/smali/BrSub;
.annotation system Ldalvik/annotation/Signature;
    value = { "Ljava/lang/Object;", "Lt/smali/BrFn<", "Ljava/lang/String;", "Ljava/lang/Integer;", ">;", "Lt/smali/BrSub;" }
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

    .registers 2
    return-void
.end method
.method public bridge synthetic apply(Ljava/lang/Object;)Ljava/lang/Object;
    .registers 3
    check-cast p1, Ljava/lang/String;
    invoke-virtual {p0, p1}, Lt/smali/BrBoth;->apply(Ljava/lang/String;)V
    const/4 v0, 0
    invoke-static {v0}, Ljava/lang/Integer;->valueOf(I)Ljava/lang/Integer;
    move-result-object v0
    return-object v0
.end method
