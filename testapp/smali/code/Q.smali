# Fields set before a quiet superclass constructor: the call goes first.
.class public Lt/smali/Q;
.super Lt/smali/QBase;
.field final o:Ljava/lang/Object;
.method public constructor <init>(Ljava/lang/Object;I)V
    .registers 3
    iput-object p1, p0, Lt/smali/Q;->o:Ljava/lang/Object;
    invoke-direct {p0, p2}, Lt/smali/QBase;-><init>(I)V
    return-void
.end method
