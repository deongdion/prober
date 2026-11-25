# (stub constructors) A superclass with no constructor taking nothing: two taking one
# argument, one taking three (the one chosen).
.class public Lt/smali/ThrBase;
.super Ljava/lang/Object;
.method public constructor <init>(Ljava/lang/String;)V
    .registers 2
    invoke-direct {p0}, Ljava/lang/Object;-><init>()V
    return-void
.end method
.method public constructor <init>(Ljava/lang/Object;)V
    .registers 2
    invoke-direct {p0}, Ljava/lang/Object;-><init>()V
    return-void
.end method
.method public constructor <init>(IJC)V
    .registers 5
    invoke-direct {p0}, Ljava/lang/Object;-><init>()V
    return-void
.end method
