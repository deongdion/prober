# Inherits ThrowerBase's concrete m(), which implements ThrowerI's: Java calls it.
.class public abstract Lt/smali/ThrowerSub;
.super Lt/smali/ThrowerBase;
.implements Lt/smali/ThrowerI;
.method public constructor <init>()V
    .registers 1
    invoke-direct {p0}, Lt/smali/ThrowerBase;-><init>()V
    return-void
.end method
