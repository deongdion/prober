# A default argument chosen by a bit of a mask, as Kotlin writes them: chosen in the call.
.class public Lt/smali/Dfa;
.super Ljava/lang/Object;
.field n:I
.method public constructor <init>(I)V
    .registers 2
    invoke-direct {p0}, Ljava/lang/Object;-><init>()V
    iput p1, p0, Lt/smali/Dfa;->n:I
    return-void
.end method
.method public synthetic constructor <init>(IILjava/lang/Object;)V
    .registers 5
    and-int/lit8 v0, p2, 0x1
    if-eqz v0, :keep
    const/4 p1, 0x7
    :keep
    move-object v1, p0
    invoke-direct {p0, p1}, Lt/smali/Dfa;-><init>(I)V
    return-void
.end method
