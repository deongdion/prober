# (review 190) BrDS1M declares g(Object) twice by return type, the one kept private or static: the walk stops there: BrDS1M<String> stays.
.class public Lt/smali/BrDS1P;
.super Lt/smali/BrDS1M;
.annotation system Ldalvik/annotation/Signature;
    value = { "Lt/smali/BrDS1M<", "Ljava/lang/String;", ">;" }
.end annotation
.method public constructor <init>()V
    .registers 1
    invoke-direct {p0}, Lt/smali/BrDS1M;-><init>()V
    return-void
.end method
.method public bridge synthetic g(Ljava/lang/Object;)V
    .registers 2
    invoke-super {p0, p1}, Lt/smali/BrDS1M;->g(Ljava/lang/Object;)V
    return-void
.end method
