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
.method public static nested(Landroid/content/pm/PackageManager$NameNotFoundException;)V
    .registers 1
    throw p0
.end method
.method public static typevar(Ljava/lang/Throwable;)V
    .registers 1
    .annotation system Ldalvik/annotation/Signature;
        value = {
            "<T:",
            "Ljava/lang/Throwable;",
            ">(",
            "Ljava/lang/Throwable;",
            ")V^TT;"
        }
    .end annotation
    .annotation system Ldalvik/annotation/Throws;
        value = {
            Ljava/lang/Throwable;
        }
    .end annotation
    throw p0
.end method
.method public static caught(Ljava/io/IOException;)V
    .registers 2
    :start
    throw p0
    :end
    .catch Ljava/io/IOException; {:start .. :end} :handler
    :handler
    move-exception v0
    return-void
.end method
.method public static wide2(Ljava/io/IOException;)V
    .registers 2
    :start
    throw p0
    :end
    .catch Ljava/lang/Exception; {:start .. :end} :handler
    :handler
    move-exception v0
    return-void
.end method
.method public static again(Ljava/lang/Runnable;)V
    .registers 2
    :start
    invoke-interface {p0}, Ljava/lang/Runnable;->run()V
    :end
    .catchall {:start .. :end} :handler
    return-void
    :handler
    move-exception v0
    throw v0
.end method
