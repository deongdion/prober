# (stub constructors) A constructor that only throws, its superclass having one taking
# nothing (called by Java on its own) besides others: the body stays as it is.
.class public Lt/smali/ThrObj;
.super Lt/smali/ThrOk;
.method public constructor <init>()V
    .registers 2
    const/4 v0, 0x0
    throw v0
.end method
