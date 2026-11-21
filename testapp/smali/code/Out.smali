# The outer class of the inner class cases.
.class public Lt/smali/Out;
.super Ljava/lang/Object;

.method public constructor <init>()V
    .registers 1
    invoke-direct {p0}, Ljava/lang/Object;-><init>()V
    return-void
.end method

.method size()I
    .registers 2
    const/4 v0, 3
    return v0
.end method

.method make()Ljava/lang/Object;
    .registers 4
    new-instance v0, Lt/smali/Out$A;
    invoke-direct {v0, p0}, Lt/smali/Out$A;-><init>(Lt/smali/Out;)V
    new-instance v0, Lt/smali/Out$G;
    invoke-direct {v0, p0}, Lt/smali/Out$G;-><init>(Lt/smali/Out;)V
    const/4 v1, 0
    new-instance v0, Lt/smali/Out$N;
    invoke-direct {v0, v1}, Lt/smali/Out$N;-><init>(Lt/smali/Out;)V
    move-object v2, v1
    new-instance v0, Lt/smali/Out$C;
    invoke-direct {v0, v2}, Lt/smali/Out$C;-><init>(Lt/smali/Out;)V
    return-object v0
.end method

.method static peekX(Lt/smali/Out$X;)Ljava/lang/Object;
    .registers 2
    iget-object v0, p0, Lt/smali/Out$X;->this$0:Lt/smali/Out;
    return-object v0
.end method
