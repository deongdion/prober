# Declares n() abstract throwing a checked exception, inherits it from an interface
# throwing none: a call throws what both allow (nothing).
.class public abstract Lt/smali/ThrowerAbs2;
.super Ljava/lang/Object;
.implements Lt/smali/ThrowerJ;
.method public constructor <init>()V
    .registers 1
    invoke-direct {p0}, Ljava/lang/Object;-><init>()V
    return-void
.end method
.method public abstract n()V
    .annotation system Ldalvik/annotation/Throws;
        value = { Ljava/io/IOException; }
    .end annotation
.end method
