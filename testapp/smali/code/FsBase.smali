# A quiet constructor in a class with finalize().
.class public Lt/smali/FsBase;
.super Ljava/lang/Object;
.method public constructor <init>(I)V
    .registers 2
    invoke-direct {p0}, Ljava/lang/Object;-><init>()V
    return-void
.end method
.method protected finalize()V
    .registers 1
    return-void
.end method
