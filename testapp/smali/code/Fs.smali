# Fields set before the constructor of a superclass with finalize(): the call stays.
.class public Lt/smali/Fs;
.super Lt/smali/FsBase;
.field final o:Ljava/lang/Object;
.method public constructor <init>(Ljava/lang/Object;I)V
    .registers 3
    iput-object p1, p0, Lt/smali/Fs;->o:Ljava/lang/Object;
    invoke-direct {p0, p2}, Lt/smali/FsBase;-><init>(I)V
    return-void
.end method
