# Inherits n() abstract from two interfaces: what both allow (nothing); m() from one.
.class public abstract Lt/smali/ThrowerAbs;
.super Ljava/lang/Object;
.implements Lt/smali/ThrowerI;
.implements Lt/smali/ThrowerJ;
.method public constructor <init>()V
    .registers 1
    invoke-direct {p0}, Ljava/lang/Object;-><init>()V
    return-void
.end method
