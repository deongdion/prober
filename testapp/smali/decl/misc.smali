# jadx #1188: an explicit runtime @Override in the dex must not be printed twice.
.class public Lt/d/Ex;
.super Ljava/lang/Exception;

.method public constructor <init>()V
    .registers 1
    invoke-direct {p0}, Ljava/lang/Exception;-><init>()V
    return-void
.end method

.method public getMessage()Ljava/lang/String;
    .registers 2
    .annotation runtime Ljava/lang/Override;
    .end annotation
    const-string v0, "m"
    return-object v0
.end method

.method public toString()Ljava/lang/String;
    .registers 2
    const-string v0, "s"
    return-object v0
.end method

# jadx #2441: Throws entries that are not throwable cannot appear in a throws clause.
.method public thrower()V
    .registers 1
    .annotation system Ldalvik/annotation/Throws;
        value = {
            Ljava/lang/String;,
            Lt/d/MyEx;,
            Lt/d/NotEx;,
            [Ljava/lang/Exception;,
            Ljava/io/IOException;
        }
    .end annotation
    return-void
.end method

# jadx #1026: a prototype with 300 parameters.
.method public static wide(IIIIIIIIIIIIIIIIIIIIIIIIIIIIIIIIIIIIIIIIIIIIIIIIIIIIIIIIIIIIIIIIIIIIIIIIIIIIIIIIIIIIIIIIIIIIIIIIIIIIIIIIIIIIIIIIIIIIIIIIIIIIIIIIIIIIIIIIIIIIIIIIIIIIIIIIIIIIIIIIIIIIIIIIIIIIIIIIIIIIIIIIIIIIIIIIIIIIIIIIIIIIIIIIIIIIIIIIIIIIIIIIIIIIIIIIIIIIIIIIIIIIIIIIIIIIIIIIIIIIIIIIIIIIIIIIIIIIIIIIIIIIIIIIIIII)V
    .registers 300
    return-void
.end method
