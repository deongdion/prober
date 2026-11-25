# A generic class whose class nested by name alone (BnN$X) has none, but a class within
# it (BnN$X$Y) names T: not static.
.class public Lt/smali/BnN;
.super Ljava/lang/Object;
.annotation system Ldalvik/annotation/Signature;
    value = { "<T:", "Ljava/lang/Object;", ">", "Ljava/lang/Object;" }
.end annotation
.field public t:Ljava/lang/Object;
.annotation system Ldalvik/annotation/Signature;
    value = { "TT;" }
.end annotation
.end field
.method public constructor <init>()V
    .registers 1
    invoke-direct {p0}, Ljava/lang/Object;-><init>()V
    return-void
.end method
.method public mk()Ljava/lang/Object;
    .registers 2
    new-instance v0, Lt/smali/BnN$X;
    invoke-direct {v0}, Lt/smali/BnN$X;-><init>()V
    return-object v0
.end method
