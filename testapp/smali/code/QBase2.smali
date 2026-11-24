# A constructor that only calls Object's: nothing sees `this`.
.class public Lt/smali/QBase2;
.super Ljava/lang/Object;
.method public constructor <init>()V
    .registers 1
    invoke-direct {p0}, Ljava/lang/Object;-><init>()V
    return-void
.end method
.method public constructor <init>(I)V
    .registers 2
    invoke-direct {p0}, Ljava/lang/Object;-><init>()V
    return-void
.end method
.method public static f(I)I
    .registers 1
    return p0
.end method
