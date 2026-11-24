# A class implementing an interface, which may give it a default method of any name:
# its static methods stay qualified in its instance methods (restructure mode).
.class public Lt/smali/RecvIf;
.super Ljava/lang/Object;
.implements Ljava/lang/Runnable;

.method public constructor <init>()V
    .registers 1
    invoke-direct {p0}, Ljava/lang/Object;-><init>()V
    return-void
.end method

.method public static three()I
    .registers 1
    const/4 v0, 0x3
    return v0
.end method

.method public run()V
    .registers 1
    invoke-static {}, Lt/smali/RecvIf;->three()I
    return-void
.end method
