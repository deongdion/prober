# A checked exception thrown undeclared in a try whose catch takes a class neither the
# app nor the platform has (it may be checked, and nothing makes the try throw it): left.
.class public Lt/smali/SneakyU;
.super Ljava/lang/Object;
.method public static f(Ljava/io/IOException;)V
    .registers 2
    :start
    throw p0
    :end
    .catch Lz/Unknown; {:start .. :end} :handler
    :handler
    move-exception v0
    return-void
.end method
