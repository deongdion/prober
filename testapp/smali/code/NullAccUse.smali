# Calls from another class: a private member class of another class and a class of
# another package left bare; a public member class cast to.
.class public Lt/smali/NullAccUse;
.super Ljava/lang/Object;

.method public constructor <init>()V
    .registers 1
    invoke-direct {p0}, Ljava/lang/Object;-><init>()V
    return-void
.end method

.method public static priv()I
    .registers 2
    const/4 v0, 0x0
    invoke-static {v0}, Lt/smali/NullAcc;->m(Lt/smali/NullAcc$Priv;)I
    move-result v1
    return v1
.end method

.method public static pub()I
    .registers 2
    const/4 v0, 0x0
    invoke-static {v0}, Lt/smali/NullAcc;->n(Lt/smali/NullAcc$Pub;)I
    move-result v1
    return v1
.end method

.method public static hid()I
    .registers 2
    const/4 v0, 0x0
    invoke-static {v0}, Lt/smali/other/NullHidApi;->h(Lt/smali/other/NullHid;)I
    move-result v1
    return v1
.end method

.method public static deep()I
    .registers 2
    const/4 v0, 0x0
    invoke-static {v0}, Lt/smali/NullAcc;->d(Lt/smali/NullAcc$Priv$Deep;)I
    move-result v1
    return v1
.end method
