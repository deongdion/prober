# (review 189) BrD1M declares g(Object) twice by return type: the walk stops there (no signature): BrD1M<String> stays.
.class public Lt/smali/BrD1P;
.super Lt/smali/BrD1M;
.annotation system Ldalvik/annotation/Signature;
    value = { "Lt/smali/BrD1M<", "Ljava/lang/String;", ">;" }
.end annotation
.method public constructor <init>()V
    .registers 1
    invoke-direct {p0}, Lt/smali/BrD1M;-><init>()V
    return-void
.end method
.method public bridge synthetic g(Ljava/lang/Object;)V
    .registers 2
    invoke-super {p0, p1}, Lt/smali/BrD1M;->g(Ljava/lang/Object;)V
    return-void
.end method
