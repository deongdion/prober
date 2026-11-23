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
.method public get()Ljava/lang/String;
    .registers 2
    const-string v0, "g"
    return-object v0
.end method
.method public bridge synthetic get()Ljava/lang/Object;
    .registers 2
    invoke-virtual {p0}, Lt/smali/Gsup;->get()Ljava/lang/String;
    move-result-object v0
    return-object v0
.end method
.method public put(Ljava/lang/String;)V
    .registers 2
    return-void
.end method
.method public bridge synthetic put(Ljava/lang/Object;)V
    .registers 2
    check-cast p1, Ljava/lang/String;
    invoke-virtual {p0, p1}, Lt/smali/Gsup;->put(Ljava/lang/String;)V
    return-void
.end method
