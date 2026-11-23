# Checked exceptions thrown and not declared (as Kotlin writes): thrown through a static
# method that leaves them unchecked; declared ones and unchecked ones as they are.
.class public Lt/smali/Sneaky;
.super Ljava/lang/Object;
.method public constructor <init>()V
    .registers 1
    invoke-direct {p0}, Ljava/lang/Object;-><init>()V
    return-void
.end method
.method public static boom(Ljava/lang/Throwable;)V
    .registers 1
    throw p0
.end method
.method public static declared(Ljava/lang/Exception;)V
    .registers 1
    .annotation system Ldalvik/annotation/Throws;
        value = {
            Ljava/lang/Exception;
        }
    .end annotation
    throw p0
.end method
.method public static io()V
    .registers 1
    new-instance v0, Ljava/io/IOException;
    invoke-direct {v0}, Ljava/io/IOException;-><init>()V
    throw v0
.end method
.method public static state()V
    .registers 1
    new-instance v0, Ljava/lang/IllegalStateException;
    invoke-direct {v0}, Ljava/lang/IllegalStateException;-><init>()V
    throw v0
.end method
.method public static err()V
    .registers 1
    new-instance v0, Ljava/lang/Error;
    invoke-direct {v0}, Ljava/lang/Error;-><init>()V
    throw v0
.end method
.method public static wide()V
    .registers 1
    .annotation system Ldalvik/annotation/Throws;
        value = {
            Ljava/lang/Exception;
        }
    .end annotation
    new-instance v0, Ljava/io/IOException;
    invoke-direct {v0}, Ljava/io/IOException;-><init>()V
    throw v0
.end method
