# (review 187) A generic base declaring f without signatures; subclasses' bridges calling
# super.f decide whether BrSA<String> is written raw.
.class public Lt/smali/BrSA;
.super Ljava/lang/Object;
.annotation system Ldalvik/annotation/Signature;
    value = { "<T:", "Ljava/lang/Object;", ">", "Ljava/lang/Object;" }
.end annotation
.method public constructor <init>()V
    .registers 1
    invoke-direct {p0}, Ljava/lang/Object;-><init>()V
    return-void
.end method
.method public f(Ljava/lang/Object;)V
    .registers 2
    return-void
.end method
.method public f(Ljava/lang/String;)V
    .registers 2
    return-void
.end method
