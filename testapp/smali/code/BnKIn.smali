.class Lt/smali/BnK$In;
.super Ljava/lang/Object;

.annotation system Ldalvik/annotation/EnclosingClass;
    value = Lt/smali/BnK;
.end annotation

.annotation system Ldalvik/annotation/InnerClass;
    accessFlags = 0x0
    name = "In"
.end annotation

.method constructor <init>()V
    .registers 1
    invoke-direct {p0}, Ljava/lang/Object;-><init>()V
    return-void
.end method

.method mkX()Ljava/lang/Object;
    .registers 2
    new-instance v0, Lt/smali/BnK$X;
    invoke-direct {v0}, Lt/smali/BnK$X;-><init>()V
    return-object v0
.end method
