# A local set to `this` once calling a method declaring a checked exception, in a method
# declaring none: `this`, and the call thrown through the unchecked helper still.
.class public Lt/smali/AliasT;
.super Ljava/lang/Object;
.method public constructor <init>()V
    .registers 1
    invoke-direct {p0}, Ljava/lang/Object;-><init>()V
    return-void
.end method
.method public boom()V
    .registers 1
    .annotation system Ldalvik/annotation/Throws;
        value = {
            Ljava/io/IOException;
        }
    .end annotation
    return-void
.end method
.method public f()V
    .registers 2
    move-object v0, p0
    invoke-virtual {v0}, Lt/smali/AliasT;->boom()V
    return-void
.end method
