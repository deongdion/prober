# An inherited field set before the superclass constructor, referenced through the
# subclass as compilers write it: the call stays.
.class public Lt/smali/Inh2;
.super Lt/smali/QBase;
.method public constructor <init>(II)V
    .registers 3
    iput p1, p0, Lt/smali/Inh2;->n:I
    invoke-direct {p0, p2}, Lt/smali/QBase;-><init>(I)V
    return-void
.end method
