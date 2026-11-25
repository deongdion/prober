# `null` to overloads taking member classes (restructure mode): cast only to a type
# the calling class can name.
.class public Lt/smali/NullAcc;
.super Ljava/lang/Object;
.annotation system Ldalvik/annotation/MemberClasses;
    value = { Lt/smali/NullAcc$Priv;, Lt/smali/NullAcc$Pub; }
.end annotation

.method public constructor <init>()V
    .registers 1
    invoke-direct {p0}, Ljava/lang/Object;-><init>()V
    return-void
.end method

.method public static m(Lt/smali/NullAcc$Priv;)I
    .registers 2
    const/4 v0, 0x1
    return v0
.end method

.method public static m(I)I
    .registers 2
    const/4 v0, 0x2
    return v0
.end method

.method public static n(Lt/smali/NullAcc$Pub;)I
    .registers 2
    const/4 v0, 0x3
    return v0
.end method

.method public static n(I)I
    .registers 2
    const/4 v0, 0x4
    return v0
.end method

.method public static d(Lt/smali/NullAcc$Priv$Deep;)I
    .registers 2
    const/4 v0, 0x7
    return v0
.end method

.method public static d(I)I
    .registers 2
    const/4 v0, 0x6
    return v0
.end method
