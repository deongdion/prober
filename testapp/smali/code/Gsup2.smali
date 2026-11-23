# The superclass's arguments found name a type variable out of scope: written raw, the
# rest of the signature kept.
.class public Lt/smali/Gsup2;
.super Lt/smali/GsupLambda;
.implements Lt/smali/GsupF1;
.annotation system Ldalvik/annotation/Signature;
    value = {
        "Lt/smali/GsupLambda;",
        "Lt/smali/GsupF1<",
        "Ljava/lang/String;",
        ">;"
    }
.end annotation
.method public constructor <init>()V
    .registers 1
    invoke-direct {p0}, Lt/smali/GsupLambda;-><init>()V
    return-void
.end method
.method public get()Ljava/lang/Object;
    .registers 2
    const-string v0, "g"
    return-object v0
.end method
.method public put(Ljava/lang/Object;)V
    .registers 2
    return-void
.end method
