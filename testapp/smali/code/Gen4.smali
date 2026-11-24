# Its own type variable named as the enclosing method's: kept in the superclass given.
.class final Lt/smali/Gen$4;
.super Lt/smali/GsupLambda;
.implements Lt/smali/GsupF0;
.annotation system Ldalvik/annotation/Signature;
    value = {
        "<R:",
        "Ljava/lang/Object;",
        ">",
        "Lt/smali/GsupLambda;",
        "Lt/smali/GsupF0<",
        "TR;",
        ">;"
    }
.end annotation
.annotation system Ldalvik/annotation/EnclosingMethod;
    value = Lt/smali/Gen;->make()Ljava/lang/Object;
.end annotation
.annotation system Ldalvik/annotation/InnerClass;
    accessFlags = 0x18
    name = null
.end annotation
.method constructor <init>()V
    .registers 1
    invoke-direct {p0}, Lt/smali/GsupLambda;-><init>()V
    return-void
.end method
