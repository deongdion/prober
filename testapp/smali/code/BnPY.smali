.class  Lt/smali/BnP$Y;
.super Ljava/lang/Object;
.annotation system Ldalvik/annotation/EnclosingClass;
    value = Lt/smali/BnP;
.end annotation
.annotation system Ldalvik/annotation/InnerClass;
    accessFlags = 0x8
    name = "Y"
.end annotation
.method public constructor <init>()V
    .registers 1
    invoke-direct {p0}, Ljava/lang/Object;-><init>()V
    return-void
.end method
.method public  mkX()Ljava/lang/Object;
    .registers 2
    new-instance v0, Lt/smali/BnP$X;
    invoke-direct {v0}, Lt/smali/BnP$X;-><init>()V
    return-object v0
.end method
