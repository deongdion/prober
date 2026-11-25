# (review 187) A visibility bridge walked up by descriptor: Mid declares only add(int), G declares add(L) with a signature: both raw.
.class public Lt/smali/BrH1P;
.super Lt/smali/BrH1Mid;
.implements Lt/smali/BrH1Fn;
.annotation system Ldalvik/annotation/Signature;
    value = { "Lt/smali/BrH1Mid<", "Ljava/lang/String;", ">;", "Lt/smali/BrH1Fn<", "Ljava/lang/String;", "Ljava/lang/Integer;", ">;" }
.end annotation
.method public constructor <init>()V
    .registers 1
    invoke-direct {p0}, Lt/smali/BrH1Mid;-><init>()V
    return-void
.end method
.method public bridge synthetic add(Ljava/lang/Object;)V
    .registers 2
    invoke-super {p0, p1}, Lt/smali/BrH1Mid;->add(Ljava/lang/Object;)V
    return-void
.end method
.method public apply(Ljava/lang/String;)Ljava/lang/Integer;
    .registers 3
    const/4 v0, 0
    invoke-static {v0}, Ljava/lang/Integer;->valueOf(I)Ljava/lang/Integer;
    move-result-object v0
    return-object v0
.end method
.method public bridge synthetic apply(Ljava/lang/Object;)Ljava/lang/Object;
    .registers 2
    check-cast p1, Ljava/lang/String;
    invoke-virtual {p0, p1}, Lt/smali/BrH1P;->apply(Ljava/lang/String;)Ljava/lang/Integer;
    move-result-object p1
    return-object p1
.end method
