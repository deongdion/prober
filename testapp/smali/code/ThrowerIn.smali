# A constructor whose superclass constructor declares a checked exception: its call
# stays first, not enclosed.
.class public Lt/smali/ThrowerIn;
.super Ljava/io/FileInputStream;
.method public constructor <init>(Ljava/lang/String;)V
    .registers 2
    invoke-direct {p0, p1}, Ljava/io/FileInputStream;-><init>(Ljava/lang/String;)V
    return-void
.end method
