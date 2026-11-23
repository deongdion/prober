# A class with finalize() over a quiet superclass constructor: the call stays.
.class public Lt/smali/Fq;
.super Lt/smali/QBase;
.field final o:Ljava/lang/Object;
.method public constructor <init>(Ljava/lang/Object;I)V
    .registers 3
    iput-object p1, p0, Lt/smali/Fq;->o:Ljava/lang/Object;
    invoke-direct {p0, p2}, Lt/smali/QBase;-><init>(I)V
    return-void
.end method
.method protected finalize()V
    .registers 1
    return-void
.end method
