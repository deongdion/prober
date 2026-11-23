# A field set before Object's constructor runs: the call goes first.
.class public Lt/smali/Pre;
.super Ljava/lang/Object;

.field final o:Ljava/lang/Object;

.method public constructor <init>(Ljava/lang/Object;)V
    .registers 2
    iput-object p1, p0, Lt/smali/Pre;->o:Ljava/lang/Object;
    invoke-direct {p0}, Ljava/lang/Object;-><init>()V
    return-void
.end method
