# A use of AnR's elements: by their names, and with the lookup work out, the dex's,
# noted.
.class public Lt/smali/AnRUse;
.super Ljava/lang/Object;
.method public constructor <init>()V
    .registers 1
    invoke-direct {p0}, Ljava/lang/Object;-><init>()V
    return-void
.end method
.method public m()V
    .registers 1
    .annotation runtime Lt/smali/AnR;
        v = 0x1
    .end annotation
    return-void
.end method
.method public n()V
    .registers 1
    .annotation runtime Lt/smali/AnR;
        v = "s"
    .end annotation
    return-void
.end method
