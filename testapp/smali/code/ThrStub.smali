# (stub constructors) A constructor that only throws, calling none: the superclass's
# is called with the exception thrown in computing its first argument.
.class public Lt/smali/ThrStub;
.super Lt/smali/ThrBase;
.method public constructor <init>()V
    .registers 2
    const/4 v0, 0x0
    throw v0
.end method
.method public constructor <init>(Ljava/lang/RuntimeException;)V
    .registers 2
    throw p1
.end method
