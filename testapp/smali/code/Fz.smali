# A class with finalize(): a call that may throw before Object's constructor stays first.
.class public Lt/smali/Fz;
.super Ljava/lang/Object;
.field final o:Ljava/lang/Object;
.method public constructor <init>(Ljava/lang/Object;)V
    .registers 2
    invoke-static {p1}, Ljava/util/Objects;->requireNonNull(Ljava/lang/Object;)Ljava/lang/Object;
    iput-object p1, p0, Lt/smali/Fz;->o:Ljava/lang/Object;
    invoke-direct {p0}, Ljava/lang/Object;-><init>()V
    return-void
.end method
.method protected finalize()V
    .registers 1
    return-void
.end method
