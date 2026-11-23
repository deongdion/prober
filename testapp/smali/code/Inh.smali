# A superclass's field set before its constructor (which sets it again): the call stays.
.class public Lt/smali/Inh;
.super Lt/smali/QBase;
.method public constructor <init>(II)V
    .registers 3
    iput p1, p0, Lt/smali/QBase;->n:I
    invoke-direct {p0, p2}, Lt/smali/QBase;-><init>(I)V
    return-void
.end method
