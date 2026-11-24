# Declares its methods throwing a checked exception.
.class public interface abstract Lt/smali/ThrowerI;
.super Ljava/lang/Object;
.method public abstract m()V
    .annotation system Ldalvik/annotation/Throws;
        value = { Ljava/io/IOException; }
    .end annotation
.end method
.method public abstract n()V
    .annotation system Ldalvik/annotation/Throws;
        value = { Ljava/io/IOException; }
    .end annotation
.end method
