# A field set before this(): the other constructor sets it again, so the call stays.
.class public Lt/smali/Dl;
.super Ljava/lang/Object;
.field a:I
.method public constructor <init>()V
    .registers 2
    invoke-direct {p0}, Ljava/lang/Object;-><init>()V
    const/4 v0, 0x5
    iput v0, p0, Lt/smali/Dl;->a:I
    return-void
.end method
.method public constructor <init>(I)V
    .registers 2
    iput p1, p0, Lt/smali/Dl;->a:I
    invoke-direct {p0}, Lt/smali/Dl;-><init>()V
    return-void
.end method
