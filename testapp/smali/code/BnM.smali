# A generic class whose class nested by name alone (BnM$X) names T only in a method's
# parameter, as an array's element type: as declared.
.class public Lt/smali/BnM;
.super Ljava/lang/Object;

.annotation system Ldalvik/annotation/Signature;
    value = { "<T:", "Ljava/lang/Object;", ">", "Ljava/lang/Object;" }
.end annotation

.method public constructor <init>()V
    .registers 1
    invoke-direct {p0}, Ljava/lang/Object;-><init>()V
    return-void
.end method
