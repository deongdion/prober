# A catch of a checked type around a call declaring nothing (the instructions' range,
# as a compiler not checking exceptions left it): the try opens with a throw Java counts
# and never runs; an unchecked or Exception catch left alone.
.class public Lt/smali/Catchy;
.super Ljava/lang/Object;
.method public static f()V
    .registers 0
    return-void
.end method
.method public static g()I
    .registers 2
    :try_start
    invoke-static {}, Lt/smali/Catchy;->f()V
    :try_end
    .catch Ljava/io/IOException; {:try_start .. :try_end} :handler
    .catch Ljava/lang/IllegalStateException; {:try_start .. :try_end} :handler2
    const/4 v0, 0x1
    return v0
    :handler
    move-exception v1
    const/4 v0, 0x2
    return v0
    :handler2
    move-exception v1
    const/4 v0, 0x3
    return v0
.end method
.method public static h()I
    .registers 2
    :try_start
    invoke-static {}, Lt/smali/Catchy;->f()V
    :try_end
    .catch Ljava/lang/Exception; {:try_start .. :try_end} :handler
    const/4 v0, 0x1
    return v0
    :handler
    move-exception v1
    const/4 v0, 0x2
    return v0
.end method
.method public static k()V
    .registers 1
    :try_start
    invoke-static {}, Lt/smali/Catchy;->f()V
    :try_end
    .catch Ljava/io/IOException; {:try_start .. :try_end} :handler
    return-void
    :handler
    move-exception v0
    throw v0
.end method
