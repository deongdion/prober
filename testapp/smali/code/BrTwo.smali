# (review 185) A bridge would still clash with BrTB<String> (put(List<String>) overrides through it): nothing raw.
.class public Lt/smali/BrTwo;
.super Ljava/lang/Object;
.implements Lt/smali/BrTA;
.implements Lt/smali/BrTB;
.annotation system Ldalvik/annotation/Signature;
    value = { "Ljava/lang/Object;", "Lt/smali/BrTA<", "Ljava/lang/String;", ">;", "Lt/smali/BrTB<", "Ljava/lang/String;", ">;" }
.end annotation
.method public constructor <init>()V
    .registers 1
    invoke-direct {p0}, Ljava/lang/Object;-><init>()V
    return-void
.end method
.method public apply(Ljava/lang/String;)Ljava/lang/Object;
    .registers 2
    return-object p1
.end method
.method public conv(Ljava/lang/String;)V
    .registers 2
    return-void
.end method
.method public put(Ljava/util/List;)V
    .registers 2
    .annotation system Ldalvik/annotation/Signature;
        value = { "(", "Ljava/util/List<", "Ljava/lang/String;", ">;)V" }
    .end annotation
    return-void
.end method
.method public bridge synthetic apply(Ljava/lang/Object;)Ljava/lang/Object;
    .registers 2
    check-cast p1, Ljava/lang/String;
    invoke-virtual {p0, p1}, Lt/smali/BrTwo;->apply(Ljava/lang/String;)Ljava/lang/Object;
    move-result-object p1
    return-object p1
.end method
.method public bridge synthetic conv(Ljava/lang/Object;)Ljava/lang/Object;
    .registers 3
    check-cast p1, Ljava/lang/String;
    invoke-virtual {p0, p1}, Lt/smali/BrTwo;->conv(Ljava/lang/String;)V
    const/4 v0, 0
    invoke-static {v0}, Ljava/lang/Integer;->valueOf(I)Ljava/lang/Integer;
    move-result-object v0
    return-object v0
.end method
