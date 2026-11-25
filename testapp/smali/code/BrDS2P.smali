# (review 190) BrDS2M declares g(Object) twice by return type, the one kept private or static: the walk stops there: BrDS2M<String> stays.
.class public Lt/smali/BrDS2P;
.super Lt/smali/BrDS2M;
.annotation system Ldalvik/annotation/Signature;
    value = { "Lt/smali/BrDS2M<", "Ljava/lang/String;", ">;" }
.end annotation
.method public constructor <init>()V
    .registers 1
    invoke-direct {p0}, Lt/smali/BrDS2M;-><init>()V
    return-void
.end method
.method public bridge synthetic g(Ljava/lang/Object;)V
    .registers 2
    invoke-super {p0, p1}, Lt/smali/BrDS2M;->g(Ljava/lang/Object;)V
    return-void
.end method
