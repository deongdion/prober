# A superclass written raw in the signature though generic, beside an interface sharing
# its supertype `GsupBase<R>`: given the interface's argument.
.class public Lt/smali/Gsup;
.super Lt/smali/GsupLambda;
.implements Lt/smali/GsupF0;
.annotation system Ldalvik/annotation/Signature;
    value = {
        "Lt/smali/GsupLambda;",
        "Lt/smali/GsupF0<",
        "Ljava/lang/String;",
        ">;"
    }
.end annotation
.method public constructor <init>()V
    .registers 1
    invoke-direct {p0}, Lt/smali/GsupLambda;-><init>()V
    return-void
.end method
