# A local class of a generic method with a raw generic superclass beside an interface
# given the method's type variable: both written with it erased.
.class final Lt/smali/Gen$3;
.super Lt/smali/GsupLambda;
.implements Lt/smali/GsupF0;
.annotation system Ldalvik/annotation/Signature;
    value = {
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
