.class public Lt/smali/ThisMoved;
.super Ljava/lang/Object;
.source ""

# `this` through a move, and its register holding another value.

.method public constructor <init>()V
    .registers 2
    move-object v0, p0
    invoke-direct {v0}, Ljava/lang/Object;-><init>()V
    return-void
.end method

.method public other(Lt/smali/ThisMoved;)Ljava/lang/String;
    .registers 3
    move-object p0, p1
    invoke-super {p0}, Ljava/lang/Object;->toString()Ljava/lang/String;
    move-result-object v0
    return-object v0
.end method
