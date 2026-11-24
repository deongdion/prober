# Calls of methods declaring a checked exception thrown, from methods not declaring it:
# enclosed in a try rethrowing it unchecked, unless declared, or in a try whose catch
# rethrows its parameter, or the method reached declares none.
.class public Lt/smali/Thrower;
.super Ljava/lang/Object;
.method public static a(Ljava/io/InputStream;)I
    .registers 2
    invoke-virtual {p0}, Ljava/io/InputStream;->read()I
    move-result v0
    return v0
.end method
.method public static b(Ljava/io/InputStream;)I
    .registers 2
    .annotation system Ldalvik/annotation/Throws;
        value = { Ljava/io/IOException; }
    .end annotation
    invoke-virtual {p0}, Ljava/io/InputStream;->available()I
    move-result v0
    return v0
.end method
.method public static c(Ljava/io/InputStream;)V
    .registers 2
    :try_start
    invoke-virtual {p0}, Ljava/io/InputStream;->close()V
    :try_end
    .catch Ljava/io/IOException; {:try_start .. :try_end} :handler
    return-void
    :handler
    move-exception v0
    throw v0
.end method
.method public static d(Lt/smali/ThrowerSub;)V
    .registers 1
    invoke-virtual {p0}, Lt/smali/ThrowerSub;->m()V
    return-void
.end method
.method public static e(Lt/smali/ThrowerAbs;)V
    .registers 1
    invoke-virtual {p0}, Lt/smali/ThrowerAbs;->n()V
    return-void
.end method
.method public static f(Lt/smali/ThrowerAbs;)V
    .registers 1
    invoke-virtual {p0}, Lt/smali/ThrowerAbs;->m()V
    return-void
.end method
.method public static g(Lt/smali/ThrowerAbs2;)V
    .registers 1
    invoke-virtual {p0}, Lt/smali/ThrowerAbs2;->n()V
    return-void
.end method
.field static $event:I
.method public static h(Ljava/io/InputStream;)V
    .registers 2
    const/4 v0, 0x1
    sput v0, Lt/smali/Thrower;->$event:I
    invoke-virtual {p0}, Ljava/io/InputStream;->close()V
    return-void
.end method
