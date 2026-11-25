# (review 187) A type-erasing bridge calling super (javac writes super.f((String) o)): BrH2I is written raw.
.class public Lt/smali/BrH2B;
.super Lt/smali/BrH2A;
.implements Lt/smali/BrH2I;
.annotation system Ldalvik/annotation/Signature;
    value = { "Lt/smali/BrH2A;", "Lt/smali/BrH2I<", "Ljava/lang/String;", ">;" }
.end annotation
.method public constructor <init>()V
    .registers 1
    invoke-direct {p0}, Lt/smali/BrH2A;-><init>()V
    return-void
.end method
.method public bridge synthetic f(Ljava/lang/Object;)V
    .registers 2
    check-cast p1, Ljava/lang/String;
    invoke-super {p0, p1}, Lt/smali/BrH2A;->f(Ljava/lang/String;)V
    return-void
.end method
