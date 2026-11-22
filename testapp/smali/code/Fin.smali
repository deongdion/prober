# A stream closed whatever happens (a finally): the caught exception rethrown itself.
.class public Lt/smali/Fin;
.super Ljava/lang/Object;

.method public constructor <init>()V
    .registers 1
    invoke-direct {p0}, Ljava/lang/Object;-><init>()V
    return-void
.end method

.method static read(Ljava/io/InputStream;)I
    .registers 3
    .annotation system Ldalvik/annotation/Throws;
        value = {
            Ljava/io/IOException;
        }
    .end annotation
    :try_start
    invoke-virtual {p0}, Ljava/io/InputStream;->read()I
    move-result v0
    :try_end
    .catchall {:try_start .. :try_end} :handler
    invoke-virtual {p0}, Ljava/io/InputStream;->close()V
    return v0
    :handler
    move-exception v1
    invoke-virtual {p0}, Ljava/io/InputStream;->close()V
    throw v1
.end method
