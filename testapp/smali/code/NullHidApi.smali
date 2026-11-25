# Public overloads, one taking a class only its package can name.
.class public Lt/smali/other/NullHidApi;
.super Ljava/lang/Object;

.method public constructor <init>()V
    .registers 1
    invoke-direct {p0}, Ljava/lang/Object;-><init>()V
    return-void
.end method

.method public static h(Lt/smali/other/NullHid;)I
    .registers 2
    const/4 v0, 0x5
    return v0
.end method

.method public static h(I)I
    .registers 2
    const/4 v0, 0x6
    return v0
.end method
