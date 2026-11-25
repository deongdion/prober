# (review 205) A checked exception thrown undeclared in a try whose catch of a checked
# type rethrows its parameter (no guard: Java rethrows what the try throws): left.
.class public Lt/smali/SneakyR;
.super Ljava/lang/Object;
.method public static f(Ljava/lang/Throwable;)V
    .registers 2
    .annotation system Ldalvik/annotation/Throws;
        value = {
            Ljava/io/IOException;
        }
    .end annotation
    :s
    throw p0
    :e
    .catch Ljava/io/IOException; {:s .. :e} :h1
    .catchall {:s .. :e} :h2
    :h1
    move-exception v0
    throw v0
    :h2
    return-void
.end method
