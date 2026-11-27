# Methods differing in return type only, and fields in type only: Java takes one of each
# name, so the others are renamed, and their uses name them so. With the lookup work out,
# a use names the dex's name, noted as such.
.class public Lt/smali/RenOut;
.super Ljava/lang/Object;
.field public static f:I
.field public static f:Ljava/lang/String;
.method public constructor <init>()V
    .registers 1
    invoke-direct {p0}, Ljava/lang/Object;-><init>()V
    return-void
.end method
.method public static m()I
    .registers 1
    const/4 v0, 0x0
    return v0
.end method
.method public static m()Ljava/lang/String;
    .registers 1
    const/4 v0, 0x0
    return-object v0
.end method
.method public static use()V
    .registers 1
    invoke-static {}, Lt/smali/RenOut;->m()I
    invoke-static {}, Lt/smali/RenOut;->m()Ljava/lang/String;
    sget v0, Lt/smali/RenOut;->f:I
    sget-object v0, Lt/smali/RenOut;->f:Ljava/lang/String;
    return-void
.end method
