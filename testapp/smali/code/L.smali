# Fields set before a superclass constructor that lets `this` be seen: not moved.
.class public Lt/smali/L;
.super Lt/smali/LBase;
.field final o:Ljava/lang/Object;
.method public constructor <init>(Ljava/lang/Object;I)V
    .registers 3
    iput-object p1, p0, Lt/smali/L;->o:Ljava/lang/Object;
    invoke-direct {p0, p2}, Lt/smali/LBase;-><init>(I)V
    return-void
.end method
.method public m()V
    .registers 2
    iget-object v0, p0, Lt/smali/L;->o:Ljava/lang/Object;
    return-void
.end method
