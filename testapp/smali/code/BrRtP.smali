.class public Lt/smali/BrRtP;
.super Lt/smali/BrRtM;
.annotation system Ldalvik/annotation/Signature;
    value = { "Lt/smali/BrRtM<", "Ljava/lang/String;", ">;" }
.end annotation
.method public constructor <init>()V
    .registers 1
    invoke-direct {p0}, Lt/smali/BrRtM;-><init>()V
    return-void
.end method
.method public bridge synthetic f(Ljava/lang/Object;)V
    .registers 2
    invoke-super {p0, p1}, Lt/smali/BrRtM;->f(Ljava/lang/Object;)V
    return-void
.end method
