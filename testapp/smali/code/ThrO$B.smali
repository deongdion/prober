# (review 197) A constructor that only throws, its superclass an inner class (called on
# the outer instance): it stays as it is.
.class public Lt/smali/ThrO$B;
.super Lt/smali/ThrO$A;
.annotation system Ldalvik/annotation/EnclosingClass;
    value = Lt/smali/ThrO;
.end annotation
.annotation system Ldalvik/annotation/InnerClass;
    accessFlags = 0x1
    name = "B"
.end annotation
.field final synthetic this$0:Lt/smali/ThrO;
.method public constructor <init>(Lt/smali/ThrO;)V
    .registers 3
    const/4 v0, 0
    throw v0
.end method
