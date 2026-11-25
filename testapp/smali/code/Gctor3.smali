# (review 208) A constructor call with a choice between a local of the erased type and
# `null` (Kotlin's default argument): the local cast.
.class public Lt/smali/Gctor3;
.super Ljava/lang/Object;
.annotation system Ldalvik/annotation/Signature;
    value = { "<T:", "Ljava/lang/Object;", ">", "Ljava/lang/Object;" }
.end annotation
.method public constructor <init>(Ljava/lang/Object;Ljava/lang/Object;)V
    .registers 3
    .annotation system Ldalvik/annotation/Signature;
        value = { "(TT;TT;)V" }
    .end annotation
    invoke-direct {p0}, Ljava/lang/Object;-><init>()V
    return-void
.end method
.method public synthetic constructor <init>(Ljava/lang/Object;Ljava/lang/Object;ILjava/lang/Void;)V
    .registers 6
    and-int/lit8 p4, p3, 0x2
    if-eqz p4, :cond_0
    const/4 p2, 0x0
    :cond_0
    invoke-direct {p0, p1, p2}, Lt/smali/Gctor3;-><init>(Ljava/lang/Object;Ljava/lang/Object;)V
    return-void
.end method
