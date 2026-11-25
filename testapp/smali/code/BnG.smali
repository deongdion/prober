# A generic class whose class nested by name alone (BnG$X) names its type variable in
# signatures: not static (it could not name T then).
.class public Lt/smali/BnG;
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
    new-instance v0, Lt/smali/BnG$X;
    invoke-direct {v0}, Lt/smali/BnG$X;-><init>()V
    return-object v0
.end method
