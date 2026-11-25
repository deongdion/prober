# A generic class whose class nested by name alone (BnW$X) names T, made in a
# subclass (BnWSub): as declared (review 182).
.class public Lt/smali/BnW;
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
